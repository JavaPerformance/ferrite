# zx-unit

Z80 unit tests for Ferrite game projects. A test calls one routine of the
game on an emulated Spectrum with given registers and memory, runs it to
its `RET`, and checks what came out: registers, flags, memory, the screen
(text, attributes, pixels, a PNG snapshot), how it ended, and how many
T-states it took ("`draw_sprite` must stay under 2,500 T").

One runner serves everybody:

* the app's **Project tab** (Tests, under Files: Run all, ✔/✖ with the
  T-states, click a test for its diff and links to the test and the
  routine, "New test for…" writes a skeleton, optional run after each
  build);
* the command line: `ferrite --test-project DIR [--test-filter TEXT]
  [--update-snapshots]` prints the results and exits 0 (all passed), 1 (a
  test failed) or 2 (the project did not build);
* the AI designer's `run_tests` tool (ferrite-ai), whose `call_routine`
  tool runs on this crate's [`call`](src/call.rs) too;
* `cargo test -p ferrite-games` (the Kit's and Glimmerwood's tests);
* later, Ferrite's BASIC and C compilers (`Program::from_image` takes an
  assembled image and its symbols; see docs/compilers/DESIGN.md).

No `ai` feature is needed: the crate depends on the emulator (`zx`), the
assembler, `zxc` and `zx-pack` (to build the project: the compilers' driver
without its `run` feature) and `zx-gfx` (PNG snapshots).

## How a run works

1. Build the project once from its current sources (`ferrite-game.toml`,
   `include` expanded, C sources compiled: `zxc::project`, the studio's
   build; a `.tap` without turbo). `Program::project` keeps the build
   (assembled text with the origin of every line, `.fdbg` debug info).
2. Load it into a fresh machine of the project's model (or the file's
   `model`) through the ROM with fast loading, stop at the entry point,
   eject the tape, clear the screen (black ink on white paper, as after
   `CLS`, so the loader's messages do not get into the tests) and
   advance to just after the start of a frame (T-state 64 or later, top
   border: no contention for routines shorter than about 14,000 T).
3. Per file: run `[setup]` from that state; then every test starts from
   the state after the setup. Nothing a test does reaches the next one.
   The same sources give the same T-states every time.

A test's routine is called with a return address pushed on its stack and
runs until that `RET` (SP back), its T-state limit, `HALT` with interrupts
off, a jump to 0000 or into screen memory, or a breakpoint. Interrupts are
off (DI) unless the test says `interrupts = true`. The T-states count from
the routine's first instruction to its `RET` included (no `CALL`).

## The test file format

`tests/*.toml` in the project (TOML). Numbers are decimal or `0x...`; any
value may be a string holding a number (`"$4000"`, `"#FF"`, `"%1010"`,
`"'A'"`), a label of the assembly (`"player_x"`, `"main.loop"`), or a label
with an offset (`"table+4"`). Negative 8-bit values are fine (`A = -1`).

```toml
# tests/maths.toml
model = "128k"                 # optional: 48k (default: the project's), 128k, plus2, plus3...

[setup]                        # optional, before every test of this file
call = "init"                  # a routine to run first (it must return)
registers = { IY = 0x5C3A }
memory = [{ address = "level", value = 3 }]
sp = "STACK_TOP"               # the stack for setup and tests (default: as loaded)

[[test]]
name = "mul8: 7 x 6"
routine = "mul8"               # label or address
registers = { A = 7, E = 6 }   # A F B C D E H L I, AF BC DE HL IX IY, alt = { HL = 1 } (or "HL'")
memory = [                     # pokes before the call
    { address = "buf", hex = "01 02 03" },
    { address = "buf+3", bytes = [4, 5] },
    { address = "score", value = 1000, size = 2 },   # little-endian word
    { address = "name", text = "PIP" },
]
expect = { HL = 42, flags = "Z NC" }       # registers; flags: Z NZ C NC M P PE PO
max_cost = 400                 # T-states upper bound (a performance test)
```

### Inputs

| Key | Meaning |
|---|---|
| `name` | Shown in the results (default: the routine). |
| `routine` | Label or address to call. **Required.** |
| `registers` | Register values before the call (SP is not set here: use `sp`). |
| `memory` | Pokes: `{ address, hex }`, `{ address, bytes }`, `{ address, value, size = 1 \| 2 }` (size 1 for -128..255 otherwise 2) or `{ address, text }`. |
| `sp` | The stack pointer for the call (default: setup's or the program's). Must have room below it in RAM. |
| `interrupts` | `true`: EI during the call (the program's interrupt mode and handler). Default `false`. |
| `max_tstates` | Give up after this many T-states (default 2 frames, or `max_cost` + a frame; at most 100 frames). |
| `breakpoints` | Addresses or labels that stop the routine (`stop = "breakpoint"`). |

### Expectations

| Key | Checks |
|---|---|
| `expect` | Registers exactly (`HL = 42`, `A = "MAXV"`), masked (`F = { value = 0x40, mask = 0x40 }`), the alternate set (`alt = { HL = 5 }`), and `flags`: a string of conditions (`"Z NC"`, `"M PE"`) or a table (`{ Z = true, C = false, S, H, PV, N }`). Registers not named are not checked. |
| `expect_memory` | One table or a list: `{ address, hex \| bytes \| value [, size] \| text [, mask] }`; with `mask`, only those bits of each byte. |
| `expect_text` | The screen read as text (the ROM font, or the program's own font): `"GAME OVER"` (contains), or a table `{ contains \| equals \| not_contains = "...", row = 0, font = "FONT" \| glyphs = "GLYPHS" }` (`font`: 8 bytes per character from code 32 at a label, as the ROM font; `glyphs`: the Kit's glyph planes, line n of code c at GLYPHS + n*256 + c). `equals` compares the row's text with trailing spaces trimmed. |
| `expect_screen` | One table or a list: `{ x, y, w, h, unit = "cells" (default) \| "pixels", attrs \| pixels \| png }`. `attrs`: one byte for every cell (`0x47`, a label) or hex for each cell, row by row. `pixels`: one byte for every bitmap byte or hex row by row, left to right (byte-aligned regions). `png`: compare the region's picture (screen memory as the Spectrum shows it, no border, 1x) with a PNG in the project. |
| `max_cost` | The routine's T-states must be at most this. The results always show the T-states, with the limit. |
| `returns` / `stop` | Default: the routine must return. `returns = false`: must not return (e.g. a main loop, checked up to `max_tstates`). `stop = "limit" \| "halt" \| "breakpoint" \| "crash"`: must end that way. |

Unknown keys are errors (with the list of valid ones), so a typo does not
silently test nothing. A file that does not parse fails as one result at
its line; the other files still run.

### Compiled functions

In a project with C or BASIC sources a test can call a compiled function
(a C function, a BASIC SUB or FUNCTION) by name instead of a routine: the
arguments go where the function's calling convention puts them (the
default: A/HL, E/DE, C/BC; 32-bit in DEHL or BCDE; the rest on the stack,
pushed right to left, caller pops; BASIC `STDCALL` / `FASTCALL`: words on
the stack, 8-bit values in the high byte, the callee pops, FASTCALL's
first in A/HL/DEHL), the result is read from A, HL or DEHL, and a failure
names the function's source line (and the line where it stopped, if it
did not return). BASIC names match in any case when only one does.

```toml
[[test]]
name = "scale"
function = "scale"             # a C function (or BASIC SUB/FUNCTION) of the project
args = { x = -5, k = 3 }       # by parameter name, or a list [-5, 3]
expect = { result = -15 }      # the return value (negative numbers allowed)
max_cost = 600
```

The other keys (`memory`, `expect_memory`, `max_cost`, ...) work as for
routines.

A routine with a `;@` contract (the project's asm, the Kit, the runtime)
takes `args` the same way, placed where its contract says:

```toml
[[test]]
name = "mul_add by name"
routine = "mul_add"            # ;@ mul_add(A=a:u8, E=b:u8, BC=c:u16) -> HL=r:u16
args = { c = 1000, b = 7, a = 6 }
expect = { HL = 1042 }
```

### Measured costs

`ferrite --test-project DIR --measure` prints, for every routine with a
contract that a passing test called, the T-states measured (min..max)
beside its `;@ cost` and whether the cost holds; `--write-costs` writes
the measured cost into the `;@` lines of the routines whose cost is
missing or does not hold (`measure::write_back`; costs with per-item
terms are only reported).

### PNG snapshots

`png = "tests/shots/title.png"` compares pixel for pixel. When the file is
missing or differs, the test fails ("no snapshot yet" / how many pixels
differ); run with `--update-snapshots` (CLI), `update_snapshots: true`
(`run_tests`, with the AI approval for writing the file) or
`FERRITE_UPDATE_SNAPSHOTS=1 cargo test -p ferrite-games --test unit` to
write them, and look at the PNG before keeping it. Prefer `attrs`,
`pixels` or `expect_text` when they say enough: they show what differs.

## The results

```text
Tested Game: 15 tests in 2 files: 14 passed, 1 failed (102 ms: build 90, load 10)
ok    tests/game.toml  print_str draws the title  5285 T (max 6000)
FAIL  tests/game.toml:12  cell_attr off by one (wrong on purpose)  88 T (max 80)
      cost: 88 T > max_cost 80 (+8 T, 10 %)
      HL: expected 5844 (22596), got 5845 (22597)
ok    tests/kit.toml  cell_pix: column 5, row 10  77 T (max 77)
...
```

Failures show expected against actual with labels (`result (8030):
expected 07, got 05`, `flags: expected Z, got NZ (F=00: none)`), the screen
text around a text mismatch, and the first differing cells of a screen
region. `Report::text(max_passes)` lists at most that many passing tests
(the AI tool shows 40).

## API

```rust
use zx_unit::{DirProject, Options, run_project};

let mut project = DirProject::new("games/my-game");
// Files served from memory first (generated assets, extra test files):
project.overlay.insert("gen/sprites.asm".into(), generated_bytes);
let report = run_project(&project, &Options { filter: Some("collide".into()), ..Default::default() });
println!("{}", report.text(40));
assert!(report.ok());
```

* `ProjectFiles` (read, list `tests/*.toml`, write snapshots): `DirProject`
  is a directory plus an overlay; ferrite-ai implements it over its
  confined workspace.
* `Program::build(&project)` / `Program::from_image(title, model, chunks,
  symbols)`, then `run_files(&program, &files, &project, &opts)` with
  `spec::parse(path, text)` or `TestSpec`s built in code.
* `call::call(&mut machine, &CallSpec)` runs one routine on any machine
  and returns a `Call` (how it ended, T-states, CPU before/after, memory
  before, stack depth): the AI's `call_routine` uses it on the shared
  machine and reports it in its own words.
* `function::contract(&build, name)` (a compiled function's contract in
  its convention), `function::find`, `function::stacking` (BASIC STDCALL /
  FASTCALL: 8-bit values in the high byte, bytes the callee pops),
  `function::place` / `place_with` (registers and stack bytes for named or
  positional arguments), `function::outputs(&contract, &cpu)` (the outputs
  decoded by type): the AI's `call_routine args` uses them. `CallSpec`'s
  `callee_pops` is where SP must end for a callee-popped call.
* `measure::measure(&project, &report, &files)`, `measure::text`,
  `measure::write_back`: tests' T-states against the contracts' costs.
* `skeleton(routine, header_comment)`: a `[[test]]` template ("New test
  for…").
* `routines::parse(text)`: global code labels and their header comments;
  `ocr::screen_text`: the screen as text.

## Tests

`cargo test -p zx-unit`: a small project (add two numbers with an exact
cost of 31 T, a deliberately failing test with every kind of diff, a loop
that must not return, HALT with interrupts off and on, text, attributes and
a PNG snapshot written then compared, a setup routine, a 128K file),
build errors located in the sources, a bad test file at its line, and
tests run on an assembled image (`Program::from_image`) with `TestSpec`s
from code. `tests/c_project.rs`: a C project (C functions by name and by
position, six arguments, a routine by contract args) and BASIC SUBs and
FUNCTIONs (default, STDCALL, FASTCALL, memory, a failure at its BASIC
line). The Kit's and
Glimmerwood's tests run in `cargo test -p ferrite-games --test unit`.
