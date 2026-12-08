# Ferrite in other editors: `zx-lang-server` (LSP) (U7.5)

The studio's language service (`crates/zx-lang`: asm, C and BASIC on the
real front ends, the Kit's `;@` contracts and the emulator's Z80 core)
is served to VS Code, Zed, Neovim, Helix, Emacs and any other editor
that speaks the [Language Server Protocol](https://microsoft.github.io/language-server-protocol/)
(3.17) by `zx-lang-server` (`crates/zx-lang-lsp`), on stdin and stdout.
Debugging is the other half: `ferrite --dap`, in [DAP.md](DAP.md).

## Build

```sh
cargo build --release -p zx-lang-lsp      # target/release/zx-lang-server
```

Put `target/release/zx-lang-server` on the `PATH` (or give its full path
in the editor's set-up below). It is a small program of its own (the
language service without the studio): it starts in milliseconds.

`zx-lang-server --help` lists the environment variables:
`ZX_LANG_SERVER_LOG=1` logs each message and how long each check,
request and build took (to stderr, which editors show in their LSP log);
`ZX_LANG_SERVER_CACHE` is where generated headers are written (below).

## What it does

| Feature | LSP | Notes |
|---|---|---|
| Live errors and warnings | `textDocument/publishDiagnostics` | 150 ms after the last change (`debounceMs`), with the document's version; the C, BASIC and asm front ends, the live `;@` contract check (`source` `zx-lang/contract`). Other open files of the project are checked again and republished when theirs change. |
| Build on save | `didSave` | The whole project is built in memory (`zxc::project`, nothing written to `build/`) at most once a second: link, layout and banking errors, also for files that are not open; then the C and BASIC T-states are known (`workspace/inlayHint/refresh`). `buildOnSave: false` turns it off. |
| T-states per line | `textDocument/inlayHint` | At each line's end: `7 T`, `13/8 T` (taken / not taken), `*` in contended memory; the tooltip has the instruction, bytes and the contended range. asm from the emulator's Z80 core; C and BASIC from the last build. |
| Hover | `textDocument/hover` | Markdown when the editor takes it: the declaration (C types, BASIC `SUB`s, an EQU's value, a label's address), a Kit or project routine's `;@` contract and comment, an instruction's T-states, bytes and flags. |
| Completion | `textDocument/completion` | Triggers `.`, `->` (on `>` after `-` only) and `#` at a line's start; fields with types and offsets, locals, globals, the Kit API, mnemonics, registers, labels, manifest keys. Best first (`sortText`); `isIncomplete` when cut at 200. |
| Signature help | `textDocument/signatureHelp` | On `(` and `,`: the callee's parameters (offsets in the label), the active one, and a routine's contract (in, out, clobbers, cost). asm: on `call routine`. |
| Go to definition | `textDocument/definition` | The real definition first (an asm routine before its `kit.h` binding). |
| Find references | `textDocument/references` | Project-wide, every language (`kit_spr_set` in C is `spr_set` in asm); `includeDeclaration` honoured. |
| Rename | `textDocument/prepareRename`, `rename` | One `WorkspaceEdit` across files and languages (the `;@` lines too; generated bindings are not edited: the next build makes them). Refused with the reason: a Kit name from a game, a generated name, a keyword, a name already defined, shadowing. |
| Outline | `textDocument/documentSymbol` | Routines with their local labels, functions with their locals, records with their fields (flat with `containerName` for editors without nesting). |
| Workspace symbols | `workspace/symbol` | Every project known (open files' projects and those in the workspace folders, two levels down), Kit modules included; fuzzy match. |
| Quick fixes | `textDocument/codeAction` | zx-lang's fixes as `quickfix` actions with their diagnostics and edits: "did you mean", add `#include "kit.h"`, remove `@` for a `PTR` parameter, remove an unused local label, push/pop or `;@ clobbers` for a contract warning. |
| Cancellation | `$/cancelRequest` | A request not started yet, or a long one between files (workspace symbols), is answered `RequestCancelled`. |

**Edits never wait.** The reader thread applies `didChange` (incremental,
in the negotiated encoding) as each one arrives; the worker thread that
owns the projects answers requests in order with the text as it was when
each was sent, and checks only when no request is waiting. A slow request
delays diagnostics, never typing.

**Positions:** UTF-16 (the protocol's default) or UTF-32 when the editor
offers it (`general.positionEncodings`); the server says which in
`positionEncoding`.

**Initialization options** (`initializationOptions`):
`{ "debounceMs": 150, "buildOnSave": true }`.

## Projects and files

* **The project** of a file is the nearest folder above it with
  `ferrite-game.toml`, as the studio's Editor finds it. Its Kit
  (`[kit] path`, modules, configs) is resolved as the build resolves it,
  and the generated `kit.h`, `kit.bas`, `asm.h`, `asm.bas` and
  `build/kit.asm` are made in memory as the studio makes them
  (`zx_lang::Project::open`): `#include "kit.h"` in C and
  `#include "kit.bas"` in BASIC just work, with nothing built first.
* **The Kit beside a game** (`../kit/sprites.asm`, opened from a
  definition): a file in the folder that holds a project open in the
  editor (or one in the workspace folders) belongs to that project.
* **Generated files:** a definition or reference in `kit.h` (or `asm.h`,
  ...) points into a copy written to the cache (`$ZX_LANG_SERVER_CACHE`,
  else `$XDG_CACHE_HOME/zx-lang-server`, else `~/.cache/zx-lang-server`),
  one folder per project; opened there, it is the project's file again
  (hover and definitions work; it is never checked or edited). A
  `build/include/kit.h` from an earlier `zxc build` opened from disk is
  also the project's own text, not the old file's.
* **Files outside a project** are checked as the studio checks its
  untitled tabs: alone, in their folder. C or BASIC that includes `kit.h`
  or `asm.h` gets one error that says why ("kit.h, asm.h: this file is
  not in a game project (no ferrite-game.toml in its folder or above), so
  the generated headers can't be read ..."). `untitled:` documents are
  files of an empty project, their language from the editor's language
  id.
* **Languages** by file name (`zx_lang::Lang::of`): asm `.asm`, `.z80s`,
  `.z80`, `.inc`, `.s`; C `.c`, `.h`; BASIC `.bas`, `.bi`; and
  `ferrite-game.toml` (its keys, its errors).

**Your other C:** the server only checks what the editor sends it. Each
set-up below sends C only from Ferrite projects (a folder with
`ferrite-game.toml` above the file), so clangd or the C extension you use
keeps every other C file.

## VS Code

`editors/vscode/` is the extension, in plain JavaScript on the VS Code
API: no `npm install`, nothing to build. It starts `zx-lang-server`, talks
JSON-RPC to it (`client.js`) and registers the providers (diagnostics,
hover, completion, signature help, definition, references, rename with
prepare, document and workspace symbols, quick fixes, inlay hints).

* **Languages:** `zx-asm` (`.asm`, `.z80s`, `.z80`) and `zx-basic`
  (`.bas`, `.bi`) with a small TextMate grammar each (`;@` contract lines
  stand out); C stays VS Code's `c` language (and `.h`, which VS Code
  calls `cpp`), served **only in Ferrite projects** (setting
  `ferrite.c.everywhere` for all).
* **Debugger type `ferrite`:** its adapter is `ferrite --dap`
  (`ferrite.debugger.path`); launch options and `launch.json` examples
  in [DAP.md](DAP.md). Breakpoints are allowed in `zx-asm`, `zx-basic`,
  `c` and `cpp` (VS Code's language for `.h`).
* **Settings:** `ferrite.server.path` (default `zx-lang-server` on the
  `PATH`), `ferrite.debugger.path`, `ferrite.c.everywhere`,
  `ferrite.buildOnSave`, `ferrite.tstates` (the inlay hints). Command:
  "Ferrite: Restart the language server". The "Ferrite" output channel
  has the server's log.

**Install it yourself** (nothing here touched your VS Code):

```sh
cargo build --release -p zx-lang-lsp
# either: link the folder into your extensions (VS Code loads it at the next start)
ln -s /root/thingy/ferrite/editors/vscode ~/.vscode/extensions/ferrite.ferrite-zx-0.1.0
# or: try it without installing, in a development window
code --extensionDevelopmentPath=/root/thingy/ferrite/editors/vscode /root/thingy/ferrite/games/kit
```

Then set `"ferrite.server.path": "/root/thingy/ferrite/target/release/zx-lang-server"`
in your settings unless it is on the `PATH`. Remove the link to uninstall.
If you use `.asm` for other CPUs, map those folders back with
`"files.associations"`.

## Zed

Zed runs language servers that an extension declares. With one that
declares `zx-lang-server` (below), the settings are (in the game's own
`.zed/settings.json`, so other C keeps clangd):

```json
{
  "lsp": {
    "zx-lang-server": {
      "binary": { "path": "/root/thingy/ferrite/target/release/zx-lang-server", "arguments": [] },
      "initialization_options": { "debounceMs": 150, "buildOnSave": true }
    }
  },
  "languages": {
    "C": { "language_servers": ["zx-lang-server", "!clangd", "..."] }
  },
  "file_types": {
    "C": ["h"]
  },
  "inlay_hints": { "enabled": true }
}
```

The extension (a dev extension: Zed's "Extensions: Install Dev
Extension" on its folder, which Zed compiles to WebAssembly) needs
`extension.toml`:

```toml
id = "ferrite-zx"
name = "Ferrite: ZX Spectrum asm, C and BASIC"
version = "0.1.0"
schema_version = 1
authors = ["Ferrite"]
description = "zx-lang-server and ferrite --dap"

[language_servers.zx-lang-server]
name = "zx-lang-server"
languages = ["C"]   # and the asm and BASIC languages, once the extension defines them (each needs a tree-sitter grammar)
```

and `src/lib.rs` (with `zed_extension_api` in its `Cargo.toml`,
`crate-type = ["cdylib"]`):

```rust
use zed_extension_api::{self as zed, LanguageServerId, Result};

struct Ferrite;

impl zed::Extension for Ferrite {
    fn new() -> Self {
        Ferrite
    }
    fn language_server_command(&mut self, _id: &LanguageServerId, worktree: &zed::Worktree) -> Result<zed::Command> {
        let command = worktree.which("zx-lang-server").ok_or("zx-lang-server is not on the PATH (cargo build --release -p zx-lang-lsp)")?;
        Ok(zed::Command { command, args: vec![], env: Default::default() })
    }
}

zed::register_extension!(Ferrite);
```

**Not tried:** there is no Zed here, and the extension needs
`zed_extension_api` from crates.io and the `wasm32-wasip2` target (this
work was offline). The asm and BASIC languages also need tree-sitter
grammars in the extension; until then C is the language Zed serves. The
debug adapter's side of the extension is in [DAP.md](DAP.md).

## Neovim

Neovim 0.11 (`vim.lsp.config`), in `init.lua`:

```lua
vim.filetype.add({ extension = { z80s = 'asm', z80 = 'asm', bas = 'basic', bi = 'basic' } })

vim.lsp.config('zx_lang', {
  cmd = { 'zx-lang-server' },          -- or the full path
  filetypes = { 'asm', 'c', 'basic' },
  -- Only in Ferrite projects: no root, no server (your other C keeps clangd).
  root_dir = function(bufnr, on_dir)
    local root = vim.fs.root(bufnr, 'ferrite-game.toml')
    if root then on_dir(root) end
  end,
  init_options = { debounceMs = 150, buildOnSave = true },
})
vim.lsp.enable('zx_lang')
vim.lsp.inlay_hint.enable(true)        -- the T-states
```

Neovim 0.10 (`vim.lsp.start`):

```lua
vim.api.nvim_create_autocmd('FileType', {
  pattern = { 'asm', 'c', 'basic' },
  callback = function(args)
    local root = vim.fs.root(args.buf, 'ferrite-game.toml')
    if root then
      vim.lsp.start({ name = 'zx-lang', cmd = { 'zx-lang-server' }, root_dir = root })
    end
  end,
})
```

With nvim-lspconfig (older set-ups):

```lua
local configs = require('lspconfig.configs')
configs.zx_lang = {
  default_config = {
    cmd = { 'zx-lang-server' },
    filetypes = { 'asm', 'c', 'basic' },
    root_dir = require('lspconfig.util').root_pattern('ferrite-game.toml'),
    single_file_support = false,
  },
}
require('lspconfig').zx_lang.setup({})
```

(Asm files outside a project get no server with these; use
`root_dir = vim.fs.dirname(...)` for `asm` if you want them checked
alone.) nvim-dap for debugging: [DAP.md](DAP.md).

## Helix

`~/.config/helix/languages.toml` for asm and BASIC, which Helix does not
know (no grammar: plain text with the server's features):

```toml
[language-server.zx-lang]
command = "zx-lang-server"            # or the full path
config = { debounceMs = 150, buildOnSave = true }

[[language]]
name = "zx-asm"
scope = "source.zx-asm"
file-types = ["asm", "z80s", "z80"]
roots = ["ferrite-game.toml"]
comment-token = ";"
indent = { tab-width = 8, unit = "        " }
language-servers = ["zx-lang"]

[[language]]
name = "zx-basic"
scope = "source.zx-basic"
file-types = ["bas", "bi"]
roots = ["ferrite-game.toml"]
comment-token = "'"
indent = { tab-width = 4, unit = "    " }
language-servers = ["zx-lang"]
```

and C only in a game: `.helix/languages.toml` in the game's folder (a
workspace's own settings):

```toml
[[language]]
name = "c"
language-servers = ["zx-lang"]
```

Helix shows the T-states with `[editor.lsp] display-inlay-hints = true`.

## Emacs (eglot)

```elisp
(define-derived-mode zx-asm-mode asm-mode "ZX-asm")
(define-derived-mode zx-basic-mode prog-mode "ZX-BASIC"
  (setq-local comment-start "' "))
(add-to-list 'auto-mode-alist '("\\.\\(z80s?\\|asm\\)\\'" . zx-asm-mode))
(add-to-list 'auto-mode-alist '("\\.\\(bas\\|bi\\)\\'" . zx-basic-mode))

(with-eval-after-load 'eglot
  (add-to-list 'eglot-server-programs
               '((zx-asm-mode zx-basic-mode) . ("zx-lang-server"))))
(add-hook 'zx-asm-mode-hook #'eglot-ensure)
(add-hook 'zx-basic-mode-hook #'eglot-ensure)

;; C only in Ferrite projects: there the server is zx-lang-server.
(defun ferrite-c-eglot ()
  (when (and buffer-file-name (locate-dominating-file buffer-file-name "ferrite-game.toml"))
    (setq-local eglot-server-programs
                (cons '((c-mode c-ts-mode) . ("zx-lang-server")) eglot-server-programs))
    (eglot-ensure)))
(add-hook 'c-mode-hook #'ferrite-c-eglot)
(add-hook 'c-ts-mode-hook #'ferrite-c-eglot)
```

`M-x eglot-inlay-hints-mode` shows the T-states (Emacs 29+).

## What was tried

* `crates/zx-lang-lsp/tests/lsp.rs` starts the real binary and drives
  scripted sessions on copies of the Kit's demos (`kit/demo`,
  `kit/demo-c`, `kit/demo-bas`) in a scratch folder: every feature
  above, an edit followed by its diagnostics and quick fix, a rename
  across `main.c` and `data.asm` that then builds, cancellation, 50 edits
  sent while a 700 ms request runs, 200 rapid changes to a 10,000-line
  file whose last diagnostics equal a fresh check, files outside a
  project, untitled documents, UTF-16 and UTF-32, `shutdown`/`exit`.
* `node editors/vscode/test/smoke.js target/release/zx-lang-server` loads
  the VS Code extension against a stand-in `vscode` module and drives it
  on a copy of the Kit's demos: the C filter, every provider, an edit's
  diagnostics and quick fix, inlay hints, the debug adapter's command,
  and a clean stop.
* **Vim 9.2** (the one editor here that can talk LSP headlessly: its
  `job_start` channel in `lsp` mode, Vim's own JSON-RPC framing, not a
  full client): `editors/vim/smoke.vim` (how to run it is at its top)
  initializes (UTF-32 chosen), opens a copy of the Kit's `demo-c/main.c`
  and `demo/main.asm`, and gets: no diagnostics; the hover of
  `kit_spr_set` (its contract); its definition `sprites.asm:169`; the
  fields after `s->`; 3 rename edits for `random_dir`; after an
  incremental edit, version 2's "'random_dr' undeclared: did you mean
  random_dir?" and its quick fix; 189 T-state inlay hints; `shutdown`,
  `exit`, exit code 0.
* Neovim, Helix, Emacs and Zed are not installed here, and VS Code was
  not started (it would have used your profile): their set-ups above are
  from their documentation and not tried.
