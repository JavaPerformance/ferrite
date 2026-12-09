# Compilers: progress log (M1, M4, M2, M3, M5, M6, M7, M8, M9, M10a, M10b, M11, M12)

Status 2026-12-07: M1, M4, M2, M3 and M5 complete except the items under
"Known gaps" and "Next" (M3's acceptance targets are met; its leftovers
are under "M3: what remains"; M5's under "M5: what remains"). M6 and
M6.5 are built; their leftovers are under "M6.5 status". M8 (128K
banking) is built: "M8" below. M9 (C code quality on game code; `--next`
on by default) is in "M9" below; M10a (DJNZ in `--next`; contention and
branch probabilities opt-in; `iy-ptr` removed) in "M10a". M11 (compiled
code size: compact code, opt-in) is in "M11" below.

M12 (code size, from the LLVM/SDCC study, 2026-12-08): see "M12" below
and [STUDY-LLVM-SDCC.md](STUDY-LLVM-SDCC.md). M12a (items 1, 2 and 9)
is done: "M12a" below; M12b is proposed; register allocation is after 1.0.

Milestone M1 of [DESIGN.md](DESIGN.md): IR, Z80 backend, C front end,
contracts, debug info, runtime, driver, one build path. Decisions taken
while building it are in DESIGN.md, "M1 decisions".

## Done

| crate | what |
|---|---|
| `zx-romfp` | the ROM 5-byte floating point split out of `zx-basic` (re-exported as `zx_basic::romfp`; zx-basic's tests pass) |
| `zxc-debug` | `.fdbg` model, JSON writer/reader, queries: line table, breakpoints, scopes, variables and location lists, value formatting, unwinding |
| `zxc-ir` | typed SSA IR with block parameters, text form, verifier, interpreter (statement trace), passes: mem2reg, simplify, debugify, call graph |
| `zxc-contract` | `;@` parser, register sets, default ABI, static contract checker |
| `zxc-rt` | runtime modules with `;@` contracts: start-up/exit, `__zxc_init`, 16/32-bit multiply, divide, shifts, `string.h`, `stdlib.h`; headers `string.h`, `stdlib.h`, `zx.h` |
| `zxc-c` | C99 subset with 16-bit int: preprocessor, parser/type checker, lowering to IR with full debug info; csmith-style generator and reducer |
| `zxc-z80` | stage-1 backend: instruction selection over a register cache, static frames overlaid on the call graph, IX frames for recursion/interrupts, default ABI and contract calls, home coalescing, parallel copies, compare/branch fusion, JR relaxation; per-line locations, CFA, variable locations, call sites; exact cost model |
| `zxc` | driver library and CLI (`zxc FILE...`, `zxc run`), `.fdbg` for C and asm, headless runner (`run` feature), `zxc::project::build_project`: the one build path (asm main, C main, `sources`, `[compile]`, `[c]`) |
| `zx-pack` | `package(&Manifest, &Assembly, read)` split from `build`; manifest keys `sources`, `[compile] opt/org`, `[c] signed_char` |
| one build path | the studio (`crates/ferrite/src/project.rs`: build, live reload, `build/<name>.fdbg`), `ferrite-ai` (`build`, `assemble`, `run_build`), `ferrite-games` and `zx-unit` all build through `zxc::project::build_project`; the Kit demo and Glimmerwood build byte-identically to the old path (`ferrite-games/tests/build_path.rs`) |
| Kit `;@` | all 92 Kit routines (and 3 hooks) carry `;@` contracts (comments only; tapes identical); `ferrite-games/tests/kit_contracts.rs` checks them statically and by running them, costs measured (fixed: cell_pix 77, cell_attr 88, print_glyph 386 T and 20 more drifts) |
| tools | zx-unit's header parser and the AI `routines` tool understand `;@`; the AI designer prompt teaches it in one sentence; zx-unit calls C functions by name (`function`, `args`, `expect = { result }`) and reports failures at the function's source line and where it stopped |

Example:

```
$ cat fib.c
static unsigned fib(unsigned n) { unsigned a = 0, b = 1; while (n--) { unsigned t = a + b; a = b; b = t; } return a; }
int main(void) { int s = 0; for (int i = 0; i < 10; i++) s += fib(i); return s; }
$ zxc run fib.c               # result 88, 16444 T-states (debug profile)
$ zxc run fib.c --release     # result 88, 14666 T-states
$ zxc fib.c                   # fib.tap (LOAD ""; PRINT USR shows 88) + fib.fdbg
```

## Numbers (2026-12-06)

* Corpus (72 C programs, `crates/zxc/tests/corpus`): all pass in both
  profiles on the emulated 48K, equal to the IR interpreter and to the
  `// expect:` values; the 66 portable ones also equal gcc.
* Random programs: 300 seeds per normal test run in both profiles against
  the interpreter and gcc (the `zxc-c` front-end fuzz also covered 10 300
  seeds against gcc and the interpreter).
* Cost model: every instruction form the backend emits for the corpus and
  40 random programs (about 6 000 forms) matches z80-asm's size and the Z80
  core's T-states.
* Benchmark baseline (`crates/zxc/bench/baseline.txt`): corpus total
  24.6 M T-states release, 28.7 M debug.
* SDCC 4.5.0 scoreboard (`cargo test -p zxc --test sdcc -- --ignored`,
  68 programs both compile; `main`'s T-states on the Z80 core): zxc
  release needs 24.4 M T-states where SDCC needs 15.4 M (1.59x in total,
  geometric mean 1.37x, 11 programs faster than SDCC, e.g. 032 callbacks
  0.87x, 036 goto 0.88x, 056 matrix 0.95x; worst 039 mutual recursion
  4.1x and 038 recursion 2.3x: IX frames); code 31.4 KB vs 20.1 KB (1.56x).
  SDCC disagrees with the corpus on two programs: 008 relies on zxc's
  defined division by zero, and in 009 SDCC evaluates `-1 < 0u` as true
  (with a 16-bit int it is false).
* The 10 000-seed run (`fuzz_10000`): no mismatch between the emulated
  Spectrum (both profiles), the IR interpreter and gcc.

## Running the tests

```
export CARGO_TARGET_DIR=target/agent-zxc
nice -n 10 cargo test -j 8 -p zx-romfp -p zxc-debug -p zxc-ir -p zxc-contract \
    -p zxc-rt -p zxc-z80 -p zxc-c -p zxc-basic -p zxc -- --test-threads 8
tools/zxbc-oracle.sh                       # zxbc 1.19.0 into target/zxbc-venv (BASIC oracle;
                                           # without it the differential parts are skipped)
target/.../zxc differ --fuzz 5000 200 /tmp/bad   # more generated BASIC programs vs zxbc
nice -n 10 cargo test -p zxc --test fuzz -- --ignored fuzz_10000    # milestone run
nice -n 10 cargo test -p zxc --test sdcc -- --ignored --nocapture   # needs sdcc with z80
ZXC_BENCH_UPDATE=1 cargo test -p zxc --test bench                  # refresh the baseline
# integration: build path, Kit contracts, tools
nice -n 10 cargo test -j 8 -p zx-pack -p zx-unit -p ferrite-ai -p ferrite-games -p zx-basic
(cd crates/ferrite && nice -n 10 cargo test -j 8)                 # the studio (own workspace)
```

Last full run at M1 (2026-12-06): 289 test functions passed, 1 failed (the
autopilot test above), 5 ignored, across the 13 crates; the studio 84
passed, 1 ignored.

`crates/zxc/tests`: `corpus.rs` (both profiles, interpreter, gcc),
`fuzz.rs`, `debug.rs` (stepping vs the interpreter's statement trace,
variables at breakpoints, unwinding, writes), `cost_table.rs`,
`project.rs`, `bench.rs`, `sdcc.rs`.

## Front-end additions for the language service (U7.3a, 2026-12-07)

`crates/zx-lang` (the studio's language service) reads names from the
real front ends. Two small, additive changes; with them unused, output
is byte-identical:

* `zxc-c`: an opt-in **name index**. `Parser::index: Option<Vec<NameEvent>>`
  (None unless asked for) records each definition and use the parser
  resolves (`NameKind`: local, global, function, typedef with its type,
  enum constant, struct/enum tag, field, also designated `.field =`) at
  its `Pos`; every hook is a no-op when the index is None.
  `compile_indexed(sources, include, opts)` is `compile` plus a
  `TuIndex` (the typed `Tu`, the files read, the events, the macros) per
  translation unit; `compile` itself is unchanged (`compile_inner(.., None)`).
* `z80-asm`: `z80_asm::tooling` (new module): `tokens(line)`,
  `line(text)` (label, EQU, statements with keyword, instruction and
  operand columns), `mnemonics()`, `directives()`, `is_register()`, on
  the assembler's own line reader (`DIRECTIVES` became `pub(crate)`).

Proof: zx-lang's `the_c_front_end_is_unchanged_by_the_index` compiles
glimmerwood2, saltglass, skerry and the Kit's demo-c `main.c` with
`compile` and `compile_indexed` and compares the printed IR and the
warnings; the `zxc-c` and `z80-asm` suites and ferrite-games
`kit_contracts`, `kit_c`, `kit_basic`, `kit1_identity` and `showcase`
pass after the change.

## M12: code size, from the LLVM/SDCC study (planned 2026-12-08)

### Why

The user asked (2026-12-08, about 03:55): "could LLVM teach us something
about optimisation tricks to help with C performance and size?" Both
LLVM 23 (`clang`, `opt`; msp430 and avr targets, no Z80) and SDCC 4.5
(`-mz80`) were already installed, so a 1.5-hour, measure-only study
compared them with zxc. It changed no compiler code. Report:
[STUDY-LLVM-SDCC.md](STUDY-LLVM-SDCC.md); scripts, shim headers and
full listings: [study/](study/). Only the compilers' output was
compared; neither compiler's source was read.

### What it found

* **The scoreboard's 1.8x size gap with SDCC is mostly zxc's runtime,
  not the compiled C.** On the 70 scoreboard programs:

  | | zxc release | SDCC |
  |---|---:|---:|
  | compiled C | 22,750 | 17,375 (zxc 1.31x) |
  | runtime / library | 16,096 | 2,424 |

* **The runtime is linked a module at a time.** One divide brings in
  every 16- and 32-bit, signed and unsigned divide, plus negation (335
  B). One multiply brings in `mul16`, `mul32` and `umul16x32` (366 B).
  One string function brings in the whole string module (about 160 B).
  Over 76 programs, 17,021 runtime bytes were linked and 6,508 were
  reachable from the program: 62 % are never called. I checked this on
  a one-line program with one unsigned 16-bit divide: its listing has
  `__zxc_udiv16`, `__zxc_sdiv16`, `__zxc_udiv32`, `__zxc_sdiv32`,
  `__zxc_neg32` and the rest.
* **On real games SDCC is not smaller:**

  | | zxc | SDCC `--opt-code-size` | SDCC, allocator effort raised (17x compile time) |
  |---|---:|---:|---:|
  | *Glimmerwood 2* | 8,634 | 9,731 | 8,664 |
  | *Saltglass* | 8,401 | 7,762 | 7,187 |

  SDCC can't use the Kit's `;@` register contracts, so it passes Kit
  arguments on the stack.
* **LLVM's machine-independent optimisations have little to add on
  game code.** Its IR is about 3 % smaller than zxc's `-Os` IR on the
  functions both keep. Applied by hand and measured with zxc:
  * zeroing loops into `memset`: −52 B on GW2;
  * removing a constant argument: −7 B;
  * moving a load into the one block that uses it: −79 B and −12 %
    time on the corpus program `qs`, but there are only 2-3 such places
    in the games.
* **Stack frame and local-variable traffic is the largest byte class
  for both compilers:** about 39 % of the corpus code. Raising SDCC's
  allocator effort cut its frame bytes by 17 %. That measures what
  better register allocation is worth, and it is the only route to a
  large saving on game code.
* **zxc already wins on speed** (0.83x SDCC's T-states on the same
  programs).

### The candidates (M = measured, E = estimated)

| # | Change | Corpus | Games | Speed | Risk | Hours | Status |
|---|---|---|---|---|---|---:|---|
| 1 | Link only the runtime routines a program reaches (per routine, not per module) | −10.5 KB (M, upper bound) | Saltglass about −119 B (E), GW2 about 0 | none | low | 2-3 | **M12a, done**: −10,265 B on the scoreboard, Saltglass −123 B |
| 2 | Drop C functions nothing references (27 non-`static` functions that are inlined everywhere but still emitted) | −1,405 B (M) | 0 (the games use `static`) | none | low | 1-2 | **M12a, done**: −1,367 B on the scoreboard |
| 9 | Scoreboard: report `-Os` next to release, and the C apart from the runtime | — | — | — | none | 0.5 | **M12a, done** |
| 3 | Save a value across a call with `push`/`pop` (2 B, 21 T) instead of a store to its static home and a reload (6-8 B, 32-40 T) | ≥ −396 B (E) | ≥ −73 B (E) | faster | medium | 4-6 | **M12b step 1, done** (`call-save`, in `--next`): with `stack-args`, scoreboard C −562 B, GW2 −130 B, Saltglass −30 B (not in IX frames, where Saltglass's code is: −227 B there needs a stack location for pushed variables) |
| 4 | Register arguments for the 32-bit helpers (no trip through `__zxc_l`/`__zxc_r`) | −300 to −400 B (E) | about 0 | faster | medium | 3-4 | M12b, proposed |
| 5 | Use stack arguments where they are, or have callers store into the callee's static slots, instead of the 24-byte `push`/`ldir`/`pop` copy | −150 to −250 B (E) | −40 to −60 B (E) | faster | low-medium | 2-3 | **M12b step 1, half done** (`stack-args`, in `--next`): the copy keeps the register arguments with `exx` (−6 B, −76 T a function; scoreboard −18 B, GW2 −6 B, Saltglass −6 B); callers storing into the slots left (DESIGN.md "M12b step 1 decisions") |
| 6 | Zeroing loops and runs of stores into `memset` | small | GW2 −52 to −56 B (M) | cold code only | low | 1-2 | M12b, proposed |
| 6b | Move loads and pure computations into the one successor block that uses them | `qs` −79 B, −12 % T (M) | −10 to −30 B (E) | faster | low-medium | 2-3 | M12b, proposed |
| 7 | Remove constant or unused arguments | about 0 | −7 B (M) | — | low | 1-2 | not planned |
| 8 | Register allocation: a bounded optimal search for hot or small functions (as SDCC does, after Krause's published method), PBQP for the cross-block choice in `ra.rs`, and no write-back-then-reload in the register cache | −5 to −10 % of C (E) | −400 to −850 B (E) | faster | high | 20-40 | **round 1 done 2026-12-08** (2.5 h, user's choice): diagnosis, and `ptr-chain`, `fold-load`, `lazy-phi` (`--next` defaults; `ZXC_NEXT_EXTRA=no-ra1` takes them out): c/blit_step −54 % T (the compiler's share of the blit gap 2.30x -> 1.06x), GW2 C −45 B, step −0.5 %; next rounds planned in "Register allocation, round 1"; **round 2 done 2026-12-08** (2.7 h): `cold-calls`, `mem-ctr`, `chain-walk`, `jump-thread` (`--next` defaults; `ZXC_NEXT_EXTRA=no-ra2` takes them out): c/blit_step −4.4 % T (the compiler's share 1.06x -> 1.01x), bench geomean 2.433x -> 2.460x, GW2 C −37 B, step −3.2 %, enemies_update −2.2 %, the whole update −1.5 %, Low Orbit −22 B (round 1's +12 B gone), the Kit's demo-c +7 B, Saltglass −3 B and not slower; next rounds in "Register allocation, round 2" |

### Decisions

* **User, 2026-12-08:** "#1 and #2 are no brainers". M12a builds them,
  with item 9 so the scoreboard shows the effect.
* **Recommended, not yet decided:** M12b (items 3-6b, about 12 hours).
  These are small but real savings on games, and faster code.
* **Recommended:** register allocation (item 8) waits until after 1.0. It
  is the only large lever left on game code, but it is the riskiest
  piece of work in the compiler. Even then *Glimmerwood 2* would not fit
  the 48K: that needs its data moved (M11, K18).
* **LLVM's Z80 port (out of tree) was not tried.** It is a large download
  and hours of building, and SDCC is the better Z80 yardstick.

### M12a: the runtime by routine, unreferenced functions left out (built 2026-12-08)

Items 1, 2 and 9. Decisions in DESIGN.md "M12a decisions".

**Built:**

* **The runtime is linked by routine** (`rt-strip`, every profile, C and
  BASIC, rom and kit). `zxc_rt::closure_for` still picks the modules;
  `crates/zxc/src/strip.rs` (the `[kit] strip` planner, with a runtime
  piece kind) then keeps the routines the program reaches, in one plan
  with the project's asm, the compiled code, data, banking stubs and the
  entry point. Fall-through, jumps into another routine's tail, tables,
  local labels and conditional assembly are modelled; no module had to
  stay whole. Left-out lines are `; (unused)` in the listing, a module of
  which nothing is reached is not linked (`; runtime: scratch (nothing
  used)`), and runtime zeroed variables are placed only when named. The
  runtime's sources are unchanged.
* **Unreferenced compiled functions go from release builds**
  (`dead-fns`, `crates/zxc/src/deadfns.rs`): after optimisation, before
  the back end; references are calls, addresses taken (also in global
  initial values), any hand-written asm of the build, inline asm (also a
  function whose inline asm defines a global label: `fastplot.bas`),
  `main`, interrupt handlers, `static` functions, fixed bank plans.
  Kept with C `__attribute__((used))` / `__used` or BASIC `#pragma
  zxc_used` (new: `FnAttrs::used` in zxc-ir, zxc-c's parser, zxc-basic's
  pragma). Debug builds keep every function; zx-unit builds through the
  new `zxc::project::build_project_for_calls` (`dead-fns` off) because
  its tests call functions by name, and so do ferrite-ai's `compile`,
  `routines`, `call_routine` and `assemble` (`tools/build.rs`,
  `tools/routine.rs`); `build` and `run_build` use the real build.
  Unreferenced globals are not dropped (DESIGN.md says why).
* **Switches**: `rt-strip` and `dead-fns` are `Opt` names
  (`--fno-rt-strip`, `--fno-dead-fns`, `ZXC_OFF=rt-strip,dead-fns`). With
  both off every game and the scoreboard are byte-identical to before.
* **The scoreboard** (`crates/zxc/tests/sdcc.rs`) builds `-Os` too and
  splits zxc's code into compiled C, runtime and start-up.
* **Tests**: `crates/zxc/tests/m12a.rs` (a one-divide program links one
  divide in both profiles, the debugger's runtime view, routines reached
  through the runtime, checked heap; what `dead-fns` removes and keeps,
  both profiles; BASIC and `zxc_used`), `strip::tests::the_runtime_by_routine`;
  `ferrite-games` `m9_sizes::m12a_changes_timing_only`.
* **Tests changed**: seven tests looked at a function that `main` inlines
  everywhere (`sq` in debug.rs, `twice` in project.rs, `id_near` in two
  banking.rs tests, `draw` and `get` in banking_m81.rs, BASIC `setup` and
  `hot` in M11's `basic_pragma_marks_cold`); they now mark it `used` /
  `zxc_used`, which reproduces the build they were written for.

**Numbers.** The scoreboard (70 programs that SDCC 4.5 also compiles;
code bytes; T-states of `main` unchanged at 12,737,320, 0.83x SDCC's):

| zxc | before | after |
|---|---:|---:|
| release: compiled C | 22,750 | 21,383 |
| release: runtime | 16,096 | 5,831 |
| release: C + runtime (the scoreboard's "code") | 38,846 | 27,214 |
| `-Os`: compiled C | 21,394 | 21,245 |
| `-Os`: runtime | 16,096 | 6,197 |
| `-Os`: C + runtime | 37,490 | 27,442 |
| start-up (`__zxc_start`, `__zxc_exit`; not counted) | 3,360 | 3,360 |
| SDCC (code with its library) | 21,672 | 21,672 |
| zxc release / SDCC | 1.79x | 1.26x |

`-Os` is now 228 B bigger than release in total: its helper calls bring
in runtime routines release does not use (DESIGN.md, M12b).

The corpus (76 programs, `.tap` bytes):

| profile | before | after | |
|---|---:|---:|---:|
| release | 55,241 | 42,651 | −22.8 % |
| `-Os` | 54,227 | 42,940 | −20.8 % |
| debug | 70,254 | 58,401 | −16.9 % |

The games (`.tap` bytes; `m9_dump_builds` before and after; unchanged:
demo, demo-c, vector, glimmerwood2, gauges, tricks, hwtest, showcase
(Glimmerwood: its release tapes compared byte for byte), rooms):

| game | before | after | | what went |
|---|---:|---:|---:|---|
| dodge | 3,146 | 2,498 | −648 | 36 routines: signed and 32-bit divides, most of BASIC's strings, ROM BEEP and PAUSE, RND, USR |
| skerry-bas | 17,383 | 17,130 | −253 | divides but `udiv16`, the string module but `memset` |
| tideway | 15,096 | 14,850 | −246 | `mul32`, `umul16x32`, 32-bit divides |
| loworbit | 18,460 | 18,239 | −221 | 32-bit divides, string module but `memcpy` |
| cogwhistle | 11,793 | 11,611 | −182 | 32-bit divides, the shifts but `ashr16`; `cw_init` (inlined into main) |
| skerry | 17,181 | 17,050 | −131 | 32-bit divides |
| saltglass | 17,667 | 17,544 | −123 | `mul32`, `umul16x32` (the study estimated −119) |
| swarm | 15,972 | 15,851 | −121 | 32-bit divides |
| demo-bas | 5,593 | 5,581 | −12 | `randomDir` (inlined) |
| all 18 games | 233,646 | 231,709 | −1,937 | |

The studio's templates (`.tap` bytes, 48K; compressed where the template
compresses; the others unchanged: the asm ones, empty-*, platformer-c,
shooter-c):

| template | before | after |
|---|---:|---:|
| basic (BASIC) | 2,641 | 1,981 |
| hud (BASIC) | 5,824 | 5,698 |
| hud (C) | 5,768 | 5,609 |
| platformer (BASIC) | 16,563 | 16,395 |
| shooter (BASIC) | 9,718 | 9,621 |

**Checks** (2026-12-08):

* The compiler crates (`zx-romfp`, `zxc-debug`, `zxc-ir`, `zxc-contract`,
  `zxc-rt` with `contracts_hold`, `zxc-z80`, `zxc-c`, `zxc-basic`, `zxc`
  with M11's outline tests, `zx-unit`) pass with `ZXC_NEXT=0` and `=1`;
  `zx-lang` and `ferrite-ai` pass (ferrite-ai's `assets` test failed once
  and passed on two reruns: graphics tools, not the compiler);
  `fuzz_10000` passes (10,000 seeds, 278 s).
* The bench (`crates/zxc/tests/bench.rs`) passes against its baseline;
  **not re-blessed**: `bas/line` is 67 B smaller (an unreferenced SUB),
  but three BASIC rows are a few T-states slower (bm8 +168 T of 76.7 M,
  floatloop +49, strings +42; garc, gcircle, gline, gplot are 24-388 T
  faster): the runtime's new layout moves their screen writes against
  the ULA's contention pattern (with `rt-strip` off they are back; the
  compiled code is the same). The C rows' differences from the baseline
  were there before M12a (both switches off gives them too).
* ferrite-games' suite passes except `hwtest::every_model` (the Pentagon
  golden), which fails the same with both switches off: hwtest's build
  is byte-identical before and after, and the emulator (`crates/zx`) was
  changing at the same time; its goldens were not touched. No game
  golden moved, so none was re-blessed.
* Timing only (`m12a_changes_timing_only`, M12a against both switches
  off): Saltglass (600 updates), Low Orbit 48K and 128K (1,500), Tideway
  128K (1,200), Cogwhistle (1,200), Skerry 128K and Skerry BASIC 128K
  (1,500), Swarm (1,500): the same state at every update, the same
  elapsed frames throughout; Dodge (300 passes of `waitFrame`) and the
  Kit's BASIC demo (300 of `moveBalls`): the same state at every pass.
* The studio's templates build and play (`templates::`).

**Left:** `__zxc_report` stays with the heap even without `checks` (it
is named in an `IF __ZXC_CHECKS` branch; evaluating the driver's
symbols would drop it, about 10 B); `-Os` should count the runtime
routines its helper calls bring in (M12b); unreferenced globals.

## Signed integer division by two (2026-12-09)

Release speed builds now halve signed 8- and 16-bit integers in registers when
the divisor is the constant 2. Negative dividends are incremented before the
arithmetic shift so odd inputs round toward zero. C and typed BASIC share the
Z80 instruction selector. Use `--fno-signed-half` to isolate this change.
`--debug`, `-Os` and `--no-next` retain the previous code for this operation.

These are complete 48K runs from `zxc run --release`. Sizes are the linked
binaries from `zxc --release --emit bin`, including any runtime helpers.

| Program | Before (T-states) | After (T-states) | Before (bytes) | After (bytes) |
|---|---:|---:|---:|---:|
| Signed steering, C | 1,149,871 | 268,291 | 248 | 133 |
| Signed steering, BASIC | 1,169,762 | 276,475 | 1,177 | 1,062 |
| Existing C Shell sort (`crates/zxc/bench/c/sort_u16.c`) | 2,095,279 | 2,088,935 | 567 | 450 |
| Existing BASIC unsigned sort (`crates/zxc/bench/bas/sort.bas`) | 3,489,326 | 3,489,326 | 1,539 | 1,539 |

To reproduce the steering loop, start signed 16-bit `pos` at −173 (read from a
volatile global in C) and signed `goal` at −801. For unsigned 16-bit `i` from
0 through 999, negate `goal` each time `(i & 7) == 0`, then add
`(goal - pos) / 2` to `pos`. In BASIC, use
`CAST(Integer, (goal - pos)) / CAST(Integer, 2)`. Accumulate the updated
positions in a zero-initialized unsigned 16-bit checksum. C returns 5437 and
BASIC prints 5437. Repeat with `--fno-signed-half` for the previous timings.

The Z80 regression in `crates/zxc-z80/tests/ops.rs` executes every signed byte
and word input, and checks that a live dividend survives the operation.
The frontend bench, M12b and both register-allocation suites passed with the
pass on and off. The two Glimmerwood tapes were byte-identical. Cogwhistle's
tape grew from 11,586 to 11,589 bytes. Games can still require the signed
divider for other divisors, so the size saving depends on the program.

## Register allocation, round 2 (2026-12-08, 21:05-23:45)

**Done (23:20).** All four switches are `--next` defaults (flipped at
22:31, once the Glimmerwood polish job's note no longer said IN
PROGRESS; gate run 3 on the final code passed at 23:17).
`ZXC_NEXT_EXTRA=no-ra2` gives round 1's code. Backups in scratch: the
bench baseline before the re-bless (`baseline.txt.orig`),
`PROGRESS.md.orig`, `DESIGN.md.orig`. Scratch (scripts, logs, asm):
/tmp/claude-0/s/644348934172/scratchpad/ra2/. Files changed:
crates/zxc-z80/src/{lib.rs (`Next::cold_calls`, `mem_ctr`, `chain_walk`,
`jump_thread`), isel.rs (`mem_step`, `walk_next`, the `walk` and `cold`
fields, `worth_saving` in cold blocks, the `cold_calls` and
`thread_jumps` calls), isel/ra.rs (`cold_calls`), peep.rs
(`thread_jumps`)}, crates/zxc/src/lib.rs (the `ra2` closure,
`Opt::names`), crates/zxc/tests/ra2.rs (new), crates/zxc/bench/baseline.txt
(re-blessed), crates/ferrite-games/tests/m9_sizes.rs (`ra2_c_sizes`,
`ra2_attract_picture`, both `#[ignore]`), this file, DESIGN.md
("Register allocation round 2 decisions").

The user's choice ("please do register allocation round 2"), 2 h 40 min.
Round 1's "next rounds" items 1 (loop counters in registers), 7 (Low
Orbit's +12 B) and 3 (jump threading); item 2 (hoisting) was not reached.

### Built (`--next` defaults; `ZXC_NEXT_EXTRA=no-ra2` or `no-NAME` takes them out)

* **`mem-ctr`** (item 1, the simplest case: an innermost counted loop
  without calls and without a free register; isel.rs `mem_step`): a DJNZ
  counter that the register search left in its home is decremented in
  place at its latch, `ld hl,home / dec (hl)` when HL holds nothing still
  needed, `dec (ix+d)` in an IX frame (9 T and 3 bytes less a trip; 19 T
  and 4 bytes in an IX frame), the latch testing the decrement's Z flag.
  (The HL it takes is noted as a clobber for the search's next attempt;
  in the Kit's demo-c that moves a counter from H to memory, +7 B: see
  "Gates" for why it stays.)
  This is the blit's case: its row loop has all six registers busy (HL
  the screen address, BC `hi` and `lo`, DE the sprite pointer), so the
  counter can have none without the asm's `push hl ... pop hl`.
* **`cold-calls`** (item 1, counters in loops that call on a rare path;
  isel/ra.rs `cold_calls`, isel.rs `worth_saving`): in a loop that walks a
  table through IY (`loop-iy`'s loops: game objects, where a call is an
  event), a block that calls a function and does not run on every trip
  (it does not dominate every latch) weighs an eighth of its loop's
  weight in the register search (penalties, benefits and the estimate),
  and there `call-save` pushes a value across each call of a run of calls
  (2 bytes a call) instead of storing it once and reloading it after the
  run (8 bytes or more for a byte). Static frames only (in an IX frame
  `call-save` does not push). Glimmerwood 2's `collide` counter goes to H
  (`dec h / jp nz`), `pip_lanterns`' `i` to L and its invariants `d`, `e`
  to C and B; the rare calls save them (moves to registers the callee
  keeps, or pushes).
* **`chain-walk`** (item 7; isel.rs `walk_next`): after a word store
  through `p` in HL, a following `p + c` (1 <= c <= 4, `p`'s last use) is
  `inc hl` from the walked HL, and `p` is not copied to another pair first.
* **`jump-thread`** (item 3; peep.rs `thread_jumps`): after branch
  relaxation, a jump to a label whose first instruction is an
  unconditional jump goes to that jump's target (chains of up to eight);
  a `jr` only where the new target is in reach, so the code never grows;
  relaxation runs again afterwards.

### Switches and defaults

`cold-calls`, `mem-ctr`, `chain-walk`, `jump-thread`: all four are
`--next` defaults (release builds; debug builds never), each an `Opt` name
(`--fno-NAME`); `ZXC_NEXT_EXTRA=no-NAME` takes one out, `no-ra2` all four
(round 1's code: the "before" of the timing gate); `NAME` or `ra2` puts
them in a release build without `--next`. Driver: crates/zxc/src/lib.rs
(the `ra2` closure); back end: `Next::cold_calls` (static frames, not
with `loop-freq`), `Next::mem_ctr` (needs `djnz`), `Next::chain_walk`,
`Next::jump_thread` (needs the peephole pass).

Why each is a default: Glimmerwood 2 is smaller (−37 B of compiled C)
and faster (`step` −3.2 %, `enemies_update` −2.2 %, the whole update
−1.5 % in bank 1; −3.6, −2.3, −0.9 % in bank 4; attract work median
−2.2 %), Saltglass is 3 B smaller and its work median, 90 % and most are
not slower, and no benchmark row is slower or bigger (14 faster, 4 of
them smaller too). `cold-calls` was opt-in in its first version (every
loop: Glimmerwood 2 +49 B); restricted as described above it passes
alone and with the others.

### Measured (before: round 1's tree, its defaults; scripts m.sh, bench.sh)

Each alone, then the three that passed together first (`mem-ctr,
chain-walk,jump-thread`, "the three"); the `cold-calls` column is its
first version (every loop, stores in the rare blocks); the final
defaults, all four with `cold-calls` restricted, follow the table:

| | before | `mem-ctr` | `chain-walk` | `jump-thread` | `cold-calls` | the three |
|---|---:|---:|---:|---:|---:|---:|
| c/blit_step T / bytes | 474,176 / 223 | 453,280 / 220 | = | = | = | 453,280 / 220 |
| twin split: the compiler's share | 1.06x | 1.01x | = | = | = | **1.01x** |
| benchmark geometric mean | 2.433x | 2.433x | 2.433x | 2.459x | 2.433x | **2.460x** |
| benchmark rows changed (none slower or bigger) | | blit_step −4.4 %, structs −1.1 %, entities −0.4 % T; blit_step, entities, mandel −3 B, structs −6 B | none | c/state −6.1 %, bas/bm3-bm7 −0.9 to −10.3 %, cmp8 −1.4 %, c/line −0.5 %, bas/line −0.4 %, bas/state −0.6 % (bytes equal) | none | all of these |
| GW2 C bytes: bank 1 + main | 6,632 + 1,827 = 8,459 | 6,631 + 1,811 | = | 6,632 + 1,827 | 6,668 + 1,840 (+49) | 6,631 + 1,811 = **8,442 (−17)** |
| GW2 replay bank 1: `step` T | 48,625,631 | −0.19 % | = | −0.60 % | **−2.38 %** | 48,171,541 (**−0.94 %**) |
| GW2 replay bank 1: `enemies_update` T | 11,841,692 | −0.07 % | = | −1.76 % | +0.01 % | 11,588,552 (**−2.14 %**) |
| GW2 replay bank 1: updates T | 191,827,931 | +0.03 % | = | +0.18 % | −1.45 % | 190,508,941 (−0.69 %) |
| GW2 replay bank 4: `step` / `enemies_update` / updates | 41,380,790 / 10,073,701 / 193,213,672 | −0.27 / −0.00 / −0.19 % | = | −0.83 / −1.84 / −0.18 % | −2.65 / +0.08 / −0.57 % | 40,924,081 / 9,888,473 / 192,458,919 (−1.10 / −1.84 / −0.39 %) |
| GW2 attract (`m9r2_update_costs`): work / step median | 82,955 / 24,536 (round 1) | | | | | 82,177 / 24,220 (−0.94 / −1.29 %) |
| Saltglass C bytes | 8,345 | 8,342 | = | 8,345 | 8,300 | 8,342 |
| Saltglass work median / 90 % / most | 270,849 / 334,894 / 683,599 | 270,827 / 334,894 / 683,687 | = | 270,821 / 334,877 / 683,325 | 270,941 / 335,013 / 683,505 | 270,817 / 334,877 / 683,317 |
| Low Orbit `on_actor` | round 1 +12 B | | −12 B | | | −12 B |

("=": the same as before. Bank 1's whole-update figure moves with where
the beam is, as the play logic runs in contended memory: `jump-thread`
alone makes `step` and `enemies_update` faster in every garden and still
shows +0.18 % there, from one garden's render; bank 4 takes that out.)

**The final defaults** (all four; `ZXC_NEXT_EXTRA=no-ra2` is round 1's
code; m.sh `final`, bench re-blessed with them):

| | before (round 1) | after (round 2 defaults) | change |
|---|---:|---:|---:|
| c/blit_step T / bytes | 474,176 / 223 | 453,280 / 220 | −4.4 % / −3 B |
| twin split (`c/blit` 1.26x `asm/blit`): the compiler's share | 1.06x | **1.01x** | |
| benchmark geometric mean over M1 | 2.433x | **2.460x** | +1.1 % |
| SDCC scoreboard: T (70 programs) | 12,632,036 (0.820x SDCC) | 12,630,172 (0.820x) | −0.01 % |
| SDCC scoreboard: code (C + runtime) | 26,645 B (1.229x SDCC) | 26,645 B (1.229x) | = |
| GW2 C bytes (m9 sizes: bank 1 + main) | 6,632 + 1,827 = 8,459 | 6,611 + 1,811 = **8,422** | −37 B |
| GW2 replay bank 1: `step` / `enemies_update` / updates T | 48,625,631 / 11,841,692 / 191,827,931 | 47,047,829 / 11,579,198 / 188,965,455 | **−3.24 / −2.22 / −1.49 %** |
| GW2 replay bank 4: `step` / `enemies_update` / updates T | 41,380,790 / 10,073,701 / 193,213,672 | 39,882,742 / 9,841,721 / 191,426,381 | −3.62 / −2.30 / −0.93 % |
| GW2 attract (bank 1, `m9r2_update_costs`): work / step median | 82,955 / 24,536 | 81,109 / 23,764 | −2.23 / −3.15 % |
| Saltglass C bytes | 8,345 | 8,342 | −3 B |
| Saltglass work median / 90 % / most (48K, 6,000 frames) | 270,849 / 334,894 / 683,599 | 270,817 / 334,877 / 683,317 | −0.01 / −0.01 / −0.04 % |
| debug quality (release): statements with a breakpoint / locations known | 91.1 % of 762 / 80.0 % of 6,687 | 91.1 % / 80.0 % | = |

Benchmark rows changed (re-blessed; none slower or bigger): bas/bm3
1,332,902 to 1,320,914 T, bm4 116,013 to 104,027 (−10.3 %), bm5 and bm6
208,017 to 196,029, bm7 310,019 to 300,029, bas/line 5,213,686 to
5,194,254, bas/state 1,745,952 to 1,735,872, c/blit_step 474,176 / 223 B
to 453,280 / 220 B, c/cmp8 444,187 to 437,830, c/entities 1,965,955 /
774 B to 1,958,755 / 771 B, c/line 4,469,208 to 4,447,858, c/mandel 713
to 710 B, c/state 937,668 to 880,308 (−6.1 %), c/structs 1,108,912 / 803 B
to 1,096,312 / 797 B. Every C game's compiled C (m9_sizes.rs
`ra2_c_sizes`, no-ra2 against the defaults; it counts a few more
functions than the m9 table): Glimmerwood 2 8,634 to 8,597 (−37), Low
Orbit 4,352 to 4,330 (−22), Saltglass 8,345 to 8,342 (−3), the Kit's
demo-c 584 to 591 (+7: `mem-ctr`, its screen fill's column counter goes
from H to memory, run once at start-up); demo-bas, Dodge, Cogwhistle,
Tideway, Swarm, Skerry (C and BASIC), Rooms the same size (some tapes
differ by a few bytes: retargeted jumps compress differently). In
Glimmerwood 2 `sync_sprites` is 13 B and `light_update` 2 B bigger
(pushes in rare blocks), `step` 19 B and `enemies_update` 16 B smaller.

**The diagnosed loops now** (round 1's categories, T a trip):

* the blit row (`c/blit_step`): the counter `ld hl,__f_blit+4 / dec (hl)
  / jr nz` (33 T) against the asm's `djnz` (13): 20 T a row left of 29;
  about 220 T a row now (228.7 before) against the asm's 222.8, whose
  row also pays `push hl / pop hl`: the compiler's share is 1.01x.
* GW2 `collide`: the jump to a jump is gone (33 T a step); with the
  defaults the counter is in H, `dec h / jp nz` (`cold-calls`): the
  counter's part of the 118 T a step is gone; with `cold-calls` out it is
  `dec (hl)` (−9 T a trip: 17 T left of 26).
* GW2 `pip_lanterns`: unchanged by the three (its counter counts up to a
  bound in memory, `g_nlant`, so it is no DJNZ counter); with
  `cold-calls` (a default) `i` is in L and `d`, `e` in C and B (the
  diagnosis's 81 + 24 T a step for the counter and the invariant; not
  measured per loop).
* What is left, from the diagnosis's table: invariant and stride
  constants (item 2: `ld de,16` in `collide`, `ld de,8` in
  `pip_lanterns`), compare idioms (item 4), the counters of loops that
  call on every trip or that walk no table through IY, the blit's
  counter (20 T a row: it needs `push hl / pop hl` around the row, a
  register freed for the loop).

### Gates

* tests/ra2.rs (new, 6 tests): the blit's row counter decremented in
  place, a counter in an IX frame decremented there, a chained word
  store walking HL, no jump to a jump, a counter with rare calls keeping
  its register, and generated programs against the IR interpreter: 300
  in the suite, 3,000 once on the final code (counters in B in 3,000,
  `dec (hl)` in 543, `dec (ix+d)` in 1,488, the IY table walk with rare
  calls in 2,968). The tests set the `--next` switches round 2 builds on
  (`djnz`, `call-save`, round 1), so they pass with `ZXC_NEXT=0` too
  (gate run 2 found them failing there, and `cargo test` then stopped
  before the later test binaries).
* Gate run 1 (the three through `ZXC_NEXT_EXTRA`, 21:50-22:04) and 1b
  (all four, `ZXC_NEXT_EXTRA=ra2`, 22:18-22:30), both without the
  showcase tests while the Glimmerwood polish job ran: compiler crates
  with `ZXC_NEXT=1` 504 passed, 0 failed, 12 ignored; `fuzz_10000`
  passed; ferrite-games 270 passed, 0 failed, 39 ignored; timing only
  passed; studio 451 passed, 0 failed, 7 ignored.
* Gate run 2 (the defaults, 22:41-22:56) found two things: the tests/ra2.rs
  `ZXC_NEXT=0` failures above, and Glimmerwood 2's `attract-128k.png`
  golden different, from a tweak made after gate run 1b (not noting
  `mem-ctr`'s HL as a clobber). m9_sizes.rs `ra2_attract_picture`
  showed the change was timing only: the screen memory at tick 400 is the
  same in both builds, and the frame buffers differ in one band of 11
  cells (x 136-223, y 184-191, 704 pixels) written while the beam passed.
  A re-bless would not have been enough: tests/glimmerwood2.rs
  `ulaplus_build` requires the ULAplus build's plain picture to equal the
  same golden, and that build's timing had not moved. The tweak was taken
  out; with it out the pictures are identical (0 pixels differ).
* Gate run 3 (the final code, 23:02-23:17): compiler crates with
  `ZXC_NEXT=1` 504 passed, 0 failed, 12 ignored; with `ZXC_NEXT=0`
  (`--no-fail-fast`) 503 passed, 1 failed, 12 ignored: tests/ra2.rs's
  `a_counter_with_rare_calls_keeps_its_register` checked the loop's shape,
  which also needs `--next`'s `range8` and `phi8` (no extra switch turns
  them on); with `ZXC_NEXT=0` it now checks the result only, and
  tests/ra2.rs passes both ways (6 and 6). `fuzz_10000` passed;
  ferrite-games (all of it, showcase and gw_polish included, kit1_identity
  among them, `--no-fail-fast`) 287 passed, 0 failed, 47 ignored; timing
  only passed; studio (`crates/ferrite`, `cargo test --bins`) 451 passed,
  0 failed, 7 ignored.
* Goldens: none re-blessed; the 39 PNGs under games/*/tests and the 42
  files under crates/ferrite/goldens compared by checksum before and
  after gate runs 2 and 3: unchanged (the games' tests compare their
  pictures themselves; only gate run 2's attract picture failed).
* `m12b_changes_timing_only` with before = `no-ra2`, after = the
  defaults: the same state at every update in all nine runs; elapsed
  frames differ in Glimmerwood 2 128K (from update 146: 2 frames before,
  1 after) and Skerry 128K (from update 392: 5 against 4; the state is
  compared up to there, as in M12b).
* The debugger: debug builds are unchanged (no switch of this round is on
  there); the release-build debug quality figure is the same (91.1 % of
  762 statements, 80.0 % of 6,687 locations known); studio's debugger
  tests and zxc-debug's pass.
* Superoptimiser: no new straight-line peephole forms, nothing to prove
  (DESIGN.md).
* Bench baseline re-blessed (crates/zxc/bench/baseline.txt, the old one
  in scratch `baseline.txt.orig`): the 14 rows above, none slower or
  bigger.

### Recommended next rounds

1. **The blit's counter in B** (20 T a row left, 4 % of `c/blit_step`):
   the asm frees B by `push hl ... pop hl` around the row's last use of
   the screen address; the register cache has no loop-level spill (a pair
   pushed at a loop's head and popped where it is next needed). Build it
   for counted loops with no free register, then DJNZ follows. 2-3 h.
2. **`cold-calls` beyond table loops** (round 2 item 1's remainder): loops
   that walk pointers in pairs, and IX frames (`call-save` there stores:
   let it push in cold blocks as in static frames). Weigh with the PGO
   profile's block counts where one exists rather than the dominance
   guess. Watch `hud_digits`-like loops (calls as work). 2-3 h.
3. **Hoisting** (round 1 item 2, not reached): `ld de,16` in `collide`,
   `ld de,8` in `pip_lanterns`; with `cold-calls` a pair is now free
   across the hot path of those loops, so the stride can be hoisted and
   pushed across the rare calls. 2-3 h.
4. **`pip_lanterns`' counter** counts up to a bound in memory (`g_nlant`)
   and is used as an index, so it is no DJNZ counter: a second, reversed
   counter in B loaded from the bound (`ld a,(g_nlant) / ld b,a ...
   djnz`) when B is free. 1-2 h.
5. **Compare idioms with memory operands** (round 1 item 4, GW2 `absdiff`
   76 T a step), then **byte-pair homes in word order** (item 5). 2-3 h
   and 1-2 h.
6. **The published methods** (round 1 item 6, M12 item 8 proper): a
   bounded optimal search over small hot functions and PBQP for the
   cross-block choice, replacing the greedy `choose`. The search noise
   seen this round (`flare_ring` +8 B when an unrelated clobber note
   moved) is what it would remove. 10-20 h.

## Register allocation, round 1 (2026-12-08, 16:36-19:05)

**Done (18:05; not committed).** `ptr-chain`, `fold-load` and `lazy-phi`
are **`--next` defaults** since 17:30: every gate held (below). Files
changed: crates/zxc-ir/src/passes/{chain.rs (new), mod.rs, sink.rs
(`live_out` crate-visible)}, crates/zxc-z80/src/{lib.rs (`Next::fold_load`,
`Next::lazy_phi`), isel.rs (`plan_folds`, `materialise`, `fold_alu`, the
`fold`/`fold_pending` fields, `bin8`, `block`, `inst`, `lazy_bytes`)},
crates/zxc/src/lib.rs (the switches, `Opt::names`), crates/zxc/tests/ra1.rs
(new), crates/zxc/bench/baseline.txt (re-blessed; the old one in
tmp/ra1/baseline.txt.before-ra1), this file and DESIGN.md ("Register
allocation round 1 decisions").

Item 8 of the M12 table, the first 2.5 hours (the user chose it after
M12b step 1's blit twin showed the compiler causing 87 % of C's gap to
the hand-written blit). Measured with the benchmark's profile tool
(`ZXC_PROF=c/blit_step,asm/blit ... --ignored profile`) and, for
Glimmerwood 2, `m9r2_where` (300 attract frames, 240 steps, T-states and
executions per address of bank 1) disassembled against the listing.

### Diagnosis: where the T-states go

**c/blit_step's row loop against asm/blit's** (1,920 rows: 120 calls of
16 rows; T a row, nominal; the measured totals include contention on the
screen bytes): zxc 519.6 T a row, the asm 222.8, **296.8 T extra**.

| category | zxc (before) | asm/blit | T a row extra | share |
|---|---|---:|---:|---:|
| A1. sprite pointer `s` in its static home across the loop | `ld de,(__f_blit+6)` ... `ld (__f_blit+6),de` (40) | in DE throughout (0) | 40 | 13 % |
| A2. screen address rebuilt from the homes of `hi` and `lo` (the homes in the wrong order for `ld hl,(nn)`) | `ld hl,(f+5) / ld e,l / ld hl,(f+4) / ld h,l / ld l,e` (44) | `push hl` ... `pop hl` (21) | 23 | 8 % |
| A3. `hi` in its home | `ld a,(f+4) / inc a / ld b,a / and 7 / ld a,b / ld (f+4),a` (45) | `inc h / ld a,h / and 7` (15) | 30 (26 home, 4 moves) | 10 % |
| A4. row counter in its home, no DJNZ | `ld a,(f+8) / dec a / ld (f+8),a / jr nz` (42) | `djnz` (13) | 29 | 10 % |
| A5. the character-row step (1 row in 8): `lo`, `hi` in homes, `cp 32` after the `add` | | | 5 | 2 % |
| **A. loop-carried values in static homes** | | | **127** | **43 %** |
| B. the temporary `*p & s[0]` written to a static home and read back across the load of `s[1]` (all seven registers taken: BC held `s + 1`) | `ld (f+9),a ... ld a,(f+9)`, three times (78) | none | 78 | 26 % |
| C. no ALU memory operands: both bytes loaded through A and moved | `ld a,(hl) / ld b,a / ld a,(de) / ld c,a / ld a,b / and c`, three times (90) | `ld a,(de) / and (hl)` (42) | 48 | 16 % |
| D. `s + 1` copied into a second pair instead of stepping `s` | `ld b,d / ld c,e / inc bc` + `inc de / inc de`, three times (78) | `inc de / inc de` (36) | 42 | 14 % |
| E. 16-bit `inc hl` where the asm knows no carry (`inc l`) | | | 4 | 1 % |
| total | | | 299 nominal (296.8 measured) | |

So half the gap (B + C + D, 168 T a row) was inside the row, in
instruction selection and the register cache: one pair wasted on `s + 1`
forced the spill, and the loads went through A. The other half (A) is
the loop-carried values in homes. The register search had tried the
boundary registers (s in DE, hi in B, lo in C: `ZXC_RA_TRACE`) and
rejected them: with the body's pressure the estimate was 5,760 against
5,100 in memory.

**Glimmerwood 2's `step`, its two hottest loops** (attract mode, 240
steps; `step`'s own code is 3,718 T a step, its callees not counted):

* **collide's slot loop** (inlined in `step`, 1,085 trips, 969 T a step,
  26 % of `step`'s own time; IY walks the slots, px and py in D and E):

  | category | zxc | hand-written | T a trip | T a step |
  |---|---|---|---:|---:|
  | counter `n` in its home (B and C are the body's scratch, H and L clobbered on the rare calls, which weigh like the hot path) | `ld a,(f+5) / dec a / ld (f+5),a / jp nz` | `dec l / jp nz` | 26 | 118 |
  | `absdiff`: the field loaded, moved, compared (no `sub (iy+d)`, no `neg`) | `ld a,(iy+1) / ld b,a / ld a,d / cp b / ld c,b / jr nc / ld a,d / sub c / ld b,a / ld a,b / cp 11` | `ld a,d / sub (iy+1) / jr nc,$+4 / neg / cp 11` | about 28 (651 trips) | 76 |
  | a jump to a jump: `jp nc,.b127` where `.b127: jr .b122` | | `jp nc,.b122` | 12 (651 trips) | 33 |
  | the slot stride rebuilt each trip: `ld bc,16 / add iy,bc` (no pair free across the loop) | | stride kept in a pair | 10 | 45 |
  | total | | | | about 270 (28 % of the loop) |

* **pip_lanterns' lantern loop** (651 trips, 635 T a step, 17 %; IY
  walks the lanterns; every trip leaves at the first test):

  | category | zxc | hand-written | T a trip | T a step |
  |---|---|---|---:|---:|
  | counter `i` in its home, `g_nlant` moved through C | `ld a,(f+4) / inc a / ld b,a / ld a,(g) / ld c,a / ld a,b / cp c / ld (f+4),a / jr c` (71) | `inc l / ld a,(g) / ld b,a / ld a,l / cp b / jr c` (41) | 30 | 81 |
  | the loop-invariant `d` in its home | `ld a,(f+3)` (13) | `ld a,h` (4) | 9 | 24 |
  | the stride rebuilt: `ld de,8` each trip | | kept in a pair | 10 | 27 |
  | total | | | 49 | 133 (21 % of the loop) |

So on game code the loss is the cross-iteration allocation: loop
counters and invariant bytes in homes (225 T a step in these two loops),
constants rebuilt in loops (72), then compare idioms (76) and one jump
chain (33). The in-row selection problems of the blit (B, C, D) are rare
there: `step`'s fields come through IY already (M9 round 2).

**Where to aim the project, T-states per category** (blit: a row of 520;
GW2: `step`'s two hot loops, of 1,604 T a step):

| category | blit row | GW2 step loops |
|---|---:|---:|
| loop counters in homes (no register, no DJNZ) | 29 | 199 |
| other loop-carried or invariant values in homes | 98 | 24 |
| temporaries spilled for want of a register | 78 | 0 |
| ALU operands not read from memory, moves through A | 48 | 76 |
| a second pair for a nearby pointer offset | 42 | 0 |
| constants rebuilt inside loops | 0 | 72 |
| branch to a branch | 0 | 33 |
| 16-bit steps where 8 bits do (the asm's knowledge) | 4 | 0 |

### Built (`--next` defaults; `ZXC_NEXT_EXTRA=no-ra1` takes all three out)

* **`ptr-chain`** (zxc-ir `passes/chain.rs`, after `sink`): in a block,
  `q = p + K2` after `a = p + K1` becomes `q = a + (K2 - K1)` when `p`
  has no later use and is not live out (|K2 - K1| <= 4). `p` dies at `a`,
  which the back end computes in place (`inc de`), and the pair that held
  `s + 1` is free: that removes D and, with it, the spill B. A loop's
  walking pointer (a block parameter passed back as `p + K`: `loop-iy`'s
  candidate) is not chained, so IY keeps every field at `(iy+d)`.
* **`fold-load`** (isel.rs `plan_folds`, `fold_alu`, `materialise`): a
  byte loaded once, used once by an 8-bit `add`/`sub`/`and`/`or`/`xor`
  later in the block, with only loads and code-free instructions in
  between and no variable bound to it, is not loaded: the ALU instruction
  reads it as `(hl)`, `(ix+d)` or `(iy+d)` (C). Through HL only when the
  pointer is in HL, in DE (`ex de,hl`) or HL holds nothing needed; never
  across the definition of a value that shares a coalescing class's home
  with the pointer (a block parameter read later than the IR says must
  not outlive `p + 2` passed back as the next `p`: the generated test
  found that one); the uses of the pointer count at the ALU instruction.
  A commutative operand already in A that dies there stays in A (no `ld
  c,a / ld a,b`). Tried first with any pure instruction between the load
  and its use: Saltglass's update median rose 0.2 % (the pointer held in
  HL across address arithmetic was spilled), so only loads may come
  between.
* **`lazy-phi`** (isel.rs `lazy_bytes`): `zext t` and `zext t << 8` of a
  block parameter or branch argument read `t` where they are put
  together, as for other bytes, when no value of a coalescing class is
  defined in between: `(hi << 8) | lo` is `ld h,b / ld l,c`, not `zext lo`
  built in HL, written to its home when `hi` needs H, and its low byte
  read back (the register cache's write-back-then-reload, 40 T a row).

With all three the register search now takes the boundary registers in
blit_step (s in DE, hi in B, lo in C: estimate 2,336 against 3,332 in
memory), which removes most of A. The row loop is now:

```
.b1:    ld h,b / ld l,c
        ld a,(de) / and (hl) / inc de / ex de,hl / or (hl) / ld (de),a / inc de / inc hl
        ld a,(de) / and (hl) / inc hl / or (hl) / ld (de),a / inc de / inc hl
        ld a,(de) / and (hl) / inc hl / or (hl) / ld (de),a / inc hl
        inc b / ld a,b / and 7 / ex de,hl / jr nz,.b4
        ... ld a,(__f_blit+4) / dec a / ld (__f_blit+4),a / jr nz,.b1
```

228.7 T a row against the asm's 222.8 (519.6 before): only the row
counter is left in its home (no register is free: H and L hold the screen
address, B and C hi and lo, D and E the sprite pointer).

### Switches

* `ptr-chain`, `fold-load`, `lazy-phi`: `Opt` names (`--fno-ptr-chain`,
  ...), `ZXC_NEXT_EXTRA=no-ptr-chain` (or `no-fold-load`, `no-lazy-phi`,
  `no-ra1` for all three) takes one out of every build for measurements,
  `ZXC_NEXT_EXTRA=ra1` (or a single name) puts them in any release build,
  `ZXC_NEXT=0` turns them off with the rest of `--next`. Driver:
  crates/zxc/src/lib.rs (`ra1` closure); IR: `passes::Options::chain`;
  back end: `Next::fold_load`, `Next::lazy_phi`.
* Default: all three on with `--next` (the release default), since the
  gates below held.

### Measured (before: the tree at 16:36, M12b step 1's defaults; after: all three)

| | before | after | change |
|---|---:|---:|---:|
| c/blit T / bytes | 1,175,498 / 273 | 568,241 / 197 | −51.7 % / −76 B |
| c/blit_step T / bytes | 1,034,208 / 298 | 474,176 / 223 | −54.2 % / −75 B |
| the twin split: c/blit over asm/blit | 2.62x = algorithm 1.14x × compiler 2.30x | 1.26x = algorithm 1.20x × compiler **1.06x** | |
| benchmark geometric mean over M1 (32 programs) | 2.374x | 2.433x | +2.5 % |
| benchmark T sum / code bytes (C and BASIC rows) | 174,129,918 / 13,286 | 172,699,127 / 13,122 | −0.8 % / −1.2 % |
| benchmark rows changed | | c/blit, c/blit_step, c/line −3.4 %, bas/line −1.9 %, c/entities, bas/garc: all faster, none bigger | |
| scoreboard: T of `main` against SDCC's 15,405,862 | 12,632,648, 0.820x | 12,632,036, 0.820x | −612 T |
| scoreboard: compiled C release / `-Os` | 20,821 / 20,644 | 20,814 / 20,633 | −7 / −11 B |
| scoreboard: C + runtime against SDCC's 21,672 | 26,652, 1.230x | 26,645, 1.229x | −7 B |
| GW2 C bytes (bank 1 + main) | 6,658 + 1,846 = 8,504 | 6,632 + 1,827 = 8,459 | −45 B (−0.5 %) |
| GW2 replay, bank 4: `step` T (2,997 calls) | 41,575,359 (13,872 a call) | 41,380,790 (13,807 a call) | −0.47 % |
| GW2 replay, bank 4: `enemies_update` T | 10,128,800 | 10,073,701 | −0.54 % |
| GW2 replay, bank 4: updates T | 193,817,922 | 193,213,672 | −0.31 % |
| GW2 replay, bank 1 (as shipped): `step` / `enemies_update` / updates T | 48,830,441 / 11,882,375 / 192,100,363 | 48,625,631 / 11,841,692 / 191,827,931 | −0.42 / −0.34 / −0.14 % |
| GW2 attract (`m9r2_update_costs`): work / step median T | 83,349 / 24,675 | 82,955 / 24,536 | −0.47 / −0.56 % |
| Saltglass C bytes | 8,371 | 8,345 | −26 B |
| Saltglass update work median / 90 % / most T | 270,916 / 335,049 / 688,251 | 270,849 / 334,894 / 683,599 | −67 / −155 / −4,652 T |
| debug quality (bench `debug_quality`): statements with a breakpoint / (variable, statement) locations known | 91.1 % / 80.1 % | 91.1 % / 80.0 % | −0.1 point |

By switch (benchmark; each alone, then together):

| | c/blit T | c/blit_step T | compiler share | geometric mean |
|---|---:|---:|---:|---:|
| none | 1,175,498 | 1,034,208 | 2.30x | 2.374x |
| `ptr-chain` | 1,002,314 | 854,897 | 1.90x | 2.386x |
| `fold-load` | 821,339 | 765,182 | 1.70x | 2.405x |
| `lazy-phi` | 1,175,498 | 1,014,436 | 2.26x | 2.374x |
| `ptr-chain` + `fold-load` | 568,241 | 550,588 | 1.23x | 2.433x |
| all three | 568,241 | 474,176 | **1.06x** | 2.433x |

The two in-row fixes are worth more together than apart: with both, the
body needs four registers fewer, and the search keeps `s`, `hi` and `lo`
in registers across the loop (category A); `lazy-phi` then removes the
write-back-then-reload of the address. Glimmerwood 2's gain is small
(0.3-0.5 %), as the diagnosis said: its loss is the counters and
invariants in homes, which this round does not touch. Its `step` code is
the same size; the T-states come from its callees (`pip_blocked` −9 B,
`move_ent` −5 B, `light_update` −4 B) and `enemies_update` (−15 B).
The debugger: a folded byte never has a variable bound to it (planned
so); `ptr-chain` ends a pointer variable's register location where the
pointer is stepped in place, up to its next binding (usually the
statement's end), which is the −0.1 point above.

### Gates (with the three as defaults)

Logs in the agent's scratch, not kept. All with `-j 8`, `--test-threads 8`,
`nice -n 10`, `CARGO_TARGET_DIR=target/agent-m8`:

* compiler crates (the `tools/verify-all.sh` list) with `ZXC_NEXT=1`:
  498 passed, 0 failed, 12 ignored; with `ZXC_NEXT=0`: 498 passed, 0
  failed, 12 ignored. Of them the debugger's: zxc tests/debug.rs 9,
  zxc-c tests/debug.rs 2, zxc-debug 7, zxbc_dbg 1, stepping 1,
  basic_debug 5, all passed.
* tests/ra1.rs (new): 4 passed, with 300 generated programs and again
  with `ZXC_RA1_SEEDS=3000` (each program checked on the machine against
  the IR interpreter; ALU memory operands in at least half of them, IY in
  at least half).
* `fuzz_10000`: passed (208 s).
* `cargo test --release -p ferrite-games --no-fail-fast`: 287 passed, 0
  failed, 39 ignored (goldens and kit1_identity included); the 39 golden
  pictures byte-identical (checksums before and after): **nothing
  re-blessed**.
* `m12b_changes_timing_only` with `M12B_BEFORE=no-ra1 M12B_AFTER=`
  (`--test-threads 1`): passed; game state equal for every update of
  every game whose elapsed frames stay the same; Skerry 128k gets an
  update a frame earlier at update 8 (true-time physics), as in M12b.
* `cmp` of games/showcase/glimmerwood.tap and .tzx against the rebuilt
  games/showcase/build/: identical.
* `cd crates/ferrite && cargo test --bins`: 451 passed, 0 failed, 7
  ignored.
* the benchmark against its baseline: passed; baseline re-blessed (six
  rows changed, all faster and none bigger).
* superoptimiser proofs: none needed (no new peephole forms; all three
  are IR and selection changes).
* switches off (`ZXC_NEXT_EXTRA=no-ra1`): Glimmerwood 2's build.asm
  byte-identical to the 16:42 build, and the benchmark equal to the old
  baseline row for row.

Every game's tape, switches off and on (`m9_dump_builds`; tape blocks,
so compressed blocks count compressed): Swarm −51 B, Glimmerwood 2 −32,
Cogwhistle −29, kit demo C −22, Skerry −17, Tideway −17, Saltglass −9,
Rooms −8, kit demo BASIC −2, Skerry BASIC −1, six unchanged, **Loworbit
+12** (main block +11: `on_actor`'s two word stores to `p + 18` and
`p + 20`; chained, `p + 20 = (p + 18) + 2` keeps `p + 18` in BC across
the store that walks HL, `ld b,h / ld c,l ... inc bc / inc bc / ld h,b /
ld l,c`, where the unchained back end stepped HL on with one `inc hl`).
Total −176 B. Two narrower rules were tried and dropped: not chaining
the address of a 16-bit load or store (Loworbit +4, total −151, Swarm
loses 30 B) and of a 16-bit store only (total −153). The fix belongs in
the back end (next rounds, item 7).

### Recommended next rounds (estimates from the diagnosis)

1. **Loop counters in registers** (GW2 `step` loops about 200 T a step,
   1.4 % of `step`; blit 29 T a row, 6 %): plan registers per loop, not
   per block boundary. The counter's penalty comes from blocks on rare
   paths (calls) weighing like the hot path (`ra::choose`'s `pen`); a
   bounded search over the loop's live-across values (the counter, the
   invariants, the stride) with the rare blocks' clobbers paid as a save
   around the call (push/pop, `call-save`'s machinery) instead of as a
   home. When no register is left (the blit), keep the counter in B for
   DJNZ and push/pop the pair the asm saves (`push hl ... pop hl`, 21 T
   against 42 + 13). 4-6 h.
2. **Loop-invariant bytes and stride constants in free registers** (GW2
   about 100 T a step): hoist `ld bc,16` / `ld de,8` out of IY loops when
   a pair is free across the body, and give invariants such as `d` a
   register (same search as 1). 2-3 h.
3. **Jump threading** (GW2 33 T a step, a few bytes): `jp cc,L1` where
   `L1: jr L2` becomes `jp cc,L2` (peep.rs, after relaxation). 1 h.
4. **Compare idioms with memory operands** (GW2 `absdiff` 76 T a step):
   `ld a,d / sub (iy+d) / jr nc / neg` for a byte read twice in a diamond;
   `cp (hl)`/`cp (iy+d)` for compares (`fold-load` covers ALU results
   only). 2-3 h.
5. **Homes of byte pairs in word order** (any loop that rebuilds a pointer
   from two byte homes: `ld hl,(lo)` 16 T against 44): coalesce `hi`/`lo`
   homes when `(hi << 8) | lo` is built from both. 1-2 h.
6. **Then the published methods** (M12 item 8 proper): a bounded optimal
   search over the register assignment of small hot functions (after
   Krause's method for SDCC: tree decompositions of the control flow,
   cost per assignment) and PBQP for the cross-block choice in `ra.rs`,
   replacing the greedy `choose`. 10-20 h; the categories above are its
   targets, so 1-5 measure how much it can still win.
7. **The address walk after a chained offset** (Loworbit +11 B): when
   `q = a + d` follows a 16-bit access through `a` in HL, reach `q` from
   the walked HL (`inc hl`) instead of keeping `a` in a second pair. A
   few bytes in one game; 30 min.

## M12b step 1: cheaper function calls (done, 2026-12-08)

Items 3 and half of 5 of the M12 table, and the benchmark's blit twin.
Time box 14:34-17:05. Decisions in DESIGN.md "M12b step 1 decisions".

**Status (16:27): done and gated.** `call-save` and `stack-args` are
`--next` defaults (on in release builds); every check below passes on
the final code. How it went:

* First full run (15:15, `ZXC_NEXT_EXTRA=call-save,stack-args`): one
  failure, `debug.rs` `unwinding_and_parameters` (Release: `n`
  "unknown" in a recursive `fact` caller's frame: pushed across the
  call). Fixed by leaving `call-save` out of IX frames; everything else
  passed, and the switches became defaults (15:42).
* Tried and dropped (15:55-16:14): `call-save` in IX frames for values
  no variable shows (Saltglass 8,289 B against 8,371). It passed the
  debugger's tests, but in the second full run
  `skerry_attract_flies_at_its_rate` failed (one soak update 899 T over
  its 283,632 T budget). isel.rs went back to the gated version.
* The same run showed `pcopy.rs` `saltglass_with_direct_calls_builds`
  failing with `ZXC_NEXT=1` (with `call-save` in IX frames, Saltglass's
  `frame` shrank to 124 bytes, under the 128 the test is about). It now
  builds that copy with `call-save` off (`zxc::project::
  build_project_adjusted`, made public), so it covers the big frame
  whatever the default.
* Files changed: crates/zxc-z80/src/isel.rs (`saves_begin`,
  `keep_in_preserved`, `keep_byte`, `plan_call_saves`, `worth_saving`,
  `call_save`, `saves_end`, `kept_outside`, `Saved`, the
  `saved`/`saved_free` fields, `call()`, `helper16`, `spill_regs`,
  `drop_reg`, `prologue`); crates/zxc-z80/src/lib.rs
  (`Next::call_save`, `Next::stack_args`); crates/zxc/src/lib.rs (the
  switches, `Opt::names`); crates/zxc/src/project.rs
  (`build_project_adjusted` public); crates/zxc/tests/pcopy.rs;
  crates/zxc/tests/m12b.rs (new); crates/zxc/tests/bench.rs (`twin:`);
  crates/zxc/bench/c/blit_step.c (new); crates/zxc/bench/baseline.txt
  (re-blessed); crates/ferrite-games/tests/m9_sizes.rs
  (`m12b_replay_costs`, `m12b_changes_timing_only`);
  docs/compilers/DESIGN.md, this file.

**Built:**

* **The blit twin** (`bench/c/blit_step.c`, header `twin: blit`): the
  same sprite, screen and result as `c/blit`, with the hand-written
  reference's algorithm (the screen address worked out once and stepped
  a pixel row at a time). `blit.c` is unchanged. The benchmark
  (`tests/bench.rs`) shows `asm/blit Nx` on the twin's row and a line
  splitting the gap: c/blit over c/blit_step is the algorithm, c/blit_step
  over asm/blit the compiler (shares of the logarithm of the gap).
* **`call-save`** (study item 3; isel.rs `saves_begin`,
  `keep_in_preserved`, `plan_call_saves`, `saves_end`): a dirty value in
  a register the callee changes that is needed again within six IR
  instructions (no call in between) or leaves the block in a register
  is (1) moved to a spare register the callee keeps (its IPRA set), or
  (2) pushed before the call and popped after it into a pair the call
  leaves free, instead of being written home and read back. Words and
  bytes (A, or any half of a pair). The same around the 16-bit multiply
  and divide helpers, whose dying operands are no longer written home
  first; a value also whole in a register the callee keeps is no longer
  written back. Static frames only: not in IX frames (recursion,
  interrupt code, callbacks through assembler), where the debugger reads
  callers' variables from their frame slots.
* **`stack-args`** (study item 5, the cheap half; isel.rs `prologue`): a
  static frame's copy of its stack parameters keeps the register
  arguments with `exx` instead of `push af/bc/de/hl` / `pop` (−6 bytes,
  −76 T a function). Callers storing straight into the callee's slots is
  not built (DESIGN.md says why).
* **Switches**: both in `--next` (release builds, on by default),
  `Opt` names `call-save` and `stack-args` (`--fno-call-save`,
  `--fno-stack-args`), `ZXC_NEXT_EXTRA=no-call-save,no-stack-args`
  takes them out of every build for measurements, `ZXC_NEXT=0` turns
  them off with the rest of `--next`; `call-save` is never used in IX
  frames.
* **Measuring tools** (ferrite-games `tests/m9_sizes.rs`, ignored):
  `m12b_replay_costs` plays Glimmerwood 2's replay script (the seeds of
  `replay_matches_the_original`, 1,000 steps on gardens 0, 2 and 5, the
  128K) and sums the T-states inside `step` and `enemies_update` (call to
  return, callees included) and of each update (`fr_update.go` to
  `fr_update`), the interrupt's time left out; `M9R2_BANK=4` moves the
  play logic to a bank the 128K does not contend, so the code's own
  T-states are counted, not where the beam was. `m12b_changes_timing_only`
  (before `no-call-save,no-stack-args`, after the default).

**Measured** (before: today's tree without the switches; "round 1" is
`call-save` with push/pop around calls only, "final" adds the moves to
kept registers, the helpers and their operands):

| | before | `stack-args` | `call-save` round 1 | both, round 1 | **final (both)** |
|---|---:|---:|---:|---:|---:|
| GW2 C bytes (bank 1 + main) | 6,773 + 1,861 = 8,634 | 6,773 + 1,855 = 8,628 | 6,658 + 1,852 = 8,510 | 6,658 + 1,846 = 8,504 | 6,658 + 1,846 = **8,504 (−130, −1.5 %)** |
| GW2 `step` / `enemies_update` bytes | 1,695 / 1,565 | 1,695 / 1,565 | 1,631 / 1,549 | 1,631 / 1,549 | 1,631 / 1,549 |
| GW2 replay, bank 4: `step` T (2,997 calls) | 41,621,327 | 41,621,198 | 41,575,525 | 41,575,359 | 41,575,359 (−0.11 %) |
| GW2 replay, bank 4: `enemies_update` T | 10,129,304 | (*) | 10,128,869 | 10,128,800 | 10,128,800 |
| GW2 replay, bank 4: updates T | 192,579,204 | 192,570,908 | 193,826,729 (**) | 193,817,922 (**) | 193,817,922 (**) |
| GW2 replay, bank 1 (as shipped): `step` T | 48,846,482 | 48,851,389 | 48,810,426 | 48,830,441 | 48,830,441 (−0.03 %) |
| GW2 replay, bank 1: `enemies_update` T | 11,867,085 | 11,870,796 | 11,878,088 | 11,882,375 | 11,882,375 |
| GW2 replay, bank 1: updates T | 192,178,274 | 192,169,133 | 192,184,615 | 192,100,363 | 192,100,363 (−0.04 %) |
| GW2 attract (`m9r2_update_costs`): work / step median T | 83,368 / 24,662 | 83,368 / 24,662 | 83,349 / 24,675 | 83,349 / 24,675 | 83,349 / 24,675 |
| Saltglass C bytes | 8,401 | 8,395 | 8,250 | 8,244 | **8,371 (−30, −0.4 %)** (***) |
| Saltglass update work median T | 271,252 | 271,221 | 271,105 | 271,110 | 270,916 (−0.12 %) |
| scoreboard: compiled C (release / `-Os`) | 21,383 / 21,245 | 21,365 / 21,203 | 21,257 / 21,087 | 21,239 / 21,045 | **20,821 / 20,644 (−562 / −601)** |
| scoreboard: C + runtime against SDCC's 21,672 | 27,214, 1.256x | 27,196, 1.255x | 27,088, 1.250x | 27,070, 1.249x | **26,652, 1.230x** |
| scoreboard: T of `main` against SDCC's 15,405,862 | 12,737,320, 0.827x | 12,734,280, 0.827x | 12,676,200, 0.823x | 12,673,160, 0.823x | **12,632,648, 0.820x (−0.8 %)** |
| benchmark: code bytes (C and BASIC rows) | 13,499 | 13,487 | 13,323 | 13,311 | **13,286 (−1.6 %)** |
| benchmark: T-states (sum) / geometric mean over M1 | 174,453,186 / 2.366x | 174,444,952 / 2.366x | 173,677,094 / 2.422x | 173,668,644 / 2.422x | 174,129,918 / 2.374x |

(*) The `stack-args` run's `enemies_update` sum met a call that never
returned (a scene change in garden 2) before the tool dropped such
calls; its other figures are unaffected. (***) Every Saltglass function has an IX frame (frame.rs: recursion,
interrupt code or calls back through assembler), and `call-save` is
not used in IX frames (DESIGN.md: the debugger reads callers' variables
there); with it there too Saltglass was 8,174 B (−227).
The final column is the default build at 15:51 (GW2's code is the
same as round 1's, byte for byte in size and in the replay's T-states;
the GW2 replay rows are round 2's run). (**) Between updates 523 and
720 of garden 2 the Kit's draw took 5-10 k T more an update in the
round-1 build, then the two builds' updates were equal again: a
frame-phase effect of the frame loop (the same steps, the same game
state, `m12b_changes_timing_only`), not slower compiled code. The
contended (bank 1) runs have such swings both ways (55 of garden 2's
1,123 updates differ by more than 3 k T) and sum to −21 k T there.

Where the bytes went: the scoreboard's `call-save` sites were 15 calls
and 47 runtime helper calls (`__zxc_mul16`, `__zxc_sdiv16`, ...) with a
store before and a reload after (a scan of the corpus listings, as the
study's `callsave.py`); round 1 took the calls, the final version the
helpers and the values the callee leaves alone too (−618 B with
`call-save` in IX frames as well, −562 B without). Glimmerwood 2's
sites are plain calls (`step` −64 B, `enemies_update` −16 B: `push af
/ ld a,c / ld (__f+3),a / pop af ... ld a,(__f+3) / ld c,a`, 10 B and
55 T, became `push bc ... pop bc`, 2 B and 21 T). The study's estimates
were at least −73 B on the games and −396 B on the scoreboard (item 3)
and −40 to −60 / −150 to −250 B (item 5): measured −130 and −30 B on
GW2 and Saltglass (−227 B with `call-save` in IX frames), −562 B on the
scoreboard's C.

**The blit twin** (final; T between the markers): c/blit 1,175,498 T
(273 B), c/blit_step 1,034,208 T (298 B), asm/blit 449,292 T. c/blit is
2.62x the asm: the algorithm 1.14x (13 % of the gap), the compiler 2.30x
(87 %). Before M12b: 1,181,154 / 1,039,424 T, 2.63x = 1.14x × 2.31x. So
the gap is the compiler's code for the inner loop (the asm keeps the
sprite pointer in DE and the screen in HL with `ex de,hl`, three bytes
unrolled with `inc l`), not the address arithmetic.

**Checks** (2026-12-08, on the final code unless said):

* `tests/m12b.rs`, new, 7 tests: a word and a byte pushed across a
  call, a value used after a second call not pushed, a value moved to a
  pair the callee keeps, a value pushed across `__zxc_mul16`, the stack
  parameter copy under `exx` (exact listing lines), and generated
  programs with calls, multiplies and divides (300 seeds by default,
  `ZXC_M12B_SEEDS`; 3,000 and, in round 1, 4,000 passed) against the IR
  interpreter. No new peephole forms (no superoptimiser proof needed).
* Compiler crates (zxc, zxc-ir, zxc-z80, zxc-c, zxc-basic, zx-pack,
  zxc-rt, zxc-contract, zxc-debug, zx-lang, zx-lang-lsp, zx-unit):
  494 passed, 12 ignored, with `ZXC_NEXT=1` and with `ZXC_NEXT=0`.
  `fuzz_10000`: passed (four times, the last on the final code).
* ferrite-games (`--no-fail-fast`, goldens, kit1_identity,
  ergonomics_demos, the replays, the robot playtesters): 287 passed, 0
  failed. **No golden changed, none re-blessed.**
  `m12b_changes_timing_only`: the same game state at every update in
  all 9 runs (Saltglass, GW2 128K, Low Orbit 48K and 128K, Tideway,
  Cogwhistle, Skerry 128K, Swarm, Rooms); GW2's update 195 took one
  frame less, the others' elapsed frames are the same throughout.
* Emulator (zx, zx-tape, zx-sweep) 193 passed; studio libraries 324
  passed; studio `cd crates/ferrite && cargo test --bins` 451 passed;
  `cmp` of games/showcase/glimmerwood.tap and .tzx against build/:
  identical.
* Benchmark: no row slower or bigger than its baseline; **baseline
  re-blessed** (crates/zxc/bench/baseline.txt; the old one kept in
  tmp/m12b/baseline.txt.before-m12b).
* `tools/verify-all.sh` ran twice (logs not kept): 15:15 with
  `ZXC_NEXT_EXTRA=call-save,stack-args`, 16:00 with the defaults on and
  the IX-frame variant that was then dropped (above); after going back,
  the compiler crates (`ZXC_NEXT=1`, `--no-fail-fast`) and Skerry's
  tests passed again (16:26).

**Left** (for the next session):

* `call-save` in IX frames (all of Saltglass's code: −197 B more there,
  −56 B on the scoreboard, the benchmark's geometric mean 2.424x against
  2.374x). It needs the debugger to find a pushed variable: a stack
  location (`Location::Frame(Sp, ..)`, from the call to the pop) for
  each variable a pushed value shows, in place of "optimised out"; then
  `debug.rs` `unwinding_and_parameters` holds. Saving only temporaries
  there was tried (above; the change is kept as
  tmp/m12b/call-save-ix-frames.diff, against today's isel.rs) and made
  one update of Skerry's attract soak 899 T over budget: look at which
  Skerry function changed and why it got slower before trying again
  (isel.rs `Gen::call_save`).

* Item 5's other half: callers storing stack arguments straight into a
  non-reentrant callee's static slots. Only for functions no tool can
  call by name with the stack ABI (`static`, not address-taken, not
  named in asm, not banked), or with a second entry after the copy.
  The games have few stack-parameter functions (Saltglass one, GW2 one
  in main memory), so the gain there is small.
* `call-save` covers direct calls and the 16-bit helpers; the 32-bit
  helpers (`bin32`, through `__zxc_l`/`__zxc_r`: item 4), the shifts'
  helpers, `memcpy`/`memset` and indirect calls still write back and
  reload.
* The six-instruction window and the "no call before the use" rule are
  a heuristic: a value used after a second call still goes home (the
  push would only defer the store). Pushing across both calls when the
  value is used right after the second is not tried.
* During a call the pushed value is "optimised out" for the debugger;
  a stack location (CFA-relative) could show it.
* Items 4, 6 and 6b of the M12 table.

## M10a: the back end's remaining items (2026-12-07)

Time box 2.5 hours; M9 round 2's leftovers. Decisions in DESIGN.md
"M10a decisions". Measured as in M9 round 2 (Glimmerwood 2 on the 128K,
3,000 attract-mode frames, `m9r2_update_costs`; Saltglass's
`saltglass_plays_at_its_rate_with_no_overruns`; the benchmark suite),
each switch against the same tree with it off (the other agents' changes
landed meanwhile: Glimmerwood 2's bank 1 was 6,800 bytes at the start,
6,778 before `djnz` at the end).

| item | switch | default | Glimmerwood 2 bank 1 | Saltglass | benchmark |
|---|---|---|---|---|---|
| 1. counted loops down to zero, DJNZ | `djnz` | **in `--next`** | 6,778 -> 6,773 B; work median 83,811 -> 83,368 T (-0.53 %); step median 24,844 -> 24,662 T (-0.73 %) | 8,405 -> 8,401 B; 271,277 -> 271,252 T | 13,318 -> 13,252 B; 2.364x -> 2.366x; nothing slower or bigger |
| 2. contention in the cost model | `ZXC_NEXT_EXTRA=contention` | opt-in | no change (every function's register search picks the same attempt) | no change | no change (no banked code) |
| 3. static branch probabilities for `loop-freq` | `ZXC_NEXT_EXTRA=loop-freq` | opt-in | 6,786 -> 6,992 B (+3.0 %); work 83,500 -> 82,860 T (-0.8 %); step 24,691 -> 24,358 T (-1.3 %) | 8,403 -> 8,342 B; 271,223 -> 271,121 T | c/state +27 % T, bas/sieve +1.2 %; c/cmp8 -25 %, bas/state -17 %; bytes 13,252 -> 13,305 |
| 4. `iy-ptr` removed | (was `ZXC_NEXT_EXTRA=iy-ptr`) | gone | (opt-in before: no change) | | |

(Item 3 was measured with `djnz` on, against the default of that time.)

* **1. `djnz`** (zxc-ir `passes/reverse.rs`; isel; peep.rs `djnz`): a
  byte loop counter that only counts the trips (`for (n = 1; n < 6; n++,
  e++)`) is reversed in the IR to count down to zero (`c - 1 != 0` at the
  latch; the index, where still used on a rare path or after the loop, is
  rematerialised as `K - c`); the back end tests the decrement's own Z
  flag (`dec r / jr nz`, no `ld a,r / cp K`), gives the counter B first
  in the register search when B is as good (a bonus, not a trade: taking
  B from another byte cost moves and made Glimmerwood 2 8 bytes bigger),
  credits DJNZ in the estimate, and after branch relaxation turns `dec b /
  jr nz,L` into `djnz L` where the flags are dead. Glimmerwood 2's slot
  loops (in `step`, `pilot` and `enemies_update`) now close with `dec r /
  jr nz` or `dec a` on the home (`inc r / ld a,r / cp 6 / jr c` before); the counters there sit in C, D, E or L, not B (B is
  busy in those bodies), so no DJNZ in Glimmerwood 2 itself; the
  benchmark's and the generated tests' loops do get DJNZ. Round 2's 1-2 %
  of the step by hand is 0.7 % compiled (DJNZ itself and the counter in
  B across calls were the part the estimate assumed).
* **2. `contention`** (isel `contention_t2`; driver
  `contended_functions`; `Options::contended_banks` from the project's
  `models`: the 128K and +2 contend banks 1, 3, 5, 7, the +2A and +3
  banks 4-7; code below $8000 when `org` says so): the register search's
  estimate adds the time the ULA holds each code fetch of a function
  placed in contended memory (1.5 T a byte, 3 T an internal cycle with
  PC on the bus: a taken JR/DJNZ, an `(ix+d)` access). On Glimmerwood 2
  the estimates rise by about 40 % in bank 1 but the ranking of the
  search's attempts does not change in any function: the attempts come
  from `choose`, which weighs uses, not instruction forms, and the forms
  contention punishes (`(iy+d)`, taken JRs) are in every attempt alike.
  So the answer to "does it change choices on Glimmerwood 2's bank 1?" is
  no. Kept opt-in.
* **3. branch probabilities** (`ra::branch_odds`, used by `ra::block_freq`
  under `loop-freq`): leaving a loop (the latch's exit, `break`, an early
  `return` from inside it) 1 in 8, the loop's way on 7 in 8; a way to a
  return, `unreachable` or a call 1 in 4 against a way without; even
  otherwise (and for switches). `__builtin_expect` is not in the C front
  end (M10b's), so no hints. It makes `loop-freq` faster on Glimmerwood 2
  than round 2's even split did (step -1.3 % against -1.2 %) and Saltglass
  smaller and faster, but Glimmerwood 2's bank 1 grows by 206 bytes and
  the benchmark's `c/state` is still 27 % slower (its `for (;;)` state
  machine: the probabilities change the search's attempts there, not the
  rare path's weight). Not folded: the gate needs smaller or equal and
  faster on all three.
* **4. `iy-ptr` removed**: peep.rs `iy_ptr` (its window rewrite, liveness
  and the "IY equals the pair" analysis), the `Next::iy_ptr` switch, the
  driver's `iy-ptr`/`iy-ptr-rom`, `crates/zxc/tests/iy_ptr.rs` and
  superopt.rs `m9_iy_ptr_is_exact` (its rewrites no longer exist;
  `loop-iy` is instruction selection and needs no proof). The
  superseded section "M9 extra" below is history.

**Default: `djnz` is in `--next`** (`--fno-djnz`, `ZXC_NEXT_EXTRA=no-djnz`
take it out). Gates: smaller and faster on Glimmerwood 2 (above), not worse
on Saltglass or the benchmark (every program smaller or equal and faster
or equal: blit -1.6 %, cmp8 -1.5 %, structs -0.9 %, entities -0.9 %,
shifts -0.5 %); `fuzz_10000` passes; the new generated test passes; the
new peephole form has a superopt proof; the timing-only check holds for
every changed game that has the Kit's frame loop, and the others' suites
pass with their goldens unchanged (below).

**Tests.**
* `crates/zxc/tests/djnz.rs` (new): generated programs (byte loops counted
  up with `<` and `!=` from and to random constants, the index used on
  rare paths, as call arguments and stores, and after the loop through
  `break` and an early `return i`; `continue`; calls in the body; nested
  loops; a loop written counting down; a 256-trip `!=` loop) built with
  `djnz` and run on the machine against the debug build in the IR
  interpreter: 150 seeds by default, 3,000 run once; DJNZ in at least
  half the programs.
* `crates/zxc-z80/tests/superopt.rs` `m10a_djnz_is_exact`: `dec b / jr
  nz,L` = `djnz L` for every B, a spread of the other registers and
  flags: the same registers, the same path, the flags but S, Z, P/V.
* `fuzz_10000` passes with the new default (twice: with and without the
  B trade above).
* `m10a_changes_timing_only` (m9_sizes.rs, new; `M10A_OFF` names the
  "before" switches): `no-djnz` against the default, the same state at
  every update in Saltglass (600 updates), Low Orbit 48K and 128K
  (1,500), Glimmerwood 2 (1,500; the elapsed frames first differ at
  update 142, the state is equal throughout), Tideway (1,200) and Rooms
  (600). The games whose build changes (`m9_dump_builds`, `no-djnz`
  against the default): cogwhistle, the Kit's demo-c, glimmerwood2,
  loworbit, rooms, saltglass, skerry, skerry-bas, swarm, tideway;
  unchanged: showcase, dodge, demo, demo-bas, vector, gauges, tricks,
  hwtest. Cogwhistle, skerry, skerry-bas, swarm and the Kit's demo-c have
  no `fr_update` (the check samples there): their suites pass. **No
  golden moved** (every `games/*/tests/*.png` checksummed before and
  after); `kit1_identity` and showcase pass and were not touched.
* The ferrite-games suites of every changed game (cogwhistle, skerry,
  skerry_bas, swarm, rooms, loworbit, saltglass, glimmerwood2, tideway,
  kit_c, kit, kit9, ergonomics_demos, kit1_identity, showcase) pass, and
  so do the zxc-ir, zxc-z80 and zxc suites (the benchmark against its
  baseline included). The workspace builds with its tests.

**What is left.**
* DJNZ in Glimmerwood 2's own loops needs B free across the slot loops'
  bodies (spilling B round the calls by the callee's contract instead of
  keeping B out of the body): the register search would have to plan B
  for the whole loop (round 2's "B reserved across the body"), not per
  block boundary.
* Contention: to change choices it has to reach `choose` (and
  `iyloop`'s threshold: an `(iy+d)` access in contended code costs about
  as much as `ld hl,K / add hl,de / ld a,(hl)`), and main-memory code
  below $8000 is judged from `org` only (an asm-main layout's compiled
  code address is not known before assembly).
* `loop-freq`: the bench's `c/state` regression is in the search, not in
  the weights; a cap on how much a block's weight may fall below its
  loop's, or the weights for `choose` only (not for the estimate), are
  the next things to try. `__builtin_expect` (front end) would feed
  `branch_odds`.
* `bench/baseline.txt` was not re-blessed (the other agents' changes are
  in the tree too; the suite passes against it: nothing slower or
  bigger).

## M10b: front-end and banking leftovers (2026-12-07)

Time box 2.5 hours. The Skerry gaps (below in "Next"), the M8.1 banking
leftovers, and `zxc-rt`'s `contracts_hold`. Decisions in DESIGN.md "M10b
decisions". Tests: `crates/zxc/tests/m10b.rs` (front ends) and
`crates/zxc/tests/banking_m10b.rs` (banking, debugger).

* **Byte multiplies by a constant** (`x * 6` on a UByte, C's
  `(unsigned char)(x * 6)`): shifts and adds, no `__zxc_mul16` (whose
  module brought in the 32-bit multiplies too, 366 bytes in Skerry BASIC).
  Cause: the back end's shift-and-add for i8 multiplies (`mul8`, M9)
  runs only under `--next` in release; without it (debug builds,
  `ZXC_NEXT=0`, builds from before `--next` became the default) the
  helper was called. Fix: `zxc::bitlower` (new; after the optimiser, before code
  generation, every profile) rewrites an i8 `mul` by a constant into
  doubling and adds (the back end's own rule) when `mul8` is off; 0 and
  powers of two are left to the back end, 255 is a negation. Test
  `byte_times_constant_needs_no_helper` (9 constants, BASIC UByte and
  Byte, C, three profiles, values against a Rust model).
* **`1 << n` with a variable count** in C and BASIC: a byte result, or a
  count known below 8 (`n & 3`, `n % 8`, a byte shifted right by 5 or
  more), reads the runtime's 8-byte table `__zxc_bit8` (new module
  `bits`) instead of calling `__zxc_shl16`; a count that may be 8 or
  more gives 0 by a compare (the IR's rule). A 16-bit result whose high
  byte is read keeps the helper. `zxc::bitlower` again: it sees through
  truncations, masks, and `or`/`xor`/`and` with values whose high byte
  is zero. The table global carries its
  bytes in the IR (external, nothing emitted) so the interpreter and the
  fuzzers read the same values (the first version did not, and
  `fuzz_m6_on_the_machine` seed 58 caught it). Skerry: image 25166 ->
  25070 bytes (-96; `ZXC_NEXT=0`: -64), `shift` module gone; per
  evaluation (`near |= 1 << i`, counts 0-3) 80-155 T in the helper ->
  93 T inline, and the post loop's three spills around the call gone
  (57 T an iteration). Tests `one_shifted_by_a_variable_uses_the_table`
  (C: `near |= 1 << k`, `near & (1 << (k ^ 1))`, `(u8)(1 << k)`,
  `1 << (k & 3)` into a word, counts 0-23, machine and interpreter;
  BASIC UByte shift, counts 0-20), `a_word_shift_keeps_the_helper`.
  Skerry's attract run (`skerry_attract_flies_at_its_rate`, 128K, the
  same build with the table switched off by a temporary local switch,
  since removed): update work median 194450 -> 191712 T, most 599693
  -> 582309 T (the attract run's work depends on its timing: 550 and
  552 updates).
* **BASIC record arguments**: a record (variable, array element,
  record field) for a `T PTR` parameter, a BASIC FUNCTION/SUB's or a
  contract routine's `ptr`, passes its address without `@`; `@rec`
  still works; a record of another TYPE is an error naming both types.
  Cause: the argument lowering asked for a value of a record. Test
  `records_pass_to_pointer_parameters` (BASIC FUNCTION and asm
  contract, variable, array element, nested field; three profiles).
* **`AT`, `TAB`, `INK`, `PAPER`, `BRIGHT`, `FLASH`, `INVERSE`, `OVER`,
  `BOLD`, `ITALIC` as names**: CONST, variable and parameter names
  where a keyword cannot stand (after `CONST`/`DIM`/`AS`-lists, in
  expressions, as an assignment target: `INK = 3`, `ink2 = INK`); at the
  start of a PRINT item and a statement followed by a value the keyword
  wins (`PRINT INK 2; ...`, `INK 2`). Clear errors: a bare name in PRINT
  ("INK starts a PRINT item here (INK and its value); to print a
  variable named ink, write (ink)"), and an array, SUB or FUNCTION of
  that name ("ink cannot name an array: INK (...) at the start of a
  statement is the colour statement INK; choose another name ..."),
  since `ink(3)` would read as the keyword. Test
  `print_keywords_are_names_where_unambiguous`.
* **Banking, routines that never page (`;@ pages none`, or read from
  their code)**: a contract attribute `pages none` (zxc-contract)
  marks a hand-written routine that neither pages $C000-$FFFF nor uses
  memory there; without the mark, `zxc_contract::pages::high_use`
  reads the routine's code in the assembled image (register provenance:
  arguments, constants, values read from memory; fixed addresses at
  $C000 or above, pointers read from memory, `OUT` to a paging port,
  ROM calls, computed jumps, self-modified sites, pointer results read
  from memory are "may use"). Automatic placement then banks callers of
  such routines (a probe build lays the program out, then placement
  reads the routines' code), the "banked code calls hand-written
  routines" warning leaves them out, and `page_c000`, `db_*`, `bk_load`,
  `bank_set`, `page_out` always count as paging. Kit verdicts (GW2):
  `rand`, `bcd_add`, `bcd_cmp`, `spr_paint`, `bg_index`, `spr2_gfx`,
  `any_key` and most `sfx_*` are safe; `spr2_blit`, `spr_set`,
  `bg_queue`, `bg_set_glyph`, `cell_pix` (returns a pointer it read),
  `print_*`, `mus_*`, `db_*`, `kit_init` may use $C000. GW2's warning
  went from 11 functions (score_add: bcd_add, sfx_play, bcd_cmp;
  enemy_spawn: spr_paint; ...) to 5 (cell_relight_e: bg_queue;
  light_update, dew_set: bg_set_glyph; level_setup: mus_stop, bk_dzx0;
  step: mus_play). Test `routines_that_never_page_let_their_callers_be_banked`
  (Kit `rand`, `bcd_add` callers banked; `db_begin` callers kept; a
  game routine marked and unmarked). zxc-contract unit test
  `walks_and_judges`.
* **C called from hand-written code (or through a pointer) that writes
  through a pointer it is given**: under automatic placement it stays in
  main memory (the reason in the bank map); banked by hand, a warning
  (it runs with its bank at $C000, so a pointer into the back screen,
  sprite data or the mirror reaches the bank). "Given" is a parameter's
  value (also through its frame slot in debug builds) or a constant at
  $C000 or above; pointers read from the program's own variables are
  checked by the existing banked-data rules. GW2: none (its banked
  callback, `pilot`, takes no pointer; a first version that also counted
  pointers read from variables flagged it). Tests
  `callbacks_using_given_pointers`,
  `auto_placement_keeps_callbacks_using_given_pointers`.
* **A banked function returning a pointer into its bank's data (or one
  read from it) to code outside the bank**: a warning naming the
  function, the variable and the callers. Test
  `banked_pointer_returned_to_main_memory` (and none when only its bank
  calls it).
* **The debugger and banked stack arguments**: the parameters' homes
  already include the trampoline's 2 bytes (`far_bias`), and read right;
  the unwinder stopped at the far-call return entry. `DebugInfo::unwind`
  now steps over `__zxc_rets` entries (`zxc_debug::FAR_RETURNS`) to the
  caller's own return address. Test `debugger_sees_banked_stack_arguments`
  (five arguments, two of them on the stack, both profiles, on the 128K:
  call stack g5 -> main at the call's line, every parameter's value).
  Still flat: banked code has page 0 in the debug info (M8.1 note).
* **Contention hint**: the bank map says when hot banked code (called in
  a loop or through a pointer, and what that calls; no profile) is in a
  bank the 128K/+2 contend (1, 3), and how much room banks 4 and 6 have
  (and that the +2A/+3 contend 4-7 instead). Glimmerwood 2 (128K): "bank
  1: solid_at, score_add, cell_relight_e, enemy_spawn, enemy_flared, damp
  and 19 more (6778 bytes). Not contended there: bank 4 unused by
  compiled code (16382 bytes), bank 6 unused by compiled code (16382
  bytes) (it all fits in bank 4)", which matches the measured -9.9% for
  step with the play logic in bank 4/6. The game is not changed. Test
  `bank_map_hints_at_contended_hot_code`. Not done (optional):
  `banks = "auto"` preferring uncontended banks; the default order stays
  1, 3, 4, 6, since one order cannot suit both the 128K (1, 3
  contended) and the +2A/+3 (4-7), and the manifest's machine list is
  not known to placement yet.
* **`zxc-rt` `contracts_hold`**: `__zxc_tape` called SA-ALL ($075A) and
  RST 8 without a contract; behind it, LPRINT's module (`rst $10`,
  CHAN-OPEN, LINE-ADDR, LIST-ALL, COPY) had none either. ROM
  declarations in the modules, as `bsys.asm` does: `__zxc_rom_saall`
  (HL, IX; clobbers AF BC DE HL IX ALT), `__zxc_rom_error` (RST 8,
  noreturn), `__zxc_rom_chanopen`, `__zxc_rom_printa`,
  `__zxc_rom_lineaddr`, `__zxc_rom_listall`, `__zxc_rom_copy`; the code
  calls them by name (the same bytes). `contracts_hold` passes.

Output changes (every game built with `ZXC_NEXT=1` and `=0` before and
after; files compared byte for byte): with `--next` (the default)
cogwhistle (-4 bytes: two `1 << i` sites, the table added beside the
helper still used elsewhere), glimmerwood2 (-118: one site; and its bank
map hint and warnings), skerry (-96). With `ZXC_NEXT=0` also cogwhistle
(-435: no multiply module), saltglass (-37), swarm (-366: no multiply
module) and tideway (same size, code moved): byte multiplies by
constants. Everything else (dodge, gauges, hwtest, kit demos, loworbit,
rooms, showcase, skerry-bas, tricks, vector, vector128) is
byte-identical.

Checks run (after the last change): zxc-contract, zxc-debug, zxc-basic,
zxc-c, zxc-rt with `ZXC_NEXT=0` and `=1` (110 passed, 3 ignored, each);
zxc with `ZXC_NEXT=1` (237 passed, 8 ignored), zxc, zxc-ir and zxc-z80
with `ZXC_NEXT=0` (256 passed, 8 ignored), zxc-ir and zxc-z80 with
`=1` (19 passed); `fuzz_10000` (0 failures, 249 s); ferrite-games
`kit_contracts`, `kit_c`, `kit_basic`, `kit1_identity`, `showcase`,
`m9_sizes` and the game tests (skerry, skerry_bas, cogwhistle,
glimmerwood2, saltglass, swarm, tideway, dodge, gauges, loworbit,
rooms): 99 passed, no golden changed (none re-blessed); zx-lang (18
passed).

Left: `banks = "auto"` preferring uncontended banks (above); the hint
estimates hotness statically (a profile would be better); the count
compare of `1 << n` stays when the count is a loop index bounded below
8 (no range analysis here: Skerry's `i < ISLES`); banked code is still
page 0 in the debug info.

## M11: compiled code size, compact code for cold functions (2026-12-07, opt-in)

Time box 2.5 hours. Decisions in DESIGN.md "M11 decisions". Tools:
`crates/ferrite-games/tests/m11_compact.rs` (ignored; `M11_OUT=dir`):
`m11_dump_ir` (IR and asm of Glimmerwood 2 and Saltglass),
`m11_cold_profile` (T-states by C function over a whole session: GW2
from `main` through the title into 3,000 frames of attract play,
Saltglass through the title into 3,000 frames of soak play),
`m11_sizes` (C bytes with this process's `ZXC_NEXT_EXTRA`, and GW2's
48K gap as `fit_48k` builds it). The estimators are scripts in the
session scratchpad (`m11/tools/outline_est.py`, `xjump_est.py`,
`vm_est.py`).

**Phase 1: measured, then chosen.** Cold functions from the profile
(under 0.3 % of the C time; plus the once-a-game set-ups): GW2
`level_setup`, `hud_digits`, `enemy_spawn`, `score_add`, `intro_draw`,
`hud_full`, `start`, `main`, `title`, `flare_ring`, `enemy_flared`,
`pip_die`, `pip_respawn`, `dew_*`, `damp`, `friction`, `solid_at`,
`idle_step` (about 2.4 KB of the 8.6 KB of C; `pilot`, 592 bytes, runs
only in attract mode); Saltglass `new_game`, `spawn`, `title`,
`next_wave`, `show_hint`, `add_score`, `view_colours`, `set_view`,
`main`, `start`.

| estimate | Glimmerwood 2 | Saltglass |
|---|---|---|
| (a) outlining, exact repeats, every function | -384 B (4.3 %) | -615 B (7.2 %) |
| (a) outlining, cold functions only | -39 B (1.6 % of the cold code) | -60 B |
| cross-jumping (tail merging), every function | -26 B | -36 B |
| (b) bytecode for GW2's 21 cold functions (3,326 B native) | ~2,740 B incl. a 154-byte global pool (0.82x), before an interpreter of 600-900 B: net -0.1 to +0.3 KB | |

The bytecode estimate models a stack VM (top of stack cached, a
one-byte global pool index, one-byte short slots, immediates folded,
compare-and-branch fused) over the optimised IR. It does not pay: zxc's
native code is already dense where game code spends its bytes (a
global byte is a 3-byte `ld a,(nn)`; the IR's `addr`/`load`/`const`
fold into it); the C is twice the asm because of register allocation
and the asm's algorithms (M9), not encoding density. Even an optimistic
0.65x with super-instructions nets about 0.45 KB. Outlining was built;
the VM was not.

**The 48K answer.** GW2's whole compiled C is 8,646 bytes; the 48K
build ends 8,948 bytes (speed) or 8,682 (size) past $B020. Deleting
every byte of C would not fit it, so no code compaction can: the 48K
needs the K18 data levers (overlaying the 3.3 KB front end, moving
about 5 KB of tables and sprites above $C000, dropping the 1.3 KB AY
music: about 9.6 KB together). With those, the 48K is reachable only
with little margin; M11's `all` mode adds 0.3-0.5 KB to it, `cold`
almost nothing.

**Built** (opt-in; the default output is unchanged):

* `crates/zxc-z80/src/outline.rs`: procedural abstraction on the
  finished code (after isel, peepholes, tail calls, IPRA). Sequences of
  2-24 instructions inside straight-line code (no labels, jumps, calls,
  push/pop, nothing that reads or moves SP, no DI/EI/HALT, no inline
  asm, no compiled function's symbol, no debug event but variable
  locations, which move to the site) that occur at least twice become
  `__zxc_olN` stubs; each site is `call __zxc_olN` (3 bytes, 27 T with
  the RET), or `jp __zxc_olN` when the sequence ends with the
  function's `ret`. Greedy by bytes saved (`k n - 3 k - n - 1`).
  Register and flag effects are the sequence's, so IPRA's sets stay
  true; `(ix+d)`/`(iy+d)` work in a stub as at the site. Stubs are
  shared within one placement group (main memory, or one 128K bank)
  and placed before the group's first function (banking gives them to
  it, so a bank's stubs go into that bank).
* `crates/zxc/src/compact.rs`: `[compile] compact = "off" | "cold" |
  "all"` (zx-pack manifest key), `zxc::Options::compact`,
  `ZXC_NEXT_EXTRA=outline` (all) / `outline-cold`; release builds only.
  Cold: C `__attribute__((cold))` or `__cold`, BASIC `#pragma
  zxc_cold` (the next SUB/FUNCTION), functions under 0.5 % of a stored
  profile (`[compile] profile`), `ZXC_COLD=a,b` (development aid, IR
  names), and functions only cold functions call. `all`: every
  function; with a stored profile (`[compile] profile`, or
  `ZXC_COMPACT_PROFILE=file` for compact code alone, PGO's other
  decisions unchanged) only source lines under 0.01 % of its time
  (`ZXC_COMPACT_HOT=n`, per ten thousand) and the line-less compiler
  code of functions under 0.5 %. `ZXC_OUTLINE_TRACE=1` prints stubs,
  sites and bytes; `ZXC_OUTLINE_STMT=1` keeps every statement's
  breakpoint (no sequence crosses a statement).
* Profiles for that: `m11_write_profiles` (m11_compact.rs) writes the
  `zxc profile` text (as `zxc run --profile-out` and the studio do) of
  the `m11_cold_profile` sessions.
* IR: `FnAttrs::cold` (printed and parsed as `cold`). Small wiring
  edits: zxc-c (parse.rs, ast.rs, lower.rs), zxc-basic lower.rs,
  zxc lib.rs, project.rs, banking.rs (`check_far_targets` accepts
  `__zxc_ol` stubs: they are in the caller's bank), zx-pack
  manifest.rs.
* Debug info (zxc/src/debug.rs): each stub is a function named
  "(compact code)" (`skip`, stepped over, outside every C function's
  range), its lines are line 0 (compiler code); each site is a call
  site on its source line with the first outlined instruction's
  location, flags and CFA; stubs unwind SP-based (return address on
  top).

**Results** (128K GW2 = main memory + bank 1; the 48K gap is
`fit_48k`'s, and moves in 256-byte steps because the Kit's fast-RAM
layout is page-aligned, so the C bytes saved in the 48K build are
given too):

| | GW2 C bytes | Saltglass C bytes | GW2 48K gap, speed / size |
|---|---|---|---|
| default | 1,868 + 6,778 = 8,646 | 8,405 | 8,948 / 8,682 |
| `compact = "cold"` (the lists above) | 1,864 + 6,764 = 8,628 (-18) | 8,345 (-60) | 8,692 / 8,426 (C -23 / -20) |
| `compact = "all"` with the game's profile (0.01 %) | 1,831 + 6,676 = 8,507 (-139) | 8,293 (-112) | 8,693 / 8,427 (C -147 / -128) |
| `compact = "all"` with the profile at 0.05 % | -255 | | |
| `compact = "all"` | 1,841 + 6,495 = 8,336 (-310, -3.6 %) | 7,802 (-603, -7.2 %) | 8,436 / 8,170 (C -326 / -279) |

Speed (128K GW2, 3,000 attract frames, `m9r2_update_costs`):

* `cold`: update work median 83,811 T and step median 24,844 T, the
  same as the default (2,362 updates either way): no cost on hot code.
  The cold functions with their stubs over the session: GW2 352,037 ->
  356,102 T (+1.2 %, 1.4 T a frame); Saltglass `new_game` + `spawn`
  1,085,401 -> 1,154,487 T (+6.4 %); Saltglass's whole C +0.46 % over
  the session.
* `all` with the game's profile at 0.01 %: work median 83,959 T
  (+0.2 %), step median 24,766 T (-0.3 %, placement), 2,363 updates: no
  measurable cost; the stubs run 37 T a frame over the session.
  Saltglass with its profile: stubs 59 T a frame, the whole C +0.6 %
  over the session. (The profile is of the same attract session that is
  measured: optimistic for other play.)
* `all` with the profile at 0.05 %: work +1.6 %, step +2.1 %; at 0.2 %:
  +3.9 % / +5.8 %.
* `all`: work median 83,811 -> 90,145 T (+7.6 %), step median 24,844 ->
  27,803 T (+11.9 %), 2,362 -> 2,247 updates. Hot loops must not be
  outlined: `all` without a profile is for code that is not played.

**Tests.** `crates/zxc/tests/outline.rs`: 150 generated programs with
repeated statements in several functions, a recursive (IX-frame)
function and early returns, compact on, against the debug build in the
IR interpreter; 150 fuzz seeds against the default build and the
interpreter; the C attribute (cold functions only, the hot one not; off
= default; the debug profile never outlines); the BASIC pragma (and the
IR text round trip); the debug info of stubs and sites.
`fuzz_10000` with `ZXC_NEXT_EXTRA=outline` (every release function
compact): 10,000 seeds, 0 failures (both profiles, the interpreter and
gcc). `outlined_fuzz_10000` (ignored): the same seeds, compact against
the default build: 0 mismatches, stubs in all 10,000. `profile_keeps_hot_lines`:
`all` with a profile leaves a hot line's code alone.
Glimmerwood 2's `replay_matches_the_original` passes with
`ZXC_NEXT_EXTRA=outline` (33 stubs, 150 sites), with that and its
profile (`ZXC_COMPACT_PROFILE`, 18 stubs, 66 sites) and with
`outline-cold` and `ZXC_COLD` set to the cold list (5 stubs, 11
sites). `m11_outline_changes_timing_only` (m9_sizes.rs, the default build
against `outline` on every function): Saltglass equal for all 600
updates, Low Orbit 48K and 128K for all 1,500, Glimmerwood 2 for all
1,500, Tideway for the first 1,115, where the elapsed frames first
differ (its true-time physics then moves on differently, as with
M9 round 2's `loop-iy`). `fit_48k` itself with `ZXC_NEXT_EXTRA=outline`: speed/next on
8,949 -> 8,437, size/next on 8,683 -> 8,171 (the best variant),
`__noinline` statics 8,910 -> 8,654 (speed) and 8,398 (size). Default output:
Saltglass's build byte-identical to before M11 (GW2's changed only by
another agent's `bitlower` work, `__zxc_bit8`); `compact = "off"` equals
the default in the tests.

**Seen on the way, not M11's:** for a while (seen 23:20-23:30) the
shared tree's fuzz failed with compact code off and on alike
(`fuzz_few_hundred` 4 of 300, seed 48 in the debug profile: machine
58,458, interpreter 54,614; 80 of the 10,000 seeds), and zxc-z80's
`m10a_djnz_is_exact` failed: other agents' work in progress. By 23:35
`fuzz_few_hundred` passed again, and `fuzz_10000` above was run after
that.

**What is left:**
1. The VM (b), if a game shows bytecode paying: super-instructions for
   `ld a,(nn) / cp n / jr cc` and field chains first; measure the
   interpreter at <= 500 bytes before building.
2. Parameterised outlining (the same shape with another constant or
   global, the operand inline after the CALL) and outlining across
   placement groups into main memory.
3. Cold by call frequency rather than profile share (`new_game` is 6 %
   of a session's C time but runs once a game); per-site gating by
   executions (the profile has T per line, not counts).
4. A game opting in: GW2 and Saltglass are unchanged (the gate);
   `compact = "all"` with `profile` in their manifests would be the
   game's choice.
5. The 48K Glimmerwood 2 needs the data moves of K18 first.

## M9: C code quality on game code (2026-12-07)

Where C loses to assembler on real game code, measured on Glimmerwood 2
(`games/glimmerwood2`, the C port of `games/showcase`) and Saltglass,
and the fixes in payoff order, all behind `--next`, which is now **on by
default** (`[compile] next = false`, `zxc --no-next` or `ZXC_NEXT=0`
switch it off). Tools: `crates/ferrite-games/tests/m9_sizes.rs`
(ignored; `M9_OUT=dir`): per-function size tables of Glimmerwood 2 (bank
1 and main memory), the asm original and Saltglass; every game's build
dumped for `diff -r` between two compilers; Glimmerwood 2's play
profiled per address; and `m9_next_changes_timing_only`, the check that
`--next` changes only timing in Saltglass and Low Orbit.

**Where the bytes go** (Glimmerwood 2's play logic in bank 1, 7,759
bytes before M9, by instruction class):

| class | share | |
|---|---|---|
| the work itself (ALU, table and field reads and writes) | 32.2 % | |
| frame-home traffic (`ld (__f_fn+k),r`, loads back) | 16.4 % | 1,274 B |
| register moves (`ld r,r'`, `ex de,hl`) | 15.5 % | 1,199 B |
| branches | 11.3 % | |
| 16-bit constants | 4.9 % | |
| compares | 3.5 % | |
| 16-bit `add`/`sbc` (addresses) | 3.4 % | |
| calls | 3.3 % | |
| `inc`/`dec rr` | 2.9 % | |
| `ld h,0` (zero extension) | 2.6 % | |
| `ld rr,K / add hl,rr` | 1.2 % | |
| `or a`, `ld a,0`, `push`/`pop`, `add a,255` | 3.0 % | |

The asm keeps the current creature's pointer in IY and works on it with
`(iy+d)` and DJNZ; the C keeps pointers and counters in static homes and
moves them through HL/DE. A third of the bytes are register-allocation
overhead (homes and moves): the largest gap, and not something a
peephole or an intrinsic fixes. What was fixable within M9:

| switch | what | Glimmerwood 2, bank 1 |
|---|---|---|
| `phi8` | bytes through block parameters and switches (`narrow::phis`): a switch on a zero/sign-extended byte switches on the byte; a block parameter whose uses all truncate, or whose incomings are all bytes, becomes a byte (absdiff, min/max, state machines) | -263 B |
| (`phi8`) | a byte switch loads A once (`switch2`), not before every case | (in the above) |
| `flags` | flag-liveness peepholes: `or a` after an instruction that set the flags from A, `cp 0` -> `or a`, `ld a,0` -> `xor a`, `add a,255` -> `dec a`, `ld a,(hl) / inc a / ld (hl),a` -> `inc (hl) / ld a,(hl)`; proved in tests/superopt.rs `m9_rules_are_exact` | -60 B |
| `hl-reuse` | the next field off the same pointer by `inc hl`/`dec hl` instead of `ld hl,K / add hl,bc` again | -50 B |
| `search-args` | M8.1's leftover: the register search's later attempts handle the A-locked argument case (`light_update` 22 B smaller alone) | -49 B alone, 0 with the others |

**Results** (each before -> after is M7.1's `--next` -> M9's; the
games' state was compared, see below):

* Glimmerwood 2 play logic (bank 1): 7,759 -> 7,401 bytes (-4.6 %);
  main-memory C 1,903 -> 1,868; light (`light_update..flare_start`)
  709 -> 594 bytes (asm 345); creatures 2,665 -> 2,671 (asm 1,318).
  Update work (`update_costs`, 2,246 and 2,294 updates in the same
  play): median 89,756 -> 87,225 T (-2.8 %), step median 27,626 ->
  26,415 T (-4.4 %).
* Saltglass: C 8,683 -> 8,447 bytes (-2.7 %; 8,898 with `--next` off);
  update work median 271,170 -> 271,557 T (+0.14 %: the draw is the
  Kit's asm, the C logic a small part; code position and contention).
* The 48K Glimmerwood 2 (`fit_48k`) is still too big: 10,104 -> 9,594
  bytes past the Kit's fast RAM (speed), 9,843 -> 9,330 (`opt =
  "size"`), 9,530 -> 9,010 (size and `__noinline` statics).
* Benchmark suite: geometric mean over M1 2.293x (`--next` off) ->
  2.331x (M7.1's `--next`) -> 2.364x (M9); code 13,913 -> 13,434 ->
  13,318 bytes; c/state -36 % T, c/structs -1.2 %, no program slower.
  bench/baseline.txt re-blessed with the new default.
* M9's targets (play logic -25 % bytes, median update -15 %) are **not
  met**: they need the register-allocation work below.

**Measured and not built** (the user's question about intrinsics):

* Page-aligned byte tables (`aligned(256)` with `ld l,a / ld h,T>>8 /
  ld a,(hl)` for a byte index): 19 such lookups in Glimmerwood 2's bank
  1 (`glyph_flags` 12, `glyph_class` 2, `pal_table` 2, `sine32`,
  `look_table`, `pip_frames`); 62 bytes saved and, profiled over 300
  frames of play, 65,000 T: 1.3 % of bank 1's time, 0.3 % of the CPU,
  before the padding that aligning eight tables costs. Not worth it now.
* Intrinsics (rotates, nibble swap, hi/lo byte, saturating add/sub,
  abs8/sgn): the games' sources have no rotates, nibble swaps or abs/sgn
  idioms and one saturating subtract (Saltglass's friction); hi/lo bytes
  already compile to byte selects. Glimmerwood 2's whole build calls one
  runtime helper (`__zxc_shl16` for `1 << i`), Saltglass 12 `__zxc_mul16`
  and 2 `__zxc_umul16x32` (real multiplies). Nothing to win.
* `__builtin_expect`: conditional jumps are 10.2 % of bank 1's time; if
  every `jr cc` were laid out not taken the gain would be at most 2.6 %
  of bank 1 (0.6 % of the CPU), realistically half that. PGO
  (`[compile] profile`) would be the better source for block layout.

**`--next` on by default.** `m9_next_changes_timing_only` builds
Saltglass and Low Orbit with `--next` off and on and compares the game
state (every C variable; Saltglass's played state as in its tests,
whose draw is timed) after each update, pointers compared by the symbol
they name: Saltglass equal for all 600 updates with the same elapsed
frames; Low Orbit 128K equal for all 1,500; Low Orbit 48K equal until
update 395, where the elapsed frames first differ (a faster update:
true-time physics then moves the ship by a different step, as on a
slower machine). Re-blessed: `games/loworbit/tests/golden-48k.png`,
`golden-128k.png`, `games/saltglass/tests/play-48k.png`. Unchanged:
showcase's tapes, `kit1_identity`, every other golden (the other
compiled games' code changes with the flip: cogwhistle, dodge, the Kit
demos in C and BASIC, rooms, skerry, skerry-bas, swarm, tideway; their
tests pass). Tideway's three
picture/soak tests fail the same with `--next` off and on (that game is
being worked on), so its goldens were left alone.

**Header fix** (`crates/zxc/src/kit.rs`): kit.h and kit.bas take the
Kit's values as assembled (`assembled_values`), so a module's `IFNDEF`
default gives way to the configuration there too: Saltglass's kit.h now
says `KIT_W3_ERASE 3` (was 0) and has `KIT_W3_SHADOW`. No tape changes
(every game's build compared); `config_beats_the_modules_ifndef_default`
checks the headers.

**Tests.** `fuzz_10000` passes with `--next` on (the new default); the
compiler crates pass with `ZXC_NEXT=0` and `=1` (call_args, banking,
banking_m81 included) except zxc-rt's `contracts_hold`, which failed
before M9 (`__zxc_tape`'s ROM call has no contract); ferrite-games all
pass with the default except Tideway's three (above). banking.rs's two
interrupt tests (`interrupts_during_far_calls`,
`kit_profile_far_calls_with_the_kit_isr`) failed with `flags` on: the
results were right, but the loop's new length locked to the interrupt's
phase so the ISR always hit the same instruction; the test programs now
vary the loop's length (`for (k = s & 7; k; k--) pad++;`) and pass
either way.

**What is left** (the payoff order for the next compiler stage):
1. pointer homes in IY/IX for the hot struct loops (`(iy+d)` instead of
   a home and `ld hl,K / add hl,de`): the asm's main advantage;
2. register allocation across the loop bodies: fewer home stores and
   reloads, fewer moves (a third of the bytes);
3. DJNZ for byte counters that are live in memory now (M10a: built,
   `djnz` in `--next`; B across a whole loop body is still open);
4. the K7 gaps: BASIC `x * 6` on a UByte calls the multiply helper,
   `1 << i` calls `__zxc_shl16` in C and BASIC;
5. page-aligned tables if a game shows more lookups than Glimmerwood 2.

### M9 extra (2026-12-07, after the flip): `iy-ptr`, opt-in

(Removed in M10a: `loop-iy` replaced it.)

`ZXC_NEXT_EXTRA=iy-ptr` (release builds, Kit runtime only; not part of
`--next`): a function that reaches fields off a pointer kept in BC or DE
keeps a copy in IY and reaches them as `(iy+d)` (peep.rs `iy_ptr`):

* IY is set after each definition of the pair (`ld iy,nn`, `ld iy,(nn)`,
  `inc iy`/`dec iy`, `push bc / pop iy`) or known equal when the pair is
  reloaded from a frame home stored from it while IY was equal (a
  must-analysis over the function; IY survives calls); dead syncs are
  left out; the caller's IY is saved on entry and restored before each
  return (`ret cc` goes through a stub). The address arithmetic goes
  where HL is dead afterwards (a register liveness over the function)
  and the carry of `add hl,rr` is not read; each window must be smaller
  and no slower, and the function as a whole smaller and (each line
  counted once) faster.
* Not in functions with IX frames, stack-relative code, inline
  assembler, IY in use, jumps out of the function; frame-home facts not
  where frame slots have their address taken. The ROM runtime keeps IY
  for its IM 1 handler; `iy-ptr-rom` allows it there for tests that run
  with interrupts off.
* Correctness: tests/iy_ptr.rs (generated struct loops with calls,
  early returns and field updates through the loop pointer, 150 seeds,
  3,000 run once, against the IR interpreter; it found one bug while
  being written: frame-home facts kept across a new IY value);
  superopt.rs `m9_iy_ptr_is_exact` (every rewritten operation and a
  two-field chain on the Z80 core); `fuzz_10000` with it on.
* Measured (against the default at 20:18): Glimmerwood 2's play logic
  7,401 -> 7,355 bytes (-46, all in `enemies_update`), median update
  87,225 -> 87,672 T (+0.5 %), step median 26,415 -> 26,529 T (+0.4 %):
  slower, because the loop's latch needs `push bc / pop iy` (25 T) every
  slot, the empty slots use one field only, and bank 1 is contended on
  the 128K, where an `(iy+d)` instruction is held at five more cycles
  than `ld hl,K / add hl,bc / ld a,(hl)`. Saltglass, Low Orbit, the
  other games and the benchmark suite are unchanged (no function where
  it pays). Kept opt-in; Tideway's output does not change with it.
* DJNZ was not built: the compiled C in Glimmerwood 2 and Saltglass has
  no down-counting latches at all (the `dec r / jr nz` in their builds
  are the Kit's asm); it needs counter reversal in the IR and a byte
  counter allocated to B across the loop body, the register-allocation
  work below. A dataflow over the frame homes found only 5 reloads of a
  home whose value a register still holds (15 bytes) in Glimmerwood 2
  and none in Saltglass: the home traffic is spills under register
  pressure, not redundant reloads.

### M9 round 2 (2026-12-07): loop register allocation

The three hottest loops of Glimmerwood 2's play logic (`enemies_update`'s
slot loop, `step`, `light_update`) first, by hand; then the part of it
that pays, in the compiler.

* **Phase 1, the bound** (hand-allocated from the compiler's output,
  spliced into the game with the `ZXC_SUBST_DIR` dev hook, measured on
  the 128K over 3,000 attract-mode frames): `light_update` by hand
  541 -> 318 bytes, step median -722 T (-2.7 %); `step`'s collide loop
  with the pointer in IY and the counter in a register, -87 bytes,
  -661 T (-2.5 %). With the rest estimated, the bound is 2.6-2.9 kT a
  step, about 10-11 % of the step median (26,415 T) and 3 % of the whole
  update (87,225 T, of which the render, Kit asm, is 44 kT). Over 10 %:
  built.
* **Found on the way: placement beats allocation.** The same play logic
  in bank 4 or 6 instead of bank 1 (bank 1 is contended on the 128K), no
  compiler change: step median -9.9 %, update median -6.4 %
  (`M9R2_BANK=4 cargo test --release -p ferrite-games --test m9_sizes
  -- --ignored m9r2_update_costs`). A change to the game's source and
  its level generator (`__bank(1)`), so left to the game.
* **Built: the loop pointer in IY** (isel/iyloop.rs; `Remat::Iy` in
  isel): a pointer that walks a struct or array through a loop lives in
  IY for the whole loop, fields as `(iy+d)`, stepped with `inc iy` or
  `add iy,de` at the latch, set with `ld iy,K` on the entry edges, saved
  and restored for the caller. It takes no register pair and no home,
  so the body gets BC/DE/HL. Several loops a function when they share no
  block. Kit runtime only (`loop-ra-rom` for the ROM runtime with
  interrupts off).
* **Built, opt-in: block weights from estimated frequencies**
  (`ra::block_freq`, `loop-freq`): faster on Glimmerwood 2, but 312
  bytes bigger there and a loss on the benchmark (`c/state` +27 % T).
* **Default: the IY pointer is in `--next`** (switch `loop-iy`,
  release builds, Kit runtime; `--no-opt loop-iy` or
  `ZXC_NEXT_EXTRA=no-loop-iy` takes it out). Every gate held: smaller
  and faster on Glimmerwood 2, not worse on Saltglass or the benchmark,
  the tests below, no new peephole forms (it is instruction selection;
  no superopt proof needed), and the timing-only check for every game
  whose output changes. Low Orbit's two goldens (48K, 128K) re-blessed:
  its attract mode now starts a frame earlier, so the picture at play
  frame 600 is one scroll step on; its state is the same update by
  update. Tideway's goldens and kit1_identity are unchanged.
  `ZXC_NEXT_EXTRA=loop-freq` (the weights) and `loop-ra` (both) stay
  opt-in; `loop-ra-rom` allows the IY pointer in the ROM runtime (tests
  with interrupts off).
* **Not built**: the byte counter in B with DJNZ (needs the IR loop
  reversed and B kept free across the body; 1-2 % of the step by hand,
  less than the IY pointer); contention in the cost model (the estimate
  does not know where code will be placed). Both built in M10a (see there).

Measured (128K, 3,000 attract-mode frames; "work" is fr_update.go to
fr_update, "step" db_end to fr_update):

| Glimmerwood 2 | banked C bytes | work median T | step median T |
|---|---|---|---|
| default before (20:50) | 7,401 | 87,225 | 26,415 |
| `loop-iy` (the new default) | 6,800 (-8.1 %) | 83,856 (-3.9 %) | 24,877 (-5.8 %) |
| `loop-ra` (IY + weights) | 7,112 | 83,872 | 24,580 |
| bank 4 instead of 1, no compiler change | 7,401 | 81,641 | 23,791 |

By function with `loop-iy`: `enemies_update` 1,989 -> 1,562,
`step` 1,771 -> 1,692, `light_update` 541 -> 497, `pilot` 624 -> 592,
`sync_sprites` 370 -> 350, `level_setup` 574 -> 575.

Saltglass (48K): C 8,447 -> 8,405 bytes, update work median 271,557 ->
271,277 T (992 updates in 6,000 frames, no overruns, either way). The
benchmark suite is unchanged (ROM runtime: the switch is off there).
Tideway: updates in play 200-400 T faster.

Glimmerwood 2's 48K gap (glimmerwood2.rs `fit_48k`, unbanked, how far
past $B020 the program reaches): speed, next on 9,594 -> 9,047 bytes;
size, next on 9,330 -> 8,781; the best variant (size, `__noinline`
statics) 9,010 -> 9,008. Still about 9 kB over: the 48K needs code or
data out, not the code generator.

Tideway, looked into: the timing-only check first showed an update of
14 frames against 5 at update 443 and the state differing after update
743. Not a miscompile or a slowdown: the boot from `main` to the first
update is one frame shorter with `loop-iy` (no C function's T changes
there; the Kit's asm sits 7 bytes lower and a wait meets a frame
boundary earlier), so "the first update after frame 507" was one game
update later in the `loop-iy` run, and the check compared update k with
update k + 1. The 14 frames were the scene change (652,754 T in both
builds, one update apart). Sampled from `main`, the state is equal for
1,163 updates, until update 1,161 of play ends a frame sooner (play
updates are 200-400 T faster); `began` and `done_at` (kit_frames
stamps) are left out of the comparison.

Correctness: tests/loop_ra.rs (new: generated programs, struct loops
with calls, early returns, `continue`, field updates through the
pointer, a word array walked by a pointer with `break`, a nested loop;
150 seeds, 3,000 run once, against the IR interpreter; it found one
bug while being written: the latch's `p + C` rematerialised as
`iy + C` where a later block needed it); `fuzz_10000` with
`loop-iy,loop-ra-rom`; the zxc suite with `loop-iy`; Glimmerwood 2's
`replay_matches_the_original` and the Tideway suite, goldens included,
with `loop-iy`; `m9r2_loop_iy_changes_timing_only` (m9_sizes.rs: the
games whose output changes, Saltglass, Low Orbit 48K/128K, Glimmerwood
2, Tideway: the same state at every update while the elapsed frames
are the same).

## M8: 128K banking (built 2026-12-07)

Decisions (syntax, trampoline, paging protocol, the banked-data rule)
are in DESIGN.md, "M8 decisions". Boriel B3 (MODULE/USE,
`--split-modules`) is not part of it: it waits for a zxbc 2.0 release
to test against, and B0107 stays.

Done:
* C `__bank(n)` on functions and variables; BASIC `#pragma zxc_bank = n`
  (`= main` ends it); `[compile] banks = "auto"` or `banks = [..]`
  places automatically, only when the program does not fit.
* Far calls through per-bank trampolines in main memory (7-byte stubs,
  every register kept, nesting and recursion across banks on the CPU
  stack, function pointers reach the stubs). **355 T** a call and
  return more than a plain CALL (`rom` profile, BANKM), **576 T** under
  the Kit (`page_out`); same-bank calls are plain CALLs.
* z80-asm `BANK n` / `ENDBANK`; zx-pack turns the banks into bank blocks
  that the 128K bank loader loads (.tap and .tzx, turbo too); start-up
  pages and checks every bank ("4 Out of memory" if the banks are not
  there, a red border under the Kit).
* Diagnostics: function bigger than a bank, full bank (with the
  biggest), main memory past $C000, banked variable named outside its
  bank, non-bankable functions (stack arguments, STDCALL/FASTCALL,
  Float arguments, interrupt-reachable), banks 2/5/8+, banked code
  calling routines above $C000, a banked program whose manifest names a
  48K machine; a warning for Kit routines called from banked code.
  `zxc run` and single-file tapes refuse banked programs (they hold main
  memory only: build a project). Bank map in `Build::bank_map`, printed
  by `zxc build` (on stderr):

```
bank map (128K):
  main     $8000-$BE28  15913 bytes, 471 free below $C000 (far calls: 59 stubs, 280 bytes)
  bank 1    4806 of 16384 bytes, 11578 free: 7 functions (4804 bytes), 0 variables (0 bytes), 7 placed automatically
  bank 3   15763 of 16384 bytes,   621 free: 23 functions (15761 bytes), 0 variables (0 bytes), 23 placed automatically
  bank 4   15762 of 16384 bytes,   622 free: 22 functions (15760 bytes), 0 variables (0 bytes), 22 placed automatically
  bank 6    4951 of 16384 bytes, 11433 free: 7 functions (4949 bytes), 0 variables (0 bytes), 7 placed automatically
```

Tests (`crates/zxc/tests/banking.rs`, 15; `crates/z80-asm/tests/banks.rs`, 3):
* Generated programs checked against the IR interpreter's result: C,
  2,641 lines, 55,714 bytes of code, `auto` (above); BASIC, 4,092
  lines, 50,685 bytes, by pragmas into banks 1, 3, 4, 6 (9.7-9.9 KB
  each, 12.9 KB main), and by `auto`. Calls main->bank, bank->bank,
  bank->main.
* A small C program on the 128K (.tap, .tzx, 128 BASIC and USR 0), +2A
  and +3: mutual recursion between banks 6 and 1 (40 calls deep), BANKM
  right inside the program; also in the `debug` profile.
* Interrupts during far calls: an IM 2 handler that pages bank 7 the
  ROM's way and puts BANKM back (128K: 290 interrupts, 108 in stubs and
  trampolines, 110 in banked code; +3 from .tzx: 284, 202, 46); the Kit's ISR with an isr_hook that pages by the Kit's
  rule (+2A: 386 interrupts, 134 in stubs and trampolines, 45 in banked
  code).
* Banked data used by its bank; the error for anything else; function
  pointers to banked functions; the far-call cost.
* Unchanged: dodge, kit/demo-c, kit/demo-bas build byte for byte the
  same with `banks = "auto"` (programs that fit are never banked);
  Kit demo (C) and Gauges rebuilt by `zxc build` give the same .tap as
  before M8; all zxc, z80-asm, zx-pack, zxc-ir/c/basic/z80 tests and
  the ferrite-games goldens (kit1_identity, showcase, Swarm, Rooms, Low
  Orbit, Gauges, Vector, build_path) pass unchanged.

Left (M8.1):
* Debug info: banked code is in page 0 at its $C000 address (flat), so
  the debugger cannot tell two banks' code apart; the listing has the
  bank (`ListingLine::bank`), `.fdbg` pages are not written yet.
* Not bankable yet: STDCALL/FASTCALL, Float arguments (the callee
  pops, or the trampoline would need to move the return address under
  the arguments); far calls from interrupt code (the trampoline's JP is
  self-modified, not re-entrant). Stack arguments of the default
  convention: **done (M8.1)**, below.
* A cheaper far call: 355 T is the price of keeping every register; a
  contract that lets the trampoline change BC (or pass the bank in a
  register) would save ~60 T; IPRA would then need to know.
* `auto` chooses by call-graph distance from `main`, not by heat (PGO's
  profile could choose); it does not move a function's string literals
  and constant tables with it; banks 0 and 7 only when named.
* BASIC: banked variables (DIM in a bank) are not built.
* Kit: routines that use $C000-$FFFF (glyph planes, the mirror,
  `bk_load`) called from banked code only get a warning (the four that
  return with another bank paged: an error since M8.1); a banked build
  with a hand-written asm `main` (AsmMain layout) gets no start-up bank
  check.
* Boriel B3 (see above).

### M8.1 fixes (2026-12-07: the compiler bugs Glimmerwood 2, K18, found)

Every program that built before builds byte for byte the same, with
`ZXC_NEXT=0` and `=1` (dodge, kit demo/demo-c/demo-bas, gauges, swarm,
rooms, loworbit, saltglass, vector, cogwhistle, tricks, tideway, skerry,
glimmerwood2, showcase: tapes, build.asm, generated kit.h/asm.h, bank
map and warnings compared).

* **"register a is in use"** (zxc-z80 isel.rs `load_byte`). Repro:
  `sa(pal_table[i], col, row)` with `sa(A, B, C)` (a contract), release.
  The call places in-place arguments first: the table byte was already
  in A, so A was locked; `col` went to B by loading the pair BC from its
  home (C still free), and `row` to C (B now locked) had to go through
  A. Now through HL when it is free, else A kept on the stack (`push
  af`). Only on the first compile of a function: the register search's
  later attempts still give up there as before, because Glimmerwood 2's
  `light_update` would otherwise take a search result that used to fail
  (22 bytes smaller) and the game's bytes would change. Lifting that is
  a candidate for `--next`. Tests: tests/call_args.rs (the game's line
  and four shorter forms against the IR interpreter; generated programs
  with 1-3 asm routines of random register contracts, bytes and pairs,
  extra clobbers, and compiled callees, whose arguments are nested
  table indexing, pointer and map reads: 60 seeds by default,
  `ZXC_CALLARGS_SEEDS`; 3,000 passed once; debug, release, release
  `--next`).
* **`banks = [1]` crashed the game**: automatic placement put functions
  that draw through the Kit into bank 1. The Kit's double buffer pages
  bank 7 at $C000 (Sprites 2 bank 0), where banked code is: the code
  returned into, or drew over, the wrong bank. Automatic placement now
  keeps in main memory every function that reaches hand-written code
  (directly or through compiled functions) or calls through a pointer,
  and every function called from one that pages $C000 (`db_begin`,
  `db_end`, `db_other`, `page_c000`). The bank map lists them with the
  reason ("kept in main memory by automatic placement: ..."; `Plan::kept`,
  `BankMap::kept`). Under the Kit an explicit `__bank` function that
  calls one of those four, itself or through main-memory functions, is
  an error (it would return into the other bank); one called from a
  function that pages them and reaching hand-written code gets a warning
  (it runs with its own bank at $C000, so a drawing routine would draw
  into it). Not detected: pure C that dereferences a $C000 pointer it
  was given while called from asm (a callback). Tests:
  tests/banking_m81.rs (a double-buffered Kit program from $B000 with
  `banks = [1]`: 33 functions banked, `draw` and `paint` kept with their
  reasons, run on the 128K: result and the back-screen writes checked;
  the error, directly and through main memory; the warning; the error
  of a program that still does not fit names what was kept).
  Glimmerwood 2 itself with its functions and level data unbanked and
  `banks = [1]` now stops with a clear error instead of crashing: main
  memory 9,336 bytes over, "automatic placement kept 28 functions in
  main memory: score_add (it calls hand-written bcd_add ...)". The rule
  is conservative: it cannot tell `rand` or `bcd_add` (which never touch
  $C000) from `spr2_blit`. Left: a contract mark for Kit routines that
  never page or read $C000-$FFFF (so `auto` can bank their callers), or
  an analysis of the hand-written code.
* **No warning when main-memory code read `__bank(n)` data.** Naming
  the data (indexing it, a pointer taken from it, a banked table of
  pointers, a banked struct's field) was already an error. The hole: a
  table of pointers or a struct field *in main memory* holding the
  address of banked data (Glimmerwood 2's `level_name[]`), read outside
  that bank. Now a warning naming the table, the data and the readers
  (none when only that bank's code reads it). Tests: banking_m81.rs
  `banked_data_read_from_main_memory`, each form. Not detected: a
  pointer to banked data returned by a banked function into main memory.
* **More than three arguments for a banked function** (optional item):
  supported. The trampoline leaves its return entry above the caller's
  return address, so a banked function with stack arguments (default
  convention) reads them 2 bytes further up (zxc-z80 `Options::far_entry`,
  `far_bias`); every call of it goes through its stub, even from its own
  bank. No change to the trampoline, so other banked programs are
  untouched. Still refused: STDCALL/FASTCALL, Float arguments. Test:
  `banked_functions_take_stack_arguments` (five and four arguments, a
  32-bit one, main->bank, bank->bank, same bank, recursion in an IX
  frame, a function pointer; both profiles; 128K and +2A, against the
  interpreter). Debug info: the unwinder's view of those stack
  arguments is not checked. **Checked (M10b)**: the parameters read
  right; the unwinder now steps over the far return entry.
* Checks run: zxc, zxc-z80, zxc-ir, zxc-c, zxc-basic, zx-pack tests with
  `ZXC_NEXT=0` and `=1` (359 passed, 8 ignored, each); ferrite-games
  glimmerwood2, kit1_identity, showcase.
* Left: the register search's attempts still refuse the A-locked case
  (above); `auto`'s conservative rule; pure C called from asm (a
  callback) that dereferences a $C000 pointer; a pointer to banked data
  returned into main memory. **M10b**: `auto`'s rule now reads the
  routines' code (`;@ pages none`); callbacks and returned pointers are
  detected; the unwinder steps over far returns (see "M10b").

## M7: Optimiser II (complete, 2026-12-07; M7.1 below)

Decisions, the per-switch ablation and the bench before/after are in
DESIGN.md "M7 decisions". Before-numbers (bench, SDCC and zxbc
scoreboards, Kit demos, Swarm) were taken before any M7 change.

Results (final build):

* Bench (38 programs): geomean 1.0550x faster over the 37 programs that
  existed before M7, 435 bytes smaller (12,407 -> 11,972); 1.137x with
  bas/floatloop (new in M7: 10,853,352 -> 599,650 T by Float demotion).
  Slower: bas/bm7 +2.65% (dead-regs; +8 T a loop), nothing else more
  than 0.17%. bench/baseline.txt re-blessed with these figures (that
  bm7 cost is the justification: dead-regs gains 1.023x over the suite).
* zxbc scoreboard regenerated (bench/scoreboard.txt): floatloop rows
  added (zxbc -O2/-O3 12,145,294 T); bm7 0.0873 -> 0.0896 s, the rest
  as before or better.
* SDCC scoreboard (70 corpus programs): zxc release 13,381,386 ->
  12,857,410 T (-3.9%; vs SDCC 0.87x -> 0.83x), code 39,978 -> 39,750
  bytes; 5 programs 0.4-1.5% slower (021, 025, 046, 056, 066).
* Kit demo (48K, work a frame, mean): BASIC 49,023 -> 48,637 T, C
  48,283 -> 47,998 T (asm 47,496 both); 128K BASIC 53,197 -> 52,812, C
  52,915 -> 52,629.
* Swarm: 50 fps on both models, 0 of 6,000 updates over a frame; 48K
  median 40,652 T an update, most 60,165 T; 128K busy 48,598 T on
  average, spare at least 1,225 T. (K5 changed the game since the
  before-figures: front end, pilot's game, `_frame`; its C functions
  3,816 -> 3,821 T a frame on the 48K.) Size: code and data end at
  $AE37 (121 bytes under $AEB0); with inlining off $AEB0, with every M7
  switch off $AF2D, 125 bytes past the budget: Swarm fits the 48K only
  with M7. With and without the M7 switches the game differs only by
  a one-frame shift of the front end's start; swarm.rs's goldens are
  unchanged (the picture is the same; not re-made).
* Proof: C corpus vs gcc and the interpreter, BASIC corpus vs zxbc,
  basic_oracle 29/29; fuzz on the final build: C `fuzz_10000` and M6
  3,000 seeds, BASIC `--fuzz`, `--fuzz-float`, `--fuzz-demote` 3,000
  seeds each: 0 mismatches. compare_refs 41 PASS + 1 INFO.
  kit1_identity, build_path, showcase (Glimmerwood's release tapes),
  ergonomics_demos, Swarm, kit_basic: pass (ferrite-games 185 tests);
  zxdb, ferrite-ai, zx-unit, zx-pack 178 pass; the compiler crates 309
  pass (zxc-debug, inline sites, stepping). zxc-rt `contracts_hold`
  fails on another agent's `__zxc_tape` (ROM call without a contract),
  not M7's.
* Compile time (release; M7 is off in debug builds): 5,324 lines of C
  102 ms (79 ms with M7 off), 5,086 lines of BASIC 104 ms (102 ms).
  Debug 42 ms (C); the BASIC program is past 64K in the debug profile
  (70 ms to report it).

Built so far (each switchable: `--fno-NAME`, `ZXC_OFF=NAME` in every
build, `ZXC_ABLATE=1` in the bench):

* `inline` (zxc-ir passes/inline.rs): compiled C and BASIC functions
  inlined bottom-up; inline sites in the debug info (callee frames in
  the call stack, its variables there); growth budget; empty functions
  that stay are never inlined (hooks, breakpoint places). Debug aids:
  `ZXC_INLINE_LIMIT=n`, `ZXC_INLINE_TRACE=1`, `ZXC_INLINE_GROWTH=pct`.
* `tailrec` (passes/tailrec.rs): self tail calls as loops.
* `tail` (zxc-z80 peep.rs `tail_calls`): `call f / ret` as `jp f` (also
  with IX frames), only for calls with nothing on the stack (TAIL_OK).
* `ipra` (zxc-z80 ipra.rs): calls of compiled functions assume only the
  registers the callee changes (callees compiled first).
* `-Os` / `[compile] opt = "size"`: no unrolling, only shrinking inlines.
* A program past the Kit's fast RAM gets "N bytes past $AEB0" (was a
  bare assembler assert).
* Fixes found on the way: isel spilled no argument that a call's
  argument moves had left only in a register the callee changes
  (UCase after inlining).

M6.5 leftovers done by the M7 helper (see DESIGN.md "M7 decisions"):
16.8 record fields (`;@ field x:i16.8`), constants keep the asm radix,
zero-size reserves unbound (already so; test added), #34 without
`[kit]`, BASIC library (string base 1, string/attr functions, POS and
CSRLIN after AT, `#pragma push/pop`).

Also built (DESIGN.md "M7 decisions"): the bytewise register
allocation (`dead-regs`, `bytes`, `known-bytes`, `next-use`), the
superoptimised `no_borrow` peephole (crates/zxc-z80/tests/superopt.rs),
compares against zero, jump threading (simplify `thread_consts`), PGO
(`--profile-use`, `[compile] profile`), Float demotion (`demote`), the
inliner's loop rule, and BASIC compatibility fixes found by the fuzzers
(`<<`/`>>`, constant gathering, zero-trip FOR with GOTO, 8-bit division
by zero; a zxbc shift defect excluded from the generator).

### M7.1 (session 2026-12-07: deadlock fixed, `noinline`, optimisations behind `--next`; what is left below)

Built (decisions in DESIGN.md "M7.1 decisions"):
* **Parallel copy deadlock fixed** (Saltglass with direct calls builds
  and passes all its tests from a copy: `SALTGLASS_DIR`). Cause: an IX
  frame (recursive or interrupt code; an asm-referenced function that
  calls asm counts) over 128 bytes clamped its homes at (ix-128), so
  several values shared one slot and the edge's parallel copy had two
  moves into one place. Now IX is biased (`ld ix,-B / add ix,sp`) so
  (ix+d) reaches 256 bytes; past that, or with inline asm, a clear
  error. A second, older release bug found by the new randomised test
  (seed 292): writing a value's memory home left another class's value
  (a block parameter) marked as still in that home (ra.rs `put`).
  Tests: crates/zxc/tests/pcopy.rs (3000 seeds passed once; 120 by
  default, `ZXC_PCOPY_SEEDS`).
* **`noinline`**: C `__attribute__((noinline))` / `__noinline__` or zxc's
  `__noinline` (with `__at`/`__bank`); BASIC `#pragma zxc_noinline`
  before a SUB/FUNCTION (tests/inline.rs `noinline_keeps_the_call`).
* **`--next`** (`[compile] next = true`, `ZXC_NEXT=1|0`; release only;
  off by default: the user flips it): `lsr` (struct-array pointers,
  loops without calls), `range8` (byte range compares as one), `mul8`,
  `shift24` (>>5, >>6), `field-off`, `known-consts` (peephole, proved
  in zxc-z80 tests/superopt.rs). Each also `--fno-NAME`. Off: every
  game's tape byte-identical (dodge, kit demo/demo-c/demo-bas, gauges,
  swarm, rooms, loworbit, saltglass, vector, showcase). Tests:
  tests/next.rs; the whole compiler suite and fuzz_10000 (release)
  pass with ZXC_NEXT=1.
* Measured with `--next` (bench, T): c/cmp8 -53.7%, c/entities -24.6%,
  c/tilemap -17.4%, c/structs -16.9%, c/shifts -8.0%, c/state -3.3%;
  BASIC within 0.8%; geomean over M1 2.293x -> 2.331x. Games (tap
  bytes): swarm -182, saltglass -107, loworbit -39, rooms -9,
  kit demo-bas -4; Saltglass's update -0.24% T, Swarm's main loop
  +0.16% T, Kit demo-c's mean frame -31 T; the rest unchanged (see
  "Left").
  Goldens that change (ferrite-games with ZXC_NEXT=1): Low Orbit
  golden-48k/128k and Saltglass play-48k, each the same pictures one
  or two frames earlier (Saltglass: the game's state identical for all
  256 updates of the run; its first update comes 12 frames after the
  play scene starts, not 13). Everything else passes.

Left, in payoff order, with what was measured:
* Pointer induction variables / strength reduction (LSR): built for
  struct arrays (scale >= 3) in loops without calls (`--next`); left:
  byte arrays, loops with calls (the pointer then lives in memory:
  Saltglass's move_enemies 2% slower), the sieve's two IVs and a carry
  exit.
* DJNZ by counter reversal: 18 count-only counters in the bench, mostly
  in loops whose values live in memory; at most ~11 T an iteration.
* bas/bm7 +8 T a loop (dead-regs rescues a value into DE that is spilled
  two instructions later: needs the register pressure ahead).
* c/print: putc8 inlined into puts8 (called once) is 0.4% slower than
  the call (register allocation of the merged loop).
* More superoptimised peephole rules (the harness in superopt.rs takes a
  rule and proves it; M7.1 added `known-consts`); PGO shows no gain on
  the bench: try it on Kit games, whose cold code is most of their size.
* `--next` on Swarm and Saltglass: per routine, move_enemies is 1,155 ->
  1,197 T a frame and Swarm's `_frame` 2,981 -> 3,062 (mul8 off: 3,004;
  the multiply's own call was counted under `__zxc_mul16`, but the main
  loop's median is still +0.1%). One switch at a time: mul8 alone +32 T
  in move_enemies, and known-consts alone +32 T too, though it only
  removes instructions. So code position counts here (contended memory
  below $8000?). This is not pinned down: look before the default
  flips. With lsr alone (the other parts off), Saltglass is 11 bytes
  past $BAF0: the setup of the pointers costs bytes, and the other
  parts more than win them back.
* LICM, IX/IY homes, a byte-wise 16x16 multiply: no measured case yet.
* Compile time: a 5,000-line BASIC program that fits in the debug
  profile, to time debug builds (the live-reload path) properly.
* From K9 (2026-12-07): no compiler gap found. The Tricks gallery is asm;
  the K9 modules' C and BASIC bindings generate and run (kit_c,
  kit_basic: 59 + 55 routines in two programs, because all seven K9
  modules with sound, beep2 and ay48 overflow $A200 from $6600 in one
  C or BASIC stub program: a size note, not a bug).
* From K10 (2026-12-07): no compiler gap found. *Tideway* (games/tideway/
  main.c) is plain C on Kit calls. Its hot paths are asm (road.asm,
  scale.asm); the game's C is ~20 kT of a 331 kT update. Notes:
  * The bindings would not take a `;@ struct` and a `;@ var` with the
    same name (`road_cam`), so the struct is now `road_pos`.
  * The KIT10 group's BASIC check runs in its own program (screen +
    maths + road + scale), as K9's did, for size.
  * `mx_trig = 0` in ferrite-game.toml did not drop maths.asm's `MX_SIN`
    reserve (`768*MX_TRIG`). kit.rs's layout evaluates the reserve sizes
    from all EQUs (`bind::values`), apparently including maths.asm's
    `IFNDEF MX_TRIG` default of 1. The workaround is for the game to
    define `MX_SIN` (games/tideway/cold.asm).
    Fixed: the layout now reads each text without the lines its `IF`/
    `IFNDEF` blocks leave out (`assembled_values`; test
    `kit::tests::config_beats_the_modules_ifndef_default`). Every game
    builds byte-identical; Tideway keeps its workaround. The bindings
    (kit.h, kit.bas) still read all EQUs: Tideway's kit.h says
    `KIT_MX_TRIG 1` and `KIT_ROAD_WAIT` 29000 (its [kit] sets 0 and
    28300), and Saltglass's says `KIT_W3_ERASE 0` (3). The same change
    there fixes them, with every tape unchanged.
* From K8 (2026-12-07): no compiler gap found. Cogwhistle (games/cogwhistle,
  C) compiled and ran as first written; iso.asm's 70
  routines bind from C and BASIC. A size note only: iso.asm with the
  Kit 1 modules overflows $A200 from $6600 in one stub program, so it
  is its own group (KIT8) in kit_c.rs and kit_basic.rs.
* The four K5 items under "M6.5 leftovers" (Kit tooling).
* K6 (docs/kit2/K6.md "Generator needs"): a Kit struct and a routine of
  the same name both become `kit_<name>` (a typedef and a function
  clash in kit.h); the bindings should refuse it. **Done 2026-12-07
  (M8 session)**: a routine whose C name is also a record's, a
  callback's or a variable's is a binding error naming both
  (zxc-contract `routine_names_do_not_clash_with_types`). BASIC
  accepted such a pair, so a BASIC build now refuses it too. And zxc's static
  frames (overlays) start a game holding what came before: K5's replay
  test now skips `__zxc_frames`; an option to clear them at a known
  point would make them state again. Not done: the start-up already
  zeroes them (they are inside `__zxc_bss`); what differs is what
  earlier calls (the title) left there, and clearing the overlay from
  inside a C function would also clear its own frame and its callers'.
  Clearing on entry the part of the overlay that a function's call tree
  uses (from its base to the deepest callee's end), as an attribute on
  the game's `start`, would do it.
* From K7 (*Skerry Post*, C on the 128K, 2026-12-07):
  - **Clobbers through a tail jump.** C trusts a routine's `;@ clobbers`.
    `wd_ground` ended in `jp sd_poly`, whose clobbers include IX, but
    `wd_ground` did not declare IX. The C caller's frame pointer was
    lost (`LD SP,IX` in the epilogue jumped into data). The static
    contract check (kit_contracts) did not catch it: it should follow
    tail jumps into routines whose contracts it knows.
  - **Code size.** The C game plus 20 Kit modules overflowed $A200 by
    95 bytes. `opt = "size"` gave the same end address ($A25F). Either it
    saved nothing on this program or the setting did not reach the C
    build: not investigated. Moving Kit modules into the 128K mirror
    region fixed it.
  - **`;@ var name:u8[]`** (unsized) is refused; the size must be written.
  - **No assembler macros.** The world tables are generated in Rust
    (ferrite_games::skerry).
  - **kit.h and kit.bas differ on foreign records** (second pass): a
    program of `flight` and `panel` alone compiles from C. kit.bas
    refuses it: "kit_sd_hz is in Kit module 'solid', which
    ferrite-game.toml does not select" (`fl_camera` writes an `sd_hz`,
    and flight does not use solid). One rule for both is needed: accept
    the record, or make the module declare it. kit_basic now puts flight
    with solid.
* The tank game (games/saltglass, 2026-12-07), its compiler gaps:
  - **"internal: parallel copy deadlock"** (zxc-z80 isel/ra.rs pcopy)
    when Saltglass's update is compiled outside `main`, as the Kit 5
    front end needs (frame/start are callbacks named in the fe_game
    record). The same code compiles inlined into main's loop. The
    failing lines are calls with four register arguments in loops (for
    example `kit_print_glyph(i < lives ? 128 : 32, 7 + i, 15, attr)`
    with `i` live across the call), and loops over struct arrays
    (move_chips, nearest_hint, draw_view's nearest-first pick) once
    several are inlined into one function. The workaround in
    games/saltglass/main.c: `update` calls the movers, draw_view and
    draw_hud through `static void (*const f)(...)` pointers, which
    keeps each a function of its own; then it compiles. Repro: replace
    those pointer calls with direct calls. **Fixed (M7.1)**: see above;
    the pointers can go (not changed: games/saltglass is not the
    compiler's).
  - No `noinline`: the only way to keep a function out of a hot caller
    (register pressure, the deadlock above) is a function pointer.
    **Done (M7.1)**: `__attribute__((noinline))`, `__noinline`.
  - C costs 200-500 T a hot statement (16-bit indexing of struct
    arrays, shifts by constants, `int8_t` compares): Saltglass moved
    its per-object loops to asm (view.asm: sg_locate, sg_radar,
    sg_pano, sg_ground) for 3-6x. **M7.1, behind `--next`**: bench
    c/structs, c/shifts, c/cmp8 measure them (-16.9%, -8.0%, -53.7%).
    By switch (each off against all on): lsr c/entities 23%, c/tilemap
    17%, c/structs 14%; field-off c/structs 6.5%; shift24 c/shifts 7.6%;
    mul8 c/cmp8 50% (its byte generator's `h * K` was the 16-bit
    runtime multiply; the compares themselves were already 8-bit);
    range8 c/cmp8 and c/state 3%; known-consts 0.5-1%.

## M6 (resume here)

BASIC B2, own Float, C additions, Kit bindings for BASIC, debugger
support (DESIGN.md section 8/9, M6; decisions in DESIGN.md, "M6
decisions"). Status 2026-12-07: built and tested except the B2 items
under "M6: what remains" (they move to M6.5 or later unless the
coordinator says otherwise).

### M6: built

| area | what |
|---|---|
| Float | 5-byte ROM-format memory objects; arithmetic through the ROM calculator (`fmath`, `fcalc`) or zxc's own (`fown`, `float = "own"`: 1 020 000 random operations bit-exact with zx-romfp, 2-6x faster); SIN..SQR, VAL, STR$, INT, ABS, SGN, PI, RND as a Float; zxbc's conversion rules (`fconv`); under a Kit map that overwrites the system variables, Float without `float = "own"` is a build error naming the EQU |
| Fixed | 16.16 in an i32; multiply = four 16 x 16 partial products with zxbc's rounding (`fixed_multiply` in zxc-rt), exact division, PRINT of every digit |
| B2 statements | DATA/READ/RESTORE, ON GOTO/GOSUB, TYPE records (also arrays of them, `PTR`), LBOUND/UBOUND, CAST, BOLD/ITALIC (zxbc's glyph rules, `bstyle`, zero cost when unused), optional parameters (ByVal), `--sinclair` (also `[basic] sinclair = true`) |
| graphics | PLOT, DRAW (lines, arcs), CIRCLE, POINT, ATTR, SCREEN$ (user decision 2026-12-07: Kit pixels by default, ROM-exact with `--sinclair`); report B before drawing; `zxc check --compat` names the first graphics statement and suggests `--sinclair` for ROM-exact pixels |
| library includes | zxc's own `point.bas`, `attr.bas`, `screen.bas`, `keys.bas` (GetKey, GetKeyScanCode, MultiKeys, KEY*), `string.bas` (left, mid, right, UCase, LCase), clean room |
| Kit bindings for BASIC | `;@ struct` -> TYPE (padded), `ptr<T>` results as typed records, `;@ var name:T[N] [at LABEL]` -> typed arrays at the label, declarations inside false IF/IFDEF blocks dropped (`bind::dead_lines` / `assembled`), String arguments to text parameters (constant text as static 0-terminated data; a String gets its terminator in its spare byte, `__zxc_str_text`) |
| ERGONOMICS top 10 done in M6 | #2 BASIC side (address rule), #3 (logical AND/OR/NOT on a bit constant warns), #8 (tables as typed arrays, TYPE padding, the `ptr<record>` copy rule), #9 (text without tricks), bug 4 (`check --compat` lists zxc extensions Z0101-Z0105) |
| C | varargs, `<stdarg.h>`, printf family (`stdfmt` / `stdio`), designated initialisers (C11), bit-fields (SDCC's layout, debugger `Type::BitField`); C float declined (see DESIGN.md) |
| debugger | Float, Fixed, TYPE records (expandable), Float arrays and Strings in zxdb, zxc-debug, the studio's Source tab and ferrite-ai `variables`; conditions on Float tested by the engine; zxc's own BASIC/asm library code (`zxc/...`) is not stepped into; runtime helpers belong to their routine |
| demo-bas | no field PEEK/POKE, no string trick: `kit_print_str("..." + CHR$(3) + "...", ...)`; 48 808 T/frame on the 48K (was 48 811), 52 982 on the 128K |

Numbers (release, `crates/zxc/bench`): BM8 76 684 452 T, 22.20 s (zxbc
-O2 22.23 s, ROM 23.43 s; Float demotion is M7). Graphics benchmarks,
seconds (ROM / zxbc -O2 / zxc): gplot 15.67 / 0.584 / 0.503, gline
4.41 / 1.967 / 1.162, gcircle 32.53 / 2.164 / 1.802, garc 27.58 /
20.83 / 6.60. The 18 earlier BASIC programs are unchanged (strings
-0.05%), geomean 3.985x over zxbc -O2.

Differential fuzzing against zxbc 1.19: `zxc differ --fuzz-float`
(new: Float, Fixed and integer variables, maths functions, conversions)
600 of 600 programs identical after fixing the four typing rules it
found (folded operators and ABS typed by value, INT always a Long; see
DESIGN.md); its generator avoids zxbc's two known, accepted differences
(Fixed division, regrouped constants of a Float product). The integer
and string fuzzer (`--fuzz`) is unchanged.

Tests added: zxc `basic_gfx` (11), `basic_text`, `basic_records`,
`kit_types` (`kit_tables_are_arrays`), `project`
(`graphics_under_the_kit`), `c_m6` (7), corpus 073-076, BASIC compat
`folded_types.bas`; zxc-basic
`ergonomics` (3); zxc-contract `tables_are_arrays`,
`conditional_declarations`; zxc-rt `fixed_multiply`, `fown`; zxdb
`stepping_through_graphics`, `basic_floats_records_and_strings`;
ferrite-ai `ai_reads_floats_and_type_records`; zxc-c `errors`/`lang`/
`fuzz` M6 cases.

### M6: what remains

* Nothing of B2: see "M6.5 status" below for the leftovers. (demo-bas
  uses `kit_spr(i).x` since sprites.asm has `;@ var spr:sprite[SPR_SLOTS]
  at SPR_TAB`.)

### M6 finish (B2 rest), 2026-12-07 (resume notes)

Done, with tests (decisions in DESIGN.md "M6.5 decisions"):

* Array parameters (`a() AS T`, always ByRef; descriptors, LBOUND/UBOUND
  incl. dimension 0; global, local, String, record arrays): corpus
  `compat/array_params.bas` (zxbc differential ok).
* Optional ByRef parameters (default must be a variable, zxbc's rule;
  an error naming the fix otherwise) and optional parameters of CONTRACT
  routines: corpus `compat/byref_optional.bas` (zxbc ok).
* GOSUB / ON GOSUB inside a SUB or FUNCTION (zxc extension Z0106; a
  per-activation return stack in the frame): `basic_ext::gosub_inside_a_sub`.
* Dynamic arrays: DIM with run-time bounds, DIM DYNAMIC, REDIM
  [PRESERVE], ERASE (Z0107); local ones freed on return; debugger type
  `DynArray` (zxc-debug: value, expand, index, `s$` names; zxdb, the
  studio Source tab and ferrite-ai show them through zxc-debug):
  `basic_ext::dynamic_arrays_run`, `dynamic_arrays_in_the_debugger`.
* LOAD/SAVE/VERIFY CODE and SCREEN$ through the ROM's SA-ALL (zxc-rt
  `tape`), an error naming the fix in a Kit game: `basic_ext::
  save_code_and_screen`, `load_and_verify`, `errors_that_name_the_fix`.
* LPRINT/LLIST/COPY through the ROM (zxc-rt `lprint`, Z0108), compared
  with Sinclair BASIC's own output on the emulated ZX Printer:
  `basic_ext::printer_through_the_rom`.
* INPUT: an identifier (zxbc's `input.bas` function); the statement form
  is an error naming the fix.
* BASIC TYPEs read `Pt` in the debugger (a Typedef over the struct;
  `T PTR` likewise): `basic_ext::record_type_names_in_the_debugger`.
* Library includes (clean room, from zxbc's docs and observed
  behaviour): lib/*.bas, library.rs, corpus `compat/lib_*.bas` (11),
  `tests/basic_library.rs`. STATUS and the expected screens are
  re-blessed: 71 / 71 compiled, 71 identical to zxbc.

### M6.5 (the ergonomics pass after M6; DESIGN.md stage table)

From the ERGONOMICS.md top 10 (user, 2026-12-07) and K3's report:

1. #1 (rest): optional extra outputs of contract routines.
2. #2 C side: the address rule for C, and generated array declarations
   for `;@ var name:T[N]` in kit.h.
3. #4 `;@ internal`: hide internal routines from kit.h/kit.bas
   (zxc-contract records the attribute; the generated files still
   declare them; K3 marked 37).
4. #5 named constants, incl. `flag` constants.
5. #6 `;@ doc` lines and hover.
6. #7 diagnostics that name the fix.
7. #10 `;@ setup`, `;@ frame begin|end`: kit_setup / kit_start /
   kit_frame_begin / kit_frame_end (F10).
8. Typed callbacks: `act_fn` as `void f(kit_actor *)` (Swarm takes
   `void *` today).
9. `ptr<const T>` and typed `gfx_` step-list assets, so C stops casting.
10. `readonly`/`volatile` on Kit-maintained variables and fields.
11. Record initialisers for BASIC (path and wave steps).
12. Fixed-point record fields (the actor's fraction bytes `A_XF`/`A_YF`
    cannot be shown in the record today).
13. The cheap F12-F21 items; BASIC LPRINT/LLIST/COPY under the rom
    profile (docs/HARDWARE.md).

K3 notes: `spr_flip`'s parameter is now `mirrored` (was `on`); kit_c and
kit_basic group Kit 3 as a third program, with `with_uses`.

### M6.5 status (2026-12-07): done, leftovers below

Decisions in DESIGN.md "M6.5 decisions". Done, with tests:

* Optional extra outputs (C: trailing pointer params may be left out of
  a contract call; BASIC: trailing BYREF outputs, Z0109); `kit_rand()`.
* zxc-contract: `;@ doc`, `;@ setup|start N [R=V]`, `;@ frame
  begin|end N`, `const NAME[:type] [V] [flag]`, `readonly [by R]`,
  `volatile`, nested arrays `T[A][B]`, `ptr<const T>` (type words),
  `callback`; `Hints` (`#pragma zxc internal|flags|readonly|absent|
  callback`, BASIC `#pragma zxc_...`); `broken_requires`.
* Generated kit.h/kit.bas: doc comments, internals behind
  `KIT_INTERNAL`, const/readonly qualifiers, `KIT_X_S` char strings,
  typed BASIC CONSTs, table vars (`kit_bg_map(row, col)`, `kit_spr(i)`),
  `__at(addr)` on every var with a known address (checked against the
  assembly), typed callbacks (`void on_actor(kit_actor *a)`), absent
  modules' names; asm.h types Kit records, warns instead of dropping.
* build/kit-steps.asm: kit_setup/kit_start/kit_frame_begin/
  kit_frame_end (kit::step_routines).
* C: `__at`, PtrDiff by 2^n as a shift; gvn shares costly values by
  structural value number. zxc-z80: the FASTCALL byte stack parameter
  (static frame copied one byte late) fixed.
* Kit asm: step lines, `;@ internal`, flag/char constants, readonly
  variables and (Kit 2) actor/sprite-extension fields, F14 renames
  (`act_spawn kind`, `pf_step keys`, `print_str end_ptr`, `b2_hook_fn
  done`) with a Kit test against BASIC/C words, `spr`, `bg_map`,
  `bg_attr`, `fr_task_tab` vars, `sfx_step` record, typed `gfx_` step
  lists (Swarm's mirror.asm). kit1_base mirrors core/screen/sprites.
* `[kit] strip`: `readonly by R` is not a use of R. Debug info: a `;@
  var` is named after its asm label (an `at` var was missing).
* ERGONOMICS §3: all 37 rows tested (`crates/zxc/tests/diag_c.rs` 17
  tests, `diag_basic.rs` 31); §3 notes the wording that differs.
* `zxc build DIR` (F18); `zxc check --compat` sees the Kit (F17);
  BASIC record initialisers (`DIM s(2) AS kit_sfx_step => {{...}}`);
  BASIC library includes in any case, with `#pragma once`.
* demo-c, demo-bas: the §5 after style; `ergonomics_demos.rs` builds
  §5.2/§5.4's code and checks it is the demos' tape, byte for byte.
  Work per frame (mean T, 500 frames): BASIC 48K 49023 (was 48808,
  +0.44%), 128K 53181 (52982, +0.38%); C 48K 48176 (48387, -0.44%),
  128K 52306 (52517, -0.40%). No warnings.
* Swarm (games/swarm/main.c): no actor, anim or table casts left
  (`kit_act[n]`, `a - kit_act`, `kit_bg_map`, typed sfx steps);
  goldens unchanged; 48K C functions 3816 T a frame (3816), 128K busy
  47709 T (47707), C 3861 (3859).
* Regression: bench identical (37/37 T-states and bytes); zxbc
  scoreboard identical; BASIC corpus 71/71, 71 identical to zxbc;
  basic_oracle 24; C corpus 69 checked against gcc; fuzz 300 seeds, 0
  failures; compare_refs 41 PASS + 1 INFO; Kit 1 identity and the
  release tapes pass. SDCC scoreboard now: 70 programs, zxc release
  13 381 386 T against SDCC 15 405 862 T (0.87), code 39 978 B vs
  21 672 B.
* hwtest `every_model` (Pentagon golden) fails since another agent's
  crates/zx change at 05:17; hwtest's tape is byte-identical to the
  committed one, so not ours.

M6.5 leftovers:

* Done in M7 (DESIGN.md "M7 decisions", M6.5 leftovers): 16.8 record
  fields, the asm's radix kept, `KIT_W3_VC` unbound, #34 without
  `[kit]`, the BASIC library items, `#pragma push/pop`, both K4
  requests. The four K5 items at the end stay open (Kit tooling).
* Fixed-point record fields (the actor's `A_XF`/`A_YF` fraction bytes):
  need a 16.8 type in zxc-debug (a new `Type` variant every consumer
  matches on) and a C/BASIC spelling; not done. (Done in M7.)
* Studio hover of Kit docs (#6): the docs are in kit.h/kit.bas comments
  and `Contract::doc`; the editor hover is crates/ferrite UI (U1's).
* F12: CONSTs are typed, addresses hex, but small values decimal (the
  asm's radix is not kept); `KIT_W3_VC` (a zero-size reserve) is still
  bound. (Done in M7.)
* zxc's string.bas under string base 1; attr.bas/string.bas functions
  still missing; POS/CSRLIN after AT; `#pragma push/pop` (helper notes).
  (Done in M7.)
* #34 in a project build without `[kit]`: a game including kit.bas gets
  the "run zxc build" message, slightly misleading there. (Done in M7.)
* demo-bas keeps its sfx byte table (records would change the layout).
* Done in M7 (bind.rs test `var_lengths_are_expressions_and_names_do_not_clash`):
  both of K4's requests below. A `;@ var` length is an expression of
  numbers and consts (`u8[MAP_ITEMS/8]` binds as
  `kit_map_got[KIT_MAP_ITEMS/8]`, BASIC `(0 TO 7)`); a var whose C name
  is a record type's is an error at binding time naming both.
* From K4 (2026-12-07): a `;@ var` array size must be a name.
  `map_got:u8[MAP_ITEMS/8]` needed a `;@ const MAP_GOTN`, although
  `;@ reserve` takes the expression.
* From K4: the binding doesn't notice a `;@ var` whose C name equals a
  `;@ struct`'s typedef. `;@ var pf_plat:pf_plat[PF_PLATS]` made
  `kit_pf_plat` both the typedef and the array in kit.h. The C compile
  then failed at a use, with a message that didn't point there. K4
  renamed the var `pf_plats`. A diagnostic at binding time would name
  the clash.
* From K5 (2026-12-07): the strip (zxc/src/strip.rs) keeps too much
  around patched calls.
  * It counts every `;@` line other than a contract's signature as a
    reference from unit 0, which is always kept. So a
    `;@ patch site -> target` line keeps the whole routine that holds
    the site, even in a program that never calls it.
  * An `assert` (or any line) before a file's first routine "falls
    through" into it and keeps it.
  * With all of Kit 5 kept, `kit_bas_matches_the_contracts` was 3,893
    bytes over. K5 worked round it with small leaf routines for its
    patched calls (`scn2_frame`, `scn2_fn`, `fe2_start`...) and asserts
    at the files' ends.
  * Wanted: a patch line referenced from the routine that holds its
    site, and no fall-through from non-code lines.
* From K5: no `;@ cost` form for a routine that waits (frames, keys, a
  tape or disk). `scn_sync`, `scn_wipe`, `ui_name`, the `sav_` calls,
  Kit 1's `frame_sync` and `wait_frames` have no cost line, and nothing
  in the contract says why. Something like `cost waits` (or `cost N per
  frame waited`) would let the cost check and the docs tell the two
  apart.
* From K5: the static checker cannot follow a computed jump. Save's
  guard calls the ROM or DOS routine given in HL through
  `sav2_go: jp (hl)`. That routine and its callers are on
  kit_contracts.rs's K5 exclusion list. Wanted: a way to say "jumps to
  the routine in HL, which keeps contract X" (like `;@ patch` for a
  register).
* From K5: Kit parameter names may not be BASIC or C words (`data`,
  `end`, `char`, `at` failed `kit_names_are_not_basic_or_c_words`; K5
  renamed them `buf`, `after`, `place`). The bindings could rename such
  a parameter themselves (they are only names in a prototype or SUB).

## M5 (resume here)

Source-level debugger and profiler (DESIGN.md section 7; decisions in
DESIGN.md, "M5 decisions"). Status 2026-12-07: complete; the leftovers
are under "M5: what remains".

| area | what |
|---|---|
| `zx` | `Machine::run_to_points` (stop points with emulator conditions, the instruction at PC first, interrupt routines run through), `cancel_step` / `stepping`, `clear_breakpoint_conditions`, `Condition::value`; the source profile in S1's recording (`PerfConfig::profile` / `entries`: T-states and executions per address, the call tree from a shadow stack; `PerfFrame::profile` / `calls` / `t_start` / `t_end`) |
| `zxc-debug` | `expr`: C and BASIC expressions typed at an address, lowered to `zx::Condition` text or evaluated here (Float, strings); locals, watches, expand, `address_of`; `zxbc`: clean-room import of zxbc's `.dbg` (`zx-source-debug` v1) into a `DebugInfo` |
| `zxdb` (new) | the UI-free engine: breakpoints by file:line with conditions in the source language (lowered to the emulator, run at full speed; Float/string ones tested by the engine without a UI round trip), data breakpoints, step into/over/out by line, run to line, step back by line, stop classification, call stack with arguments, typed locals/globals/watches/hover ("optimised out" said so), the mixed view (`;@ inline` sites at their call sites), the profiler by line, function and frame |
| `zxc` | the C/BASIC `extern` binding of a `;@ var` keeps its record type in the debug info (it showed as UByte); tapes unchanged |
| `ferrite-ai` | `debug_run` with `file:line` breakpoints and source conditions, watches by `variable`; `step` by `line`; `disassemble` with `source: true`; `frame_budget` with `by_source`; new `variables` tool. Stop reports: the line and its text, the variables on it, the call stack, the locals. `performance` stays PERF.md's |
| studio | the Source tab (bottom dock; Debug menu): toolbar (continue/pause, step into/over/out/back, run to the clicked line), the file with a click-to-toggle breakpoint gutter, current line and heat map, the mixed view, call stack (frames selectable), locals, globals, watches, hover, breakpoints with conditions and hit counts, data breakpoints, the profile by function and line and per frame; the code editor's gutter toggles source breakpoints and marks the current line. The engine runs on the emulation thread (`Command::Source`, `Status::source`); the build's debug info is sent on every build and live reload; asm and source breakpoints are merged per address. Headless hooks `--open-window source-break=FILE:LINE`, `source-if=`, `source-after=`, `source-profile[=N]`, `source-watch=`, `source-mixed` |

Acceptance:

* **UI tests in the headless studio**: `ui::debug::source::tests::
  source_tab_stopped_on_a_c_line` draws the Source tab (egui, no window)
  over a C program stopped by the engine on a machine: the stop line, the
  call stack with arguments, locals, the current line, the heat map
  (T-states and executions per frame), the profile table, a frame
  selected (main's `i`), the mixed view scrolled to the PC; clicks in the
  gutter and on Step over become `SourceCmd::Toggle` / `Step`.
  `emu::source::tests::source_debugging_on_the_emulation_thread` drives
  the emulation thread with the tab's commands (the stepping test at the
  UI-level API): conditional breakpoint by line, step over, step back to
  exactly the breakpoint's instruction, step into twice, step out (the
  middle of the caller's line), a data breakpoint on a global (the line
  writing it), run to a line, the profile.
* **Conditions lowered to emulator conditions, full speed**: the
  breakpoint's sites are `Test::Machine` (the studio test and `zxdb`
  `engine.rs`), and a condition false five times gives exactly one machine
  stop (`conditional_breakpoint_runs_in_the_emulator`); `conditions.rs`
  checks the lowered C conditions against the evaluator over 300 random
  states, BASIC conditions, host conditions (strings), Fixed and Float.
* **Profiler totals = the machine's T-states**: every recorded frame's
  per-address sum equals its `t_end - t_start` (`zx` `perf.rs`), the
  profile's total equals the machine's elapsed T-states and the sum of
  the functions' self times (`zxdb` `profile.rs`), and in the studio
  every whole frame is the 48K frame (69888 T, give or take the last
  instruction).
* **The AI stops on a BASIC line and reads a record field**:
  `ferrite-ai/tests/source_debug.rs`: `debug_run` to `main.bas:5` when
  `n = 7`, `variables` reads `hero.score` (1007, a `;@ struct` field of
  asm data) and the whole record, steps by line, a data breakpoint on the
  field stops in the asm routine writing it.

Screenshots (headless studio, 1600x1100):
`/tmp/claude-0/s/644348934172/scratchpad/m5/c-debugger-gpu.png` (C:
stopped in `clamp` on a condition, call stack clamp <- move <- main with
arguments, locals, heat map, profile), `basic-debugger-gpu.png` (BASIC:
stopped in a SUB, a watch on the asm record `hero`), `c-mixed-gpu.png`
(the mixed view at the PC) in the same directory; the projects are
`cgame/` and `bgame/` there.

Tests added: `zx/tests/perf.rs` (`source_profile_sums_to_the_frame`,
`run_to_points_skips_interrupt_routines`; recording-never-changes-
emulation now with the profiler on); `zxc-debug` unit tests (expressions)
and `tests/zxbc_dbg.rs`; `zxdb/tests/engine.rs` (7), `conditions.rs` (5),
`profile.rs` (1), `stepping.rs` (the stepping test through the engine:
debug vs release over the corpus, 103 programs, 2349 values compared, 933
optimised out, none wrong); `ferrite-ai/tests/source_debug.rs` (2); the
studio's two tests above.

Last run (2026-12-07): `zx`, `zxc-debug`, `zxdb` 100 passed, 7 ignored;
`zxc` 65 passed, 4 ignored; `zx-pack`, `zx-unit`, `ferrite-ai`,
`ferrite-games`, `zx-basic` 293 passed, 2 ignored (`build_path`: the Kit
demo and Glimmerwood byte-identical); the studio 104 passed, 1 ignored;
`tools/compare_refs.py` 41 PASS + 1 INFO; clippy clean on `zxdb`,
`zxc-debug`, `ferrite-ai` and the studio.

### M5: what remains

* Banked code: addresses are flat (page 0); 128K programs with code in
  paged banks resolve breakpoints and lines only in the unpaged map.
* zxbc `.dbg` import is a library function only: zxbc 1.19.0 writes no
  `.dbg`, so no build produces one and nothing loads it yet (tests use
  hand-written files).
* Inclusive time of a routine running when recording began (the main
  loop) is unknown (shown as such); a call-site record per call node
  would give it.
* Step back is bounded by the debugger history (about 3 s, kept while a
  debug tab is visible) and can land in a C interrupt routine.
* Data breakpoints on locals watch the address the local had when set.
* Not built: editing values from the Variables view, hover in the code
  editor (hover is in the Source tab), the compiler's static per-line
  estimate next to the measured one, PGO.

## M4: Kit bindings (2026-12-06)

Milestone M4 of DESIGN.md; decisions in DESIGN.md, "M4 decisions".

| area | what |
|---|---|
| `;@` syntax | `module`, `config`, `reserve`, `struct`/`field`, `callback`, `patch` lines; types `fn<CB>`, records, `T[N]`; multi-term costs (`cost 120 + 40 per pixel`); `stack N+` / `stack ?`; `const NAME VALUE` (checked against the EQU) |
| bindings | `zxc_contract::bind`: `kit.h`/`kit.bas` from the selected Kit modules, `asm.h`/`asm.bas` from the project's asm; constants, callback typedefs (`kit_task_fn`), typed records (`kit_sprite`, `kit_fr_task`), variables, prototypes with `__contract`; served to the build from memory and written to `build/include/` by the studio's and the AI's build |
| calls | isel: IX/IY arguments and results (`kit_sprite *kit_spr_slot(uint8_t)`), outputs after the first through pointer parameters (NULL skips), flag results as bool |
| Kit in projects | manifest `kit = true` / `[kit]` (`path`, `modules`, config keys), `[compile] heap/checks`; `zxc::kit`: modules found by their `;@ module` line, the `uses` closure, configs, the layout (contended up from $5B00, fast down from the stack, page alignment, the heap as a contended block, an assert on compiled code), the Kit start-up profile (`kitstart`); `build_project_with(manifest, read, list)` |
| heap | `zxc-rt/asm/heap.asm`: first-fit free list with coalescing, `malloc`/`calloc`/`realloc`/`free` in `<stdlib.h>` with contracts, checked mode (OOM, bad free: `__zxc_report`), not interrupt-safe (documented); random stress test against a Rust model |
| checker | copies, `EX (SP),HL` on the return address, SP as a data pointer, `;@ patch` sites (routines or any routine of a callback's shape), tail JP/JR through contracts (hooks), interrupts per path (`di`/`ei`, HALT with DI), `noreturn`, open stacks; `tests/kit_contracts.rs` has no hand lists and is clean on every Kit 1 routine |
| `--measure` | `ferrite --test-project DIR --measure` (tests' T-states per routine against `;@ cost`) and `--write-costs` (`zx_unit::measure`) |
| zx-unit | C functions with any number of arguments (stack arguments); `args` for routines with a contract |
| AI tools | `call_routine args` (per contract or the C convention; outputs decoded by type), `compile` (diagnostics, sizes, generated code with C lines and T-states, the contract), `routines` in C form for C projects (prototypes, compiled functions), the build writes `kit.h`; one prompt line on C projects and kit.h |
| demo | `games/kit/demo-c`: the Kit 1 demo in C, 50 fps on 48K and 128K (`ferrite-games --test kit`) |

Tests added: `ferrite-games/tests/kit_c.rs` (every Kit routine, 142 with
K1's modules, called from C against contract-checking stubs; `kit.bas`
read back against the contracts; C functions run by the Kit scheduler on
48K and 128K), `kit.rs::kit_demo_in_c_runs_at_50fps`,
`zxc/tests/project.rs` (Kit-style callbacks into C, listings),
`zxc-rt/tests/routines.rs` (heap stress and checked mode),
`zxc-contract` (checker shapes, records, prototypes), `zx-unit`
(six-argument C function, contract args, measure write-back),
`ferrite-ai/tests/c_project.rs::c_kit_project_tools`, the studio's
`measured_costs_are_written_back`.

C demo (`games/kit/demo-c`, `[compile] opt = "speed"`): 500 main-loop
updates in 500 frames, no overrun, on both models. Work per frame (from
`db_flip` to the next `frame_sync`, T-states over 200 frames):

| model | C min / mean / max | asm demo min / mean / max | mean C/asm |
|---|---|---|---|
| 48K | 45 611 / 50 544 / 56 861 | 42 446 / 47 461 / 57 245 | 1.065 |
| 128K | 47 436 / 54 681 / 61 893 | 44 863 / 52 249 / 61 636 | 1.047 |

Tape: compiled code 6107 bytes at $8000 (with the Kit), mirror 1184 at
$DB00, glyphs 2048 at $F800; heap $6500-$779F.

Tests: 869 pass in the root workspace (37 ignored: long runs and live
tools); see "Running the tests".

## M2: BASIC frontend (2026-12-06)

Milestone M2 of DESIGN.md; decisions in DESIGN.md, "M2 decisions".

| area | what |
|---|---|
| `zxc-basic` | Boriel ZX BASIC B1: preprocessor, lexer, parser (precedence and Sinclair-style calls settled by experiment), types and constant folding as zxbc, lowering to the shared IR with full debug info (lines, scopes, variables incl. Strings and arrays), the inline-asm adapter, the unsupported-feature table (`B01xx`, milestone, fallback note), a program generator |
| IR / backend | `Op::Asm` (one per ASM instruction, with its line), `CallConv::{Stdcall,Fastcall}` (Boriel layouts, callee pops), parameter slots in place on the stack, `zxc_ir::link` (a BASIC and a C module into one program), inline instructions in the line table with the statement flag |
| runtime | `bnum` (decimal), `bstr` (Strings on the heap, statement-scoped temporaries), `bprint` (PRINT, colours, AT/TAB, scroll, CLS), `bsys` (BORDER, PAUSE, BEEP and BEEPER for constant BEEPs, INKEY$, RANDOMIZE/RND, USR, STR$ of 32-bit values through the ROM's PRINT-FP); contracts checked |
| `zx-romfp` | `beep`: the ROM BEEP's parameters, bit-exact (compile-time BEEP) |
| driver | `zxc::build_basic`, `check_basic`; `zxc FILE.bas`, `zxc run` (prints the screen), `zxc check --compat`, `zxc differ` (files, `--fuzz`), `zxc oracle`; `zxc::differ`, `zxc::zxbc` |
| projects | `.bas` main or sources with C and asm (calls both ways), `.bi` includes, `kit.bas` / `asm.bas`, `[basic]` (`array_base`, `string_base`, `ignore_case`, `explicit`, `strict`, `fallback`, `zxbc`); the zxbc fallback (on while the corpus is below 100%; gaps in the warnings, `ProjectBuild::gaps`, `build/compat-gaps.log`); zero-size Kit reserves get an address |
| studio | `.bas`/`.bi` (and `.c`/`.h`) are sources in the Files tree; the editor highlights BASIC (ASM blocks as assembler) and compiles a `.bas` with zxc for Assemble / To memory / Run / Save .tap, errors at their lines; BASIC projects build and live-reload |
| zx-unit | `function = "name"` calls BASIC SUBs and FUNCTIONs (any case) in their convention (default, STDCALL, FASTCALL: callee-popped stack arguments, 8-bit values in the high byte) |
| AI tools | `compile` lists and shows BASIC functions and the fallback's gaps; `routines` shows `kit.bas`/`asm.bas` DECLAREs and the compiled SUBs/FUNCTIONs; `call_routine` calls them by convention; one prompt line on BASIC projects |
| Kit | `kit.bas` compiles for every module (96 + 96 routines in two halves), every Kit routine called from BASIC against contract-checking stubs, BASIC SUBs as scheduler tasks (`@sub`), `games/kit/demo-bas` (the Kit demo in BASIC) |
| game | `games/dodge`: a small game in plain B1 BASIC (UDGs, PRINT AT with colours, IN, INKEY$, BEEP, an ASM HALT); 48K and 128K; an autopilot scores 206 in 3000 frames |

Example:

```
$ cat hello.bas
DIM i AS UByte
FOR i = 1 TO 3
    PRINT INK i; "hello "; i * i
NEXT i
BORDER 1
$ zxc hello.bas                 # hello.tap (LOAD "" runs it, back to BASIC) + hello.fdbg
$ zxc run hello.bas             # the screen as text: hello 1 / hello 4 / hello 9, border 1
$ zxc differ hello.bas          # ok: screen, border and 1 variables match (zxbc 1.19.0)
```

Numbers:

* Conformance corpus (`crates/zxc/tests/basic`, `STATUS`): compiled by
  zxc **31 / 43 (72%)**: all 31 B1 programs; the 12 others use B2
  features (Float, Fixed, maths, graphics, DATA, ON GOTO, LBOUND,
  library includes, BOLD, RND as a Float, optional parameters). Every B1
  feature of DESIGN.md's table is in the corpus or a named test.
* Differential against zxbc 1.19.0 (screen, border, every global): all 31
  corpus programs identical; the oracle rules hold in both (22 tests);
  generated programs: 400 of 400 identical (`zxc differ --fuzz`, seeds
  5000-5199 and 9000-9199), 24 more in every test run. A 16-bit `SHL 0`
  / `SHR 0` by a constant is a zxbc 1.19.0 defect (unrelated values, no
  return to BASIC): zxc keeps the value, `shift_by_constant_zero`
  records it and the generator leaves it out.
* Gap log: the fallback logged each B2 use in the compat programs (e.g.
  `main.bas:4:5: [B0105] DATA/READ/RESTORE ...`); no B1 program needs it.
* Kit demo (`games/kit/demo-bas`, `opt = "speed"`): 500 updates in 500
  frames, no overrun, on both models. Work per frame (`db_flip` to the
  next `frame_sync`, T-states over 500 frames, same measurement for all
  three in `kit_basic.rs`):

| model | BASIC min / mean / max | C | asm | mean BASIC/C | BASIC/asm |
|---|---|---|---|---|---|
| 48K | 46 288 / 51 196 / 57 537 | 45 596 / 50 571 / 60 325 | 42 446 / 47 461 / 57 245 | 1.012 | 1.079 |
| 128K | 48 114 / 55 354 / 62 565 | 48 008 / 55 256 / 64 815 | 44 863 / 52 249 / 61 636 | 1.002 | 1.059 |

* Debug info: BASIC files in the `.fdbg` (`Lang::Basic`), statement
  stepping equal to the interpreter's trace, globals/locals/parameters,
  Strings shown as text, arrays, unwinding through SUBs and recursion,
  every ASM line a breakpoint (`basic_debug.rs`); mixed BASIC/C/asm
  projects have breakpoints in all three.

Tests added: `zxc/tests/basic_corpus.rs`, `basic_oracle.rs`,
`basic_project.rs`, `basic_debug.rs`, `basic_beep.rs`;
`ferrite-games/tests/kit_basic.rs`, `dodge.rs`; `zx-unit/tests/c_project.rs`
(`basic_subs_and_functions_are_called_by_name`); `ferrite-ai/tests/c_project.rs`
(`basic_kit_project_tools`); the studio's
`basic_project_builds_and_patches`, `basic_files_compile`,
`basic_highlight_covers_text`; `zx-romfp` `beep_parameters`;
`zxc-basic` unit tests.

Last full run (2026-12-06): root workspace 878 passed, 26 ignored
(default members 680, ferrite-ai and zx-library 110, ferrite-games 88;
3 failures in `ferrite-games/tests/vector.rs`, games/vector, which another
milestone was creating during the run); the studio 91 passed, 1 ignored;
`tools/compare_refs.py` 41 PASS + 1 INFO; clippy clean on the compiler
crates, zx-unit, ferrite-ai and the studio.

Remaining (M6 and later, as planned): B2 (Float/Fixed and the maths
functions, graphics, DATA, ON GOTO, TYPE, dynamic arrays, LBOUND, INPUT,
tape, library includes, `--sinclair`, BOLD/ITALIC), so the corpus reaches
100% and the fallback can be switched off by default; B3 with zxbc 2.0.

## M3: Optimiser I (complete, 2026-12-06)

Status: complete. The suite is 2.155x faster than M1 (geometric mean,
32 programs; target 2x); sieve 1.41x, crc16 1.39x and fill 1.02x the
hand-written asm (target 1.5x); typed BASIC is faster than zxbc -O2 on
all 18 programs; no differential mismatch; the stepping test finds no
wrong value. Built in two parts (a first checkpoint at 1.506x, then the
second part below). Decisions are in DESIGN.md, "M3 decisions" and "M3
decisions, second part".

Done:
* Stage-2 register allocation (`crates/zxc-z80/src/isel/ra.rs`):
  boundary locations per coalescing class, block-end parallel copies
  (loads, stores, `ex de,hl`), hoisted before a conditional jump when the
  other edge needs nothing; two searches, cheapest estimate kept; values
  operated on in place in their register or pair.
* IR passes: global promotion with a cost estimate (`passes/globals.rs`),
  narrowing (`passes/narrow.rs`), loop rotation (`passes/rotate.rs`), loop
  idioms memset/memcpy as LDIR (`passes/idioms.rs`), dead parameter
  cycles; backend peephole (`zxc-z80/src/peep.rs`); `__zxc_mul32` fast
  path for sign-extended 16-bit operands.
* Debug information for optimised code: register location lists,
  bindings per instruction deferred past a statement's first
  instruction, outer frames never show a register-held value; inline sites
  (for pasted asm routines) with a frame of their own in `unwind`.
* Leaving out unreferenced asm routines (`crates/zxc/src/strip.rs`,
  opt-in `[kit] strip = true`) and pasting `;@ inline` asm routines into
  compiled callers (`crates/zxc/src/inline_asm.rs`, `MInst::parse`), both
  added to M3 by the user on 2026-12-06.
* Second part: sinking (`passes/sink.rs`), value numbering, load
  forwarding and BASIC conditions as branches (`passes/gvn.rs`), full
  unrolling of small counted loops (`passes/unroll.rs`), live-range
  splitting around inner loops (`passes/split.rs`), faster runtime
  printing, division and multiplication, more instruction selection
  (see "M3, second part").
* `--fno-NAME` for every optimisation (mem2reg, simplify, globals,
  narrow, rotate, idioms, sink, gvn, unroll, split, regalloc, peephole,
  asm-inline), `zxc run
  --ablate`, `ZXC_ABLATE=1` / `ZXC_OFF=a,b` in the bench; `zxc differ
  --release`.
* Tests: `tests/stepping.rs` (release vs debug values at every
  statement), `tests/asm_inline.rs`, `ferrite-games/tests/kit_strip.rs`,
  `basic_oracle.rs` rule `power_of_two_mod_and_halving` (a fuzz mismatch,
  seed 5266, found during M3: zxbc masks MOD by a constant power of two
  and halves by a shift on Byte/Integer; zxc now does the same) and
  `zero_against_a_wide_equality` (seed 1143 of the debug differential:
  zxbc's `0 <= c` / `0 > c`, `c` an Integer or Long equality, give `c` /
  `NOT c`; zxc follows).

Benchmark suite (`cargo test -p zxc --release --test bench`): C programs
in `crates/zxc/bench/c`, typed BASIC in `bench/bas`, hand-written asm
references in `bench/asm`, Sinclair BASIC versions in `bench/sinclair`.
Every program writes 1 then 2 to 23728 around the timed part (interrupts
off); T-states between the two writes are exact. `bench/m1.txt` is the
frozen M1 baseline, `bench/baseline.txt` the regression baseline (1% T,
2% size; `ZXC_BLESS=1` rewrites it; re-blessed at this checkpoint),
`bench/scoreboard.txt` the zxbc 1.19.0 -O2/-O3 and ROM interpreter
figures (`-- --ignored scoreboard`). `ZXC_ABLATE=1` prints what switching
each optimisation off costs.

Results (T-states, interrupts off; geometric mean over M1 2.155x, 32
programs; first checkpoint 1.506x; `asm` is the time against the
hand-written asm, `zxbc-O2` against zxbc 1.19.0 -O2):

| program | M3 T | M1 T | x M1 | bytes (M1) | reference |
|---|---|---|---|---|---|
| c/fill | 558592 | 6322608 | 11.32 | 211 (366) | asm 1.02x |
| c/tilemap | 1127245 | 5554004 | 4.93 | 368 (521) |  |
| c/crc16 | 649394 | 2240789 | 3.45 | 260 (168) | asm 1.39x |
| c/print | 1614852 | 4650101 | 2.88 | 340 (444) |  |
| c/sort_u8 | 1446277 | 4130965 | 2.86 | 223 (364) |  |
| c/mandel | 6605283 | 15750745 | 2.38 | 727 (805) |  |
| c/blit | 1636296 | 3814194 | 2.33 | 409 (531) | asm 3.64x |
| c/sieve | 2528833 | 5263649 | 2.08 | 114 (168) | asm 1.41x |
| c/state | 1515561 | 2364867 | 1.56 | 432 (609) |  |
| c/xorshift | 1539041 | 2307091 | 1.50 | 196 (247) |  |
| c/fib | 869732 | 1096856 | 1.26 | 198 (225) |  |
| c/entities | 2818746 | 3433172 | 1.22 | 947 (1213) |  |
| c/line | 6583367 | 7979648 | 1.21 | 590 (691) |  |
| c/sort_u16 | 1833260 | 2187891 | 1.19 | 444 (492) |  |
| bas/bm7 | 302023 | 1717037 | 5.69 | 149 (196) | zxbc-O2 0.07x |
| bas/bm6 | 208017 | 937031 | 4.50 | 130 (168) | zxbc-O2 0.13x |
| bas/print | 1094860 | 3023828 | 2.76 | 147 (149) | zxbc-O2 0.52x |
| bas/mandel | 6603746 | 17087661 | 2.59 | 851 (919) | zxbc-O2 0.29x |
| bas/bm2 | 39985 | 100029 | 2.50 | 49 (54) | zxbc-O2 0.43x |
| bas/bm1 | 40025 | 95096 | 2.38 | 49 (54) | zxbc-O2 0.41x |
| bas/state | 1748592 | 4025899 | 2.30 | 704 (906) | zxbc-O2 0.51x |
| bas/tilemap | 2647526 | 6016807 | 2.27 | 575 (511) | zxbc-O2 0.18x |
| bas/sort | 3193392 | 6225357 | 1.95 | 592 (728) | zxbc-O2 0.13x |
| bas/bm4 | 116013 | 220029 | 1.90 | 84 (87) | zxbc-O2 0.11x |
| bas/bm5 | 208017 | 388029 | 1.87 | 113 (130) | zxbc-O2 0.20x |
| bas/bm3 | 1354902 | 2289075 | 1.69 | 121 (152) | zxbc-O2 0.57x |
| bas/hist | 1482062 | 2505094 | 1.69 | 237 (290) | zxbc-O2 0.17x |
| bas/strings | 1432492 | 2312091 | 1.61 | 303 (291) | zxbc-O2 0.17x |
| bas/sieve | 4351963 | 6161359 | 1.42 | 210 (192) | zxbc-O2 0.21x |
| bas/line | 7212909 | 9180211 | 1.27 | 724 (745) | zxbc-O2 0.37x |
| bas/fib | 889880 | 1122083 | 1.26 | 218 (263) | zxbc-O2 0.87x |
| bas/entities | 2916392 | 3509394 | 1.20 | 1008 (1309) | zxbc-O2 0.22x |

Typed BASIC against zxbc -O2: faster on all 18 programs (0.07x to 0.87x
of zxbc's time; print was 1.43x at the first checkpoint). Code is
smaller than M1 on 28 of the 32 programs; larger on c/crc16 and
bas/tilemap (unrolled loops; with `--fno-unroll` 121 and 443 bytes) and
on bas/sieve and bas/strings (+18 and +12 bytes).

BM1-BM7 (seconds at 3.5 MHz between the markers with the ROM's IM 1
interrupt running, T-states / 3 500 000; ratios are speed-ups of zxc M3):

| | Sinclair BASIC | zxbc -O2 | zxbc -O3 | zxc M1 | zxc M3 | M3 vs M1 | vs zxbc -O2 | vs ROM |
|---|---|---|---|---|---|---|---|---|
| BM1 | 4.370 | 0.0280 | 0.0280 | 0.0274 | 0.0114 | 2.40x | 2.46x | 383x |
| BM2 | 8.160 | 0.0268 | 0.0223 | 0.0288 | 0.0114 | 2.53x | 2.35x | 716x |
| BM3 | 19.995 | 0.6763 | 0.6763 | 0.6625 | 0.3920 | 1.69x | 1.73x | 51x |
| BM4 | 19.247 | 0.2918 | 0.2918 | 0.0636 | 0.0334 | 1.90x | 8.74x | 576x |
| BM5 | 23.026 | 0.2998 | 0.2998 | 0.1121 | 0.0602 | 1.86x | 4.98x | 382x |
| BM6 | 53.720 | 0.4676 | 0.4676 | 0.2710 | 0.0602 | 4.50x | 7.77x | 892x |
| BM7 | 77.655 | 1.2918 | 1.2918 | 0.4967 | 0.0873 | 5.69x | 14.80x | 890x |

(BM8 needs Float: M6.)

Ablation (`ZXC_ABLATE=1`; geometric-mean slow-down over the suite with
one optimisation off, worst program, code bytes):

| off | slow-down | worst | bytes |
|---|---|---|---|
| mem2reg | 1.737x | c/fill 9.07x | +2466 |
| simplify | 1.729x | bas/bm4 13.78x | +2917 |
| rotate | 1.228x | c/fill 4.55x | +102 |
| globals | 1.216x | bas/bm7 4.92x | +124 |
| regalloc | 1.211x | c/tilemap 2.38x | +1110 |
| narrow | 1.128x | c/tilemap 2.41x | +496 |
| unroll | 1.107x | bas/bm7 3.27x | -294 |
| gvn | 1.097x | bas/bm6 1.85x | +624 |
| idioms | 1.054x | c/fill 4.66x | +36 |
| sink | 1.035x | bas/sort 1.31x | +235 |
| peephole | 1.005x | c/crc16 1.03x | +56 |
| split | 1.004x | c/sieve 1.12x | +3 |
| asm-inline | 1.000x | (no Kit calls in the suite) | 0 |

(First checkpoint: simplify 1.46x, mem2reg 1.35x, regalloc 1.17x,
globals 1.12x, rotate 1.11x, idioms 1.07x, narrow 1.06x.)

Debug quality (release builds of the suite): 91.0% of 599 statements
have a breakpoint (first checkpoint 93.5%: folded and unrolled
statements lose theirs); 83.2% of 6083 (variable, statement) locations
known (83.8% of 5517; M1 debug builds: 100%). Stepping test: 103
programs, 9266 values compared (lines an unrolled loop hits fewer times
are not compared; 11400 at the checkpoint), none wrong, 2236 optimised
out in release (80.6% known; 81.1%).

Demo frame work (T-states; from the frame interrupt to HALT for dodge,
from `db_flip` to `frame_sync` for the Kit demos; min / mean / max, dodge
min / median / mean / max), before (M1 code), at the first checkpoint
and at the end of M3; all at 50 fps with no overruns:

| demo | 48K M1 | 48K checkpoint | 48K M3 | 128K M1 | 128K M3 |
|---|---|---|---|---|---|
| kit demo-c | 45611 / 50544 / 56861 | 43700 / 48613 / 54949 | 43472 / 48387 / 54721 | 47436 / 54681 / 61893 | 45300 / 52517 / 59753 |
| kit demo-bas | 46288 / 51196 / 57537 | 45160 / 50049 / 56409 | 43898 / 48811 / 55145 | 48114 / 55354 / 62565 | 45721 / 52954 / 60177 |
| kit asm demo (reference) | 42446 / 47461 / 57245 | same | same | 44863 / 52249 / 61636 | same |
| dodge | 1283 / 1989 / 6758 / 119123 | 1191 / 1665 / 6397 / 117852 | 1169 / 1416 / 5036 / 80520 | 1371 / 2076 / 6855 / 119374 | 1257 / 1504 / 5126 / 80957 |

The C demo's mean frame work is now 2.0% (48K) / 0.5% (128K) above the
asm demo's (BASIC 2.8% / 1.3%); dodge's mean is 25% below M1 and its
worst frame 32% (the score printing: PRINT's fast path). With asm
routines pasted in vs `[kit] inline = false` (mean, `kit_strip.rs`
`frame_work_with_and_without_inlining`): demo-c 48497 vs 48660 (48K),
53119 vs 53281 (128K); demo-bas 48922 vs 49051, 53560 vs 53721 (5
copies: `rand` x3, `spr_slot` x2).

`[kit] strip = true` (bytes of the image): demo-c 8955 -> 8258 (697
saved), demo-bas 9940 -> 9243 (697), a C program calling `kit_cls` only
783 -> 228 (555); dodge uses no Kit (0). Asm-only projects are untouched
(`build_path.rs` byte-identical).

`;@ inline` candidates in K2's modules (not edited; eligible bodies by
the checker, bytes): wire `w3_draw` 7, `w3_project` 7; frame `fr_page`
12; pixel `gx_mid0` 12, `gx_addr` 14, `gx_point` 15, `gx_plot` 16,
`gx_xplot` 16, `gx_unplot` 17, `gx_mid` 20; sched `fr_tasks_init` 16,
`fr_dirty` 18; maths `mx_dist` 29, `mx_div16` 32, `mx_mul8s` 33 and
larger. Those within 16 bytes qualify with a plain `;@ inline`; the
others need `;@ inline N`.

Differential: 10 000 generated C programs (debug and release vs the IR
interpreter and gcc), no mismatch; BASIC corpus (31 programs) and
generated programs identical to zxbc in debug and release builds
(`zxc differ [--release] --fuzz`; two mismatches found and fixed, both
zxbc rules, see above).

Last full run at the first checkpoint: root workspace 984 passed, 0
failed, 38 ignored; the studio 92 passed; `fuzz_10000` 0 failures;
`zxc differ --release --fuzz` seeds 5000-5599 identical after the fix
(one zxbc internal error); `tools/compare_refs.py` 41 PASS + 1 INFO.

Last full run (2026-12-06, end of M3): root workspace (`cargo test
--workspace`) 994 passed, 0 failed, 39 ignored (ferrite-games' 108
included: `build_path` byte-identical, `kit_c`, `kit_basic`,
`kit_strip`, `vector`, Glimmerwood); the studio (`crates/ferrite`) 101
passed, 1 ignored; `fuzz_10000` (release build) 10 000 seeds, 0
failures; `zxc differ --release --fuzz` seeds 1-500 and 1000-1399, and
`zxc differ --fuzz` (debug) seeds 1000-1399: all identical (seed 1143
in debug before the rule above); stepping test none wrong;
`tools/compare_refs.py` 41 PASS + 1 INFO; clippy clean on the compiler
crates; bench baseline re-blessed.

### M3, second part (2026-12-06)

Chosen from the exact profiler on the slowest-ratio programs and kept
when the suite's geometric mean improved (re-measure with `cargo test -p zxc --release --test bench`;
the exact profiler: `ZXC_PROF=c/sieve,asm/sieve cargo test -p zxc
--release --test bench -- --ignored profile --nocapture`):

* Runtime: `__zxc_utoa16` (powers of ten subtracted, no division; the
  32-bit `__zxc_utoa` takes it below 65536), PRINT's fast path in
  `__zxc_pr_put` (ROM font without INVERSE/OVER: eight rows unrolled,
  the attribute once), digits and printable string characters straight
  to it; `__zxc_udiv16` fast paths (divisor below 256: remainder in A,
  8 steps when the dividend is a byte too; divisor 256 or more: 8
  steps); `__zxc_umul16x32` a byte at a time, unrolled. bas/print 3.02 M
  -> 1.10 M T (now 0.52x zxbc -O2), bas/strings 1.00x -> 1.61x M1,
  bm3 1.12x -> 1.69x.
* Backend: 32-bit shifts by a constant inline (byte moves and at most 7
  bit steps; mandel 10.4 M -> 6.6 M T); adding whole pages (`p += 256`)
  changes only the high byte (`inc h`).
* IR: narrowing sinks extensions below `and`/`or`/`xor` and right
  shifts, compares values known non-negative unsigned (or as bytes), and
  removes dead wide instructions between rounds; `passes/sink.rs` moves
  pure computations to their first use within a statement (operands kept
  live no longer than before, compares to their branch; `--fno-sink`).
* `passes/gvn.rs` (`--fno-gvn`): constant chains (`+ 4 - 5`), BASIC
  conditions as branches (`(a as int) AND (b as int) <> 0`), common
  subexpressions (cheap ones within a block only), loads forwarded from
  stores and loads (GOSUB's return stack folds away: bm5 1.08x -> 1.87x).
* `passes/unroll.rs` (`--fno-unroll`): counted loops of at most 16
  iterations and 128 instructions copied per iteration (crc16's bit loop,
  tilemap's and print's glyph rows, blit's 3 bytes).
* `passes/split.rs` (`--fno-split`): a value an inner loop only carries
  is written to a slot before it and read back after it, when the inner
  loop is busy, entered on some outer iterations only, and the outer loop
  has a register to spare (sieve's `i`: 1.61x -> 1.41x the asm).
* Backend fixes found on the way: an `i1` live out of its block is not
  left in the flags; a branch tests a 0/1 byte in place (`inc r / dec
  r`) before the block-end copies; a value written to its own home in a
  parallel copy is marked there (a later copy may reuse its register); a
  spill through A no longer shows the variable in memory one instruction
  early. isel: a pair holding nothing live is used rather than evicting
  HL; a word in HL stored through another pair moves to DE; 7-place
  16-bit shifts through A and carry; `add hl,hl` for left shifts. The
  split pass leaves `i1` values alone (fuzz seed 1640: they have no
  memory form).
* Rejected after measuring: cross-block CSE of cheap operations (sort_u8
  slower: the value held a pair across blocks), reassociating chains
  whose steps are used (tilemap, print, blit slower after unrolling),
  splitting where the inner loop runs on every outer iteration (sort_u16
  slower) or the outer loop is full anyway (bas/sieve 1.36x -> 1.20x).

Results are in the tables above.

### M3: what remains

All acceptance targets are met. Left for later milestones (M7 and the
size profile). M7 did tail calls, C function inlining and the size
profile; the rest stays open (by measured payoff, DESIGN.md "M7
decisions", "Not done"):
* sieve's inner loop still indexes `flags[k]` afresh (pointer induction
  variables / strength reduction). The programs that gain least are
  sort_u16, entities, line, fib and c/state (1.19x-1.56x); fib and ack
  recurse through IX frames (no tail calls, no C function inlining).
* DJNZ (counter reversal), LICM, tail calls, IX/IY as variable homes,
  alignment, a byte-wise 16 x 16 multiply.
* No size-optimising profile yet: unrolled loops grow code (crc16 260
  bytes, 121 with `--fno-unroll`).
* A variable an inner loop carries after splitting reads as optimised
  out inside that loop (never wrong).
* The studio's call stack does not yet use `DebugInfo::unwind`'s inline
  frames (M5 UI).

## Next

* M12: see "M12" (M12a running: per-routine runtime linking and dropping
  unreferenced C functions; M12b proposed; register allocation after 1.0).

* M10a leftovers: see "M10a", "What is left" (B planned across a
  loop body for DJNZ in Glimmerwood 2's slot loops; contention reaching
  `choose` and `iyloop`; `loop-freq`'s `c/state` regression).
* M3 leftovers: see "M3: what remains".
* Driver API: a project build without packaging for live reload (the studio
  and ferrite-ai build a stripped manifest for it today) and a public helper
  mapping assembler errors through a `zx_pack::Expanded`.
* M4 leftovers: a `__section` attribute for C
  objects (the layout places the Kit's reserves and the heap, compiled
  code and data stay in one block).
* The showcase (games/glimmerwood2, Kit K18, 2026-12-07), its compiler
  gaps. Numbers are in docs/kit2/PROGRESS.md "K18".
  - **"internal error (please report): in cell_relight_e: register a is
    in use"**. A `static void` function with parameters (col, row:
    u8, i: u16, lv: u8) calls
    `kit_bg_set_attr(pal_table[glyph_class[map[i]] + lv], col, row)`,
    where `map` is `&kit_bg_map[0][0]` and the two tables are
    `u8[256]` from asm. Splitting the expression into locals did not
    help. The workaround in main.c writes ATTRBG and calls
    `kit_bg_queue`. **Fixed (M8.1)**: see "M8.1 fixes" (the call now
    compiles; main.c not changed).
  - **Size: C is about twice the asm** for the same rules. The
    creatures are 2,665 bytes of C against 1,318 of asm, and the light
    709 against 345. The largest functions:
    * `enemies_update` 1,949 bytes, with five creature updates inlined;
    * `step` 1,856;
    * `pilot` 745;
    * `light_update` 656;
    * `level_setup` 591.

    The C program (about 23 KB with the play logic) is 9.5-10.4 KB over
    on a 48K, whatever the lever:

    | lever | saves |
    |---|---:|
    | `next = true` | 265 bytes |
    | `opt = "size"` | 263 bytes |
    | both | 526 bytes |
    | `__noinline` on every static function, on top of both | 313 more |

    So no lever comes close.
  - **Speed:** the C step (the rules) costs a median of 27.6 kT an
    update and at most 44.5 kT, for rules whose asm is about half the
    size. With Sprites 2's draw (median 51.6 kT) the game runs at about
    38 updates a second on the 128K, not 50.
  - **A banked function takes at most three arguments in registers.**
    Glimmerwood 2's `steer` (5) and `cell_relight_e` (4) had to pass
    values through globals to go into bank 1. **Done (M8.1)**: stack
    arguments are supported (STDCALL/FASTCALL and Float still refused).
  - **`[compile] banks = [1]` means automatic placement into bank 1.**
    Placement is automatic whenever `banks` is set. It moved functions
    that call the Kit's drawing routines into bank 1, where bank 7 (the
    second screen) or bank 0 (the sprite data) has to be at $C000. The
    game crashed in `spr2_blit`. A way to pin a function to main memory
    under `banks = "auto"` (or a warning for Kit drawing callers) would
    help. The game now uses explicit `__bank(1)` only. **Fixed (M8.1)**:
    automatic placement keeps such functions (and those called from a
    function that pages $C000) in main memory, with the reason in the
    bank map; an explicit `__bank` function that calls a routine leaving
    another bank at $C000 is an error.
  - **No diagnostic when main-memory code reads `__bank(n)` data.** A
    `level_name[]` table of pointers to bank-1 strings, read by a
    main-memory function, printed garbage silently. **Fixed (M8.1)**: a
    warning (a pointer table or struct field outside the bank holding
    banked addresses, read outside the bank).
* *Skerry Post* in BASIC (games/skerry-bas, Kit K7, 2026-12-07): its
  compiler gaps. Numbers are in docs/kit2/PROGRESS.md, "K7 third pass".
  The BASIC game is 230 bytes larger than the C one, and its update is
  1.8 % cheaper.
  - **BASIC `x * 6` (UByte) calls the multiply helper.** Linking it
    brought in the 32-bit multiply helpers. Writing
    `(x << 2) + (x << 1)` saved 366 bytes. The C build of the same
    `target * 6` uses no multiply helper. **Done (M10b)**: shifts and
    adds in every profile.
  - **`1 << i` with a variable count calls `__zxc_shl16`** in both C and
    BASIC, even when the result is a byte. In BASIC, an 8-byte table
    saved 100 bytes. **Done (M10b)**: the runtime's `__zxc_bit8` table
    (Skerry C -96 bytes).
  - **A record argument to a Kit `PTR` parameter must be written
    `@rec` or `@a(i)`.** The error names the fix, but the compiler could
    take the address itself. **Done (M10b)**: it does; `@rec` still
    works.
  - **Minor:** `AT` and `INK` cannot be CONST names, because they parse
    as PRINT modifiers. **Done (M10b)**: the PRINT-item keywords are
    names where a keyword cannot stand, with clear errors elsewhere.


## Known gaps

* 40-bit floats, `long long`, bit-fields, VLAs, variadic functions: not in
  M1 (errors naming M6).
* Coalescing refuses classes that would mix two source variables, so a
  value assigned to a second variable (`last = i`) keeps its own home.
* 32-bit runtime helpers are not reentrant (interrupt handlers must not
  use 32-bit multiply/divide/shift).
* IX frames are limited to 128 bytes.
* The heap is not interrupt-safe (no allocation in interrupt code).
* Asm-main projects whose C code calls `exit()` pull in the start-up
  module, which needs a C `main`.
* BASIC: the zxbc fallback cannot mix in C, the Kit or project asm (zxbc
  has its own runtime); `@label` of a label no statement reaches that is
  followed by BASIC (not ASM) is an error; `@a` of a whole array is its
  first element in zxc but zxbc's array descriptor (`@a(0)` is the same
  in both).
