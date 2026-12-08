# zx-lang: the language service (U7.3a, U7.4)

The studio editor's language service for asm, C and BASIC. It has no UI:
the editor (U7.1's `CodeView` hooks, wired in U7.3b) calls it with plain
data and gets plain data back. It is built on the real front ends: the C
preprocessor and parser of `zxc-c` (through its opt-in name index), the
BASIC preprocessor, lexer and parser of `zxc-basic`, `z80-asm`'s own line
reader (`z80_asm::tooling`), the `;@` contracts of `zxc-contract`, the
project build of `zxc`, and the emulator's Z80 core (`crates/z80`) for
instruction timing.

## Positions

* `Pos { line, col }`: 0-based line, 0-based column **in characters**
  (what the editor's cursor has).
* `Span { start, end, start_offset, end_offset }`: positions plus byte
  offsets into the document's text (end exclusive).
* `Location { path, span }`: paths are project-relative as the build
  names them (`main.c`, `../kit/sprites.asm`, `build/include/kit.h`).

## The project

```rust
let mut p = zx_lang::Project::open("games/glimmerwood2");          // a folder on disk
let mut p = zx_lang::Project::with_files(read, list);              // or the caller's reader
p.set_text("main.c", &unsaved);   // an open tab's text (overlay)
p.clear_text("main.c");           // saved or closed
p.reload();                       // after ferrite-game.toml or ;@ lines changed (set_text on the manifest does it)
p.documents();                    // sources (asm with includes), generated bindings, Kit modules
p.kit_modules();                  // the selected Kit modules, with what they use
p.generated("build/include/kit.h");
```

`ferrite-game.toml` is read with `zx_pack::Manifest`; the Kit is resolved
by `zxc::kit::prepare` exactly as `zxc::project::build_project_with`
resolves it (`[kit] path`, `modules`, configs), so `kit.h`, `kit.bas`,
`build/kit.asm` and the project's own `asm.h`/`asm.bas` are the build's.
`#include "kit.h"` and `#include "kit.bas"` read them.

## Calls

| Call | Returns | Notes |
|---|---|---|
| `check(path)` | `Vec<Diagnostic>` | the real front end on that document; cached per text (unchanged: ~0.1 ms) |
| `build()` | `BuildResult` | the whole project through `zxc::project` (slower); keeps symbol addresses and per-line costs |
| `hover(path, pos)` | `Option<Hover>` | `title` + `lines`; `text()` joins them |
| `complete(path, pos)` | `Completions` | `replace` span and items (label, insert, detail, kind, rank), best first |
| `definition(path, pos)` | `Vec<Location>` | the real definition first (asm routine before its binding, a body before prototypes) |
| `references(path, pos)` | `Vec<Location>` | project-wide, every language, definitions included |
| `rename(path, pos, new)` | `Result<Vec<TextEdit>, String>` | refused with the reason (see below) |
| `prepare_rename(path, pos)` | `Result<Span, String>` | U7.5: the name's span, or the reasons that do not depend on the new name (no symbol, a Kit name, a generated one) |
| `line_costs(path)` | `Vec<LineCost>` | T-states (taken / not taken), bytes, contended range |
| `symbols(path)` | `Vec<Symbol>` | outline: name, kind, location, detail, container |
| `timing::time(bytes, addr, known)` | `Option<InstrTiming>` | one instruction: T-states, bytes, flags, contention |

### Diagnostics (`check`)

* **C**: `zxc_c::compile_indexed` on the translation unit (preprocess,
  parse and type-check, lower): the build's errors and warnings, at the
  front end's line and column, the span widened to the word there. A
  header is checked through a translation unit that includes it.
* **BASIC**: `zxc_basic::compile` (parse, check and lower), notes kept,
  `B`/`Z` codes in `code`.
* **asm**: the file assembled by `z80-asm` on its own, after the build's
  `build/kit.asm` (the Kit's configs) and `NAME equ value` for every name
  it uses from the project's other asm files and the Kit (values from the
  last build, else the EQUs `zxc_contract::bind::values` reads, else 0).
  Names that are nowhere stay undefined-symbol errors (`_name` C/BASIC
  symbols and `other.local` names of known routines are taken as
  defined). `include` lines are the project build's and are not
  followed here.
* **Live contract check** (asm, the game's own files): each `;@`
  routine of the file is run through `zxc_contract::check_with` on the
  file's bytes, with the same patches and callback shapes the Kit's
  `kit_contracts` test gives it; registers changed but not declared are
  warnings (`source: "contract"`), broken `;@` lines errors. Code
  outside the file reads as RET. Stack depths and the Kit's own modules
  are left to the build and `kit_contracts`. (On saltglass this shows a
  real drift: `sg_ground` changes DE' HL', which its contract omits.)
* `ferrite-game.toml`: manifest and Kit errors.
* `build()` gives the full build's errors and warnings (`zxc::project`):
  also link, layout, banking and contract-binding errors.

### Hover

* C: the declaration with its type (`uint8_t x (offset 1)` for a field,
  `kit_sprite * s` for a local, the prototype for a function), where it
  is, the doc comment above the definition.
* BASIC: `SUB name(p AS UByte)`, `DIM v() AS UByte`, `CONST ...`,
  fields of TYPE records.
* asm: an EQU's value, a label's address (the last build's), the doc
  comment block.
* Kit routines and asm routines with contracts, from C, BASIC or asm: the
  `;@` contract (`signature`, `clobbers`, `cost`, `stack`, ...) and the
  routine's comment.
* An asm instruction (hover on its mnemonic): `DJNZ $8003` / `13/8 T (2
  bytes: 10 FE)`, taken and not taken, the flags it changes, and the
  contended range when the last build put it in $4000-$7FFF.

### Completion

* C: after `.` / `->`: the struct's fields with types and offsets (the
  chain before it resolved through locals, globals and field types,
  `a[i].b->`); else locals and parameters of the function, globals,
  functions, the Kit API (kind `Kit`, the binding's prototype and its
  cost), enum constants, macros, typedefs, keywords; `#pragma zxc ...`
  and directives on `#` lines.
* BASIC: locals and parameters of the SUB/FUNCTION, globals, SUBs and
  FUNCTIONs, the Kit's DECLAREs, TYPE fields after `.`, keywords.
* asm: mnemonics and directives at a statement's start; after a
  mnemonic: conditions (JP/JR/CALL/RET's first operand), registers,
  local labels of the label above, the file's labels and EQUs, Kit
  routines with their contract and cost, the project's other labels.
* `ferrite-game.toml`: the keys of the section (`[compile]`, `[basic]`,
  `[kit]`, top level).
* Ranking: prefix (exact case first), then kind (locals 0, file 1,
  project 2, Kit 3, keywords 4), then length. Completion uses the last
  analysis of the document (it never re-parses while typing; `check`
  refreshes it), so it stays well under a millisecond.

### Symbols (keys)

Every definition and reference has a key; the same key is the same
symbol across files and languages: `g:NAME` for asm labels and EQUs, C
external functions and globals, BASIC SUBs/FUNCTIONs and the routines
the bindings name (`kit_spr_set` in C and `spr_set` in asm are both
`g:spr_set`, through the binding's `__contract`); `g:parent.local` for
asm locals; `c:FILE:FUNC:N` C locals; `f:STRUCT:FIELD`; `td:`, `e:`,
`m:` typedefs, enum constants, macros; BASIC `bg:` globals, `b:FILE:SUB:`
locals, `bt:`/`bf:` records and fields, `bl:` labels and line numbers;
`file:PATH` for an asm `include`.

### Rename

`rename` returns every edit (only the old name's characters: `kit_`
prefixes and `parent.` paths are kept), the `;@` lines that name the
routine included; generated bindings (`asm.h`, `asm.bas`) are not
edited, the next build regenerates them. Or it refuses:

* not an identifier, or a keyword or register of a language it appears in;
* the new name is already defined in the same namespace;
* shadowing: a local of the same function, a global that a local would
  hide, a local that would hide the global being renamed;
* a Game Kit name from a game's file ("part of the Game Kit's API": its
  modules, `kit.h`, `kit.bas`), or a name only declared or defined in a
  generated file (`build/`, `gen/`);
* an asm local label must stay local (`.name`) and a global global.

### T-states per line

* asm: each instruction run on the emulator's Z80 core on a counting
  bus (4 T per fetch, 3 per memory access, the core's internal cycles),
  three register states so conditional jumps, DJNZ and the repeating
  block instructions show taken / not taken; the ULA's contention
  pattern (6,5,4,3,2,1,0,0) applied to the recorded cycles at each of
  the 8 phases for code the last build put in contended memory. Data
  lines show bytes only.
* C and BASIC: the last `build()`'s code per source line, summed as
  `zxc::Build::listing` sums it (each instruction once; taken / not
  taken); empty before a build.

### Signature help (U7.4)

`signature_help(path, pos) -> Option<SignatureHelp>` inside a call's
parentheses (a forward scan of up to 40 lines back that skips strings
and comments; `;`, `{` and `}` end a C statement, a newline a BASIC one
unless it ends in `_`):

* C and BASIC: the callee's declaration as `label` (BASIC: `SUB
  name(a AS UBYTE, p AS T PTR)`), `params` as byte ranges of `label`,
  `active` the parameter at the position (the commas before it at
  depth 0). The callee is found as `definition` finds it, else by name.
* A Kit routine (`kit_*` in C, its asm name in asm), or a project asm
  routine with a `;@` contract: `lines` hold the contract ("in: A = slot
  (u8), B = x (u8), ...", "out: ...", "clobbers: AF", "cost: 225..312 T",
  "asm routine spr_set (../sprites.asm)").
* asm: on `call`/`jp`/`jr <routine>`: the routine's contract signature
  and lines (no active parameter).

### Code actions (U7.4)

`code_actions(path, pos) -> Vec<CodeAction>` for the line at `pos`;
each action is `title`, the `diagnostic` it fixes, `edits`
(`TextEdit`s, possibly in other files) and `preferred` (the first and
best). The set, kept to what is right:

* **Did you mean:** for an unknown name (C `'n' undeclared`, `implicit
  declaration of function 'n'`; asm `undefined symbol 'n'`; BASIC
  unknown SUB, undeclared variable, undefined label): up to 3 names in
  scope (`complete` at the word, all items, no keywords, mnemonics,
  registers or directives) within an edit distance (Damerau, `len/3`
  clamped to 1..3).
* **C:** `kit_*` names unknown and no `#include "kit.h"`: add it after
  the last top `#include`.
* **BASIC:** `@rec` passed to a `T PTR` parameter of a record variable
  of type `T` (M10b passes a record as its address): remove the `@`.
* **asm:** a local label (`.name`) used nowhere: remove it (the line,
  or the label and its colon when an instruction follows).
* **asm contracts:** `R changes REGS but its ;@ contract does not say so`
  with a `call helper` line in R's body: push/pop the register pairs the
  helper's contract clobbers (but not its outputs) around the call, or
  add `REGS` to R's `;@ clobbers` line.

## Other editors (U7.5)

`crates/zx-lang-lsp` serves this crate over LSP 3.17 (`zx-lang-server`
on stdio) to VS Code, Zed, Neovim, Helix and Emacs: every call above,
diagnostics debounced with versions, T-states as inlay hints, rename as
one `WorkspaceEdit`. Set-ups and what was tried:
[docs/studio/EDITORS.md](../../docs/studio/EDITORS.md). Files are asm by
`.asm`, `.inc`, `.z80`, `.z80s` and `.s` (`Lang::of`).

## Threads

`Project` is not `Send` (the C AST holds `Rc`s): make it on the worker
thread that owns it and send requests over a channel
(`the_service_runs_on_a_worker_thread` in `tests/lang.rs`).

## Speed

`cargo test -p zx-lang --test lang speed -- --nocapture` prints the
table (check cold, unchanged and after an edit; completion; hover) for
glimmerwood2 and saltglass `main.c`, skerry-bas `main.bas` and the Kit's
`sprites.asm`. On 2026-12-07 (test profile, which is optimised):

| file | check (cold) | check (unchanged) | check (after an edit) | completion | hover |
|---|---|---|---|---|---|
| glimmerwood2/main.c | 13.0 ms | 0.12 ms | 13.1 ms | 0.40 ms (200 items) | 0.18 ms |
| saltglass/main.c | 7.0 ms | 0.10 ms | 7.3 ms | 0.30 ms (200 items) | 0.14 ms |
| skerry-bas/main.bas | 8.0 ms | 0.11 ms | 7.8 ms | 0.22 ms (200 items) | 0.12 ms |
| kit/demo/../sprites.asm | 8.1 ms | 0.03 ms | 3.1 ms | 0.06 ms (103 items) | 0.06 ms |

**U7.4: the asm check was superlinear** (a 36,000-line file: 7.1 s in
U7.3b's Editor, 17.6 s in the test profile): every diagnostic's span
(and `diag_at`) split the whole text into lines again. `Project` now
keeps each text's line table (`text_lines`, dropped when the text
changes). `cargo test -p zx-lang --test lang asm_check_scales --
--ignored --nocapture` (test profile, 2026-12-08):

| lines | wraps past 64K (errors) | after an edit | assembles | after an edit |
|---|---|---|---|---|
| 1,000 | 3.3 ms (3.32 ms/1k) | 2.9 ms | 1.8 ms (997 lines) | 1.8 ms |
| 10,000 | 32.1 ms (3.21 ms/1k) | 30.1 ms | 17.1 ms (9,997) | 17.9 ms |
| 36,000 | 132 ms (3.67 ms/1k, 39,520 diagnostics) | 135 ms | 61.1 ms (1.70 ms/1k) | 65.6 ms |

Every asm file of a game, checked: glimmerwood2 27 files in ~50 ms,
saltglass 21 in ~55 ms, skerry 26 in ~75 ms. `references` project-wide
(first call, every unit analysed): ~32 ms; `build()` of glimmerwood2:
~380 ms.

## Tests

`tests/lang.rs`, on the real games (`ferrite_games` serves their
generated assets): definition/reference round trips in each language;
hover of a Kit routine (contract) and a struct field; completion after
`->` and in asm operands; diagnostics on broken copies; T-states
(`ld a,(ix+5)` 19, `djnz` 13/8, `jr z` 12/7, LDIR 21/16); C and BASIC
line costs equal to `Build::listing`; renames whose builds are byte
identical (C locals/globals, a BASIC SUB, an asm routine called from C,
a typedef'd struct's field); rename conflicts refused; the C front end's
IR unchanged by the index; contended costs and label addresses after a
build; includes; the live contract check; BASIC record fields through
the variable's TYPE; the manifest; the worker-thread pattern; speed.
U7.4: `signature_help` (C, BASIC, asm `call`, a Kit routine's contract,
the active parameter), `quick_fixes` (each kind with its edits applied:
the text it should be, and for the include and clobber fixes, checked
again without the diagnostic; where no fix belongs, none) and `asm_check_scales` (ignored:
the table above, about linear).

## Not done yet

* asm macros: z80-asm has none (REPT/DUP only).
* C enum tags and `goto` labels are not indexed; a C header is checked
  through the first translation unit that includes it.
* BASIC: implicit variables are defined at their first use.
* Banking and stack-depth findings come only with `build()`.
* Rename has no preview of its own: the edits are the preview (U7.3b).
