# zxc

`zxc` compiles C, Ferrite BASIC and hand-written assembly for the ZX Spectrum and emits `.fdbg` debug information. Ferrite BASIC independently implements the Boriel ZX BASIC dialect created by José Manuel Rodríguez de la Rosa (“Boriel”). [Boriel attribution and licences](../../licenses/boriel/README.md)

```
zxc main.c                          # main.tap + main.fdbg
zxc main.c sprites.asm -o game --emit tap --emit fdbg --emit asm
zxc run main.c --release            # run main in a headless 48K, print the result and T-states
zxc main.c --emit ir -o -           # the IR after the profile's passes
zxc game.bas                        # BASIC (zxc-basic): game.tap + game.fdbg
zxc run game.bas                    # run it and print the screen (as text) and the border
zxc build games/mygame              # a game project (ferrite-game.toml, the Kit): tapes, .fdbg and build/include/kit.h etc. in its build/
zxc check --compat game.bas         # every BASIC feature of a later milestone it uses
zxc differ game.bas                 # against zxbc: screen, border and variables
zxc differ --fuzz 0 200 /tmp/bad    # 200 generated programs against zxbc
zxc oracle game.bas score lives     # what zxbc's build prints, and those variables
```

`differ` and `oracle` need zxbc, the development oracle (run only, never
read: the clean-room rule of DESIGN.md section 1): `tools/zxbc-oracle.sh`
installs zxbasic 1.19.0 in `target/zxbc-venv`; `ZXBC=path` names another.

Options (`zxc --help`):

| Option | Meaning |
|---|---|
| `-o NAME` | output name without extension (default: the first file's); `-o -` writes one `--emit` kind to standard output |
| `--emit KIND` | repeatable: `tap` (tape with a BASIC loader) and `fdbg` (debug info) by default; also `asm`, `ir`, `bin`, `lst` |
| `--release` / `--debug` | optimised build, or the debug profile (the default: every variable in memory at every statement) |
| `--org ADDR` | address of the compiled code (default 32768 with a C main; after the assembler with an asm main); `0x8000` and `$8000` work |
| `-D NAME[=VALUE]` | define a macro (VALUE defaults to 1) |
| `-I DIR` | search DIR for `#include <...>` |
| `--signed-char` | plain `char` is signed (default unsigned) |
| `--no-start` | no start-up code (a library called from assembler) |
| `--no-comments` | no source-line comments in the generated assembler |
| `--max-tstates N` | with `run`: give up after N T-states (default 210,000,000, about a minute) |
| `-h`, `--help` / `-V`, `--version` | help, version |

Exit codes: 0 success, 1 a build or run failure, 2 a bad command line.

Example:

```c
// fib.c
static unsigned fib(unsigned n) { unsigned a = 0, b = 1; while (n--) { unsigned t = a + b; a = b; b = t; } return a; }
int main(void) { int s = 0; for (int i = 0; i < 10; i++) s += fib(i); return s; }
```

```
$ zxc run fib.c
result 88 (0x0058), 16444 T-states
$ zxc fib.c && ls fib.*
fib.c  fib.fdbg  fib.tap      # LOAD "" runs it; PRINT USR shows main's value
```

Options: `--release` (mem2reg + simplification; the default profile is
`debug`: exact line stepping, every variable in memory at every
statement), `--org ADDR` (default 32768), `-D NAME[=VALUE]`, `-I DIR`,
`--signed-char`, `--no-start` (no start-up code: a library called from
assembler), `--emit tap|fdbg|asm|ir|bin|lst`.

BASIC example (`zxc run` prints the screen):

```basic
' hello.bas
DIM i AS UByte
FOR i = 1 TO 3
    PRINT INK i; "hello "; i * i
NEXT i
BORDER 1
```

```
$ zxc hello.bas && ls hello.*
hello.bas  hello.fdbg  hello.tap      # LOAD "" runs it and returns to BASIC
$ zxc run hello.bas
hello 1
hello 4
hello 9
                                 (rows 3-22 empty)
© 1982 Sinclair Research Ltd     (the booted machine's lower screen)
border 1
result 0 (0x0000), 42582 T-states
```

Library: `build_c`, `build_basic`, `build_ir`, `build_asm` return a `Build` (IR,
backend output, assembler text with the origin of every line, the
assembly, `DebugInfo`, entry point, BSS range); `image()`, `tap(name)`,
`fdbg()`, `listing(ListingOf::Function(name) | Lines {..})` (the
generated code with its C lines, addresses, sizes and T-states: the AI's
`compile` tool). `check_basic` gives every diagnostic of a BASIC program
(`check --compat`); `zxc_basic` is re-exported. Feature `run` (default):
`run::run`, `run::Session` (step a build on a headless `zx::Machine`),
`run::screen_text`; `differ` (zxc against zxbc: `ours`, `theirs`,
`compare`) and `zxbc` (finding and running zxbc).

Projects: `zxc::project::build_project(&manifest, read)` is the one build
path of the studio, the AI tools, ferrite-games and zx-unit. `source` is
`.asm` (assembled as written, `include "file"` expanded; byte-identical to
the old zx-pack path), `.c` or `.bas`; `sources = [...]` adds C, BASIC
and asm files (`.h` and `.bi` are only included);
`[compile] opt = "debug" | "balanced" | "speed" | "size"`, `org`;
`[c] signed_char`, `[compile] heap` (bytes, default 4768) and `checks`.
An asm main calls `__zxc_init` before compiled code and calls C as `call
_name` (default ABI); C calls asm through `__contract("...")`
declarations, or through `asm.h` (generated from the project's asm `;@`
lines).

BASIC in projects: a `.bas` main (its statements outside SUBs are the
main program) or `.bas` sources beside a C or asm main (SUBs and
FUNCTIONs only). BASIC and C are compiled into one program
(`zxc_ir::link`): each calls the other's functions by name (BASIC
declares C functions with `DECLARE FUNCTION`, C BASIC ones with a
prototype); `#include "kit.bas"` and `"asm.bas"` are the generated
bindings. `[basic]` sets `array_base`, `string_base` (0 or 1),
`ignore_case`, `explicit`, `strict` (zxbc's options of those names) and
`fallback` (`"zxbc"`, the default while the conformance corpus is below
100%, or `"none"`) with `zxbc = "path"`. The fallback (DESIGN.md decision
8) builds a BASIC-only program whose only errors are features of a later
milestone with zxbc, whole: each such feature is a warning, a line of
`ProjectBuild::gaps` and of `build/compat-gaps.log`; a user error is never
handed to zxbc.

The Game Kit (`kit = true` or a `[kit]` section; `zxc::kit`):
`build_project_with(&manifest, read, list)` finds the Kit's modules in
`[kit] path` (default `kit`; `list` lists a directory, `project::lister`
for a disk folder), takes `[kit] modules = [...]` (plus what they `use`,
plus `core`; all without it) and the `[kit]` config keys, writes
`build/kit.asm` (configs, then the layout: `contended` reserves up from
$5B00, `fast`/`draw` down from `STACK_TOP - STACK_SIZE`, the heap as a
contended block, an assert keeping compiled code below the fast blocks),
generates `build/include/kit.h` and `kit.bas` (`ProjectBuild::generated`,
served to `#include "kit.h"`) and, with a C main, uses the Kit start-up
(`kitstart`). `KitBuild::report()` lists the layout.

```c
#include "kit.h"

void dial(uint8_t elapsed) { /* ... */ }

int main(void)
{
    kit_init();
    kit_fr_init(1);
    kit_fr_tasks_init();
    kit_fr_task_add(dial, 4, 0);            /* a C function as a Kit task */
    kit_sprite *s = kit_spr_slot(0);        /* IX result, typed record */
    s->x = 100;
    for (;;)
        kit_fr_tasks(kit_fr_update(4));
}
```

The result carries zx-pack's tapes and report, the program (assembler text with `origin(line)` -> file:line,
assembly, IR, debug info) and the files read.

Programs start at `__zxc_start` (runtime `start`): it keeps what BASIC
needs (IY, HL', SP), zeroes the zero-initialised data, calls `main` and
returns its value in BC, so `PRINT USR 32768` shows it.

## Tests

* `tests/corpus.rs`: the C corpus (`tests/corpus/*.c`, `// expect:` values)
  in both profiles on the emulated Spectrum and in the IR interpreter;
  programs marked `// host: yes` also against gcc/clang when installed.
* `tests/fuzz.rs`: random programs (`zxc_c::fuzz`) in both profiles against
  the interpreter and the host compiler; failures are reduced before they
  are reported. 300 seeds normally; `cargo test -p zxc --test fuzz --
  --ignored fuzz_10000` for the milestone run.
* `tests/debug.rs`: stepping compiled programs (statement trace equals the
  interpreter's), variables at breakpoints in both profiles, unwinding
  through static and IX frames, writing a variable at a breakpoint,
  `.fdbg` round trip, debug info for hand-written assembler.
* `tests/sdcc.rs`: SDCC (`sdcc -mz80`, optional, dev-time only) as a second
  oracle and T-state/size scoreboard; skipped when SDCC is not installed.
* `tests/bench.rs`: T-states of the corpus against `bench/baseline.txt`.
* `tests/project.rs`: project builds (C main with C/asm sources, asm main
  calling C, plain asm unchanged, errors at file:line, listings), and a
  Kit-style module calling C functions stored in a `fn<...>` record field.
* `tests/cost_table.rs`: the backend's size/T-state model against z80-asm
  and the Z80 core for every instruction form it emits.
* `tests/basic_corpus.rs`: the BASIC conformance corpus (`tests/basic/*.bas`,
  B1, and `tests/basic/compat/*.bas`, later milestones): `STATUS` ("compiled
  by zxc / total" and the gaps by code), each screen against
  `tests/basic/expected/` (blessed from zxbc with `ZXC_BLESS=1`), and with
  zxbc installed the differential run of the corpus and of generated
  programs.
* `tests/basic_oracle.rs`: the dialect rules the documentation leaves open,
  each settled by an experiment with zxbc and kept as a named test.
* `tests/basic_project.rs`: BASIC in projects (with C and asm, calls both
  ways, `[basic]`, errors, the fallback and its gap log, `@label`).
* `tests/basic_debug.rs`: stepping BASIC at `debug` (statement trace equals
  the interpreter's), variables (Strings, arrays) at breakpoints,
  unwinding through SUBs and recursion, a write at a breakpoint, ASM lines.
* `tests/basic_beep.rs`: a constant BEEP calls BEEPER with exactly what the
  ROM's BEEP works out.
