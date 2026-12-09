# Ferrite compilers: design

Status: **draft for review (M0)**. No compiler code exists yet; nothing here
has been implemented. Written 2026-12-06 from the current workspace
(z80-asm, zx-pack, zx-basic, zx, ferrite, ferrite-ai, games/kit) and public
documentation only (see References). Reading time: about 35 minutes;
sections 0, 4 and 7 carry the decisions that are hardest to change later.

Two compilers (Boriel ZX BASIC and C) and their shared middle and back end,
in Rust, inside Ferrite: a game written in BASIC, C, assembly or a mix of
them builds to a tape with no external toolchain, runs in the emulator, and
can be debugged at source level.

## 0. Decisions at a glance

| Topic | Decision |
|---|---|
| Shape | Two frontends -> one typed SSA IR -> optimiser -> Z80 backend -> **assembler text** -> z80-asm (one assembly with the user's asm, the Kit and the runtime) -> zx-pack. Whole-program compilation, no object files or linker. |
| Crates | `zxc` (driver, CLI, project build), `zxc-ir`, `zxc-z80`, `zxc-c`, `zxc-basic`, `zxc-rt`, `zxc-contract`, `zxc-debug`; `zx-romfp` split out of zx-basic. Pure Rust, no dependencies, `#![forbid(unsafe_code)]`, default workspace members (no LLVM). |
| Projects | `source = "main.bas"` / `"main.c"` / `"main.asm"` plus `sources = [...]` in any mix; new `[compile]`, `[basic]`, `[c]`, `[kit]` manifest sections. One build path replaces the four `include` expanders / zx-pack callers that exist today. |
| IR | SSA with block parameters; types i1/i8/i16/i32, f40 (ROM 5-byte float), ptr; aggregates only in memory; Fixed = i32 + intrinsics; BASIC strings = runtime handles. Textual form and an IR interpreter (tests, constant folding). |
| ABI | **Every function has a contract** (registers in, out, clobbered, cost). Default contract: args in A/HL, E/DE, C/BC; results A / HL / DEHL / AEDCB; only IX, IY, SP preserved. Asm routines are called through their own contracts, args placed straight into their registers. Static frames for non-recursive functions (overlaid by call graph), IX frames only for recursive/reentrant ones. |
| Contracts | Machine-readable `;@` lines inside the existing header comments; parsed by one crate used by the compilers, the binding generator, the AI's `routines`/`call_routine` and the zx-unit runner; checked statically against the code. C headers and BASIC declarations are generated from them. |
| Runtime | Our own, in Z80 asm with contracts, linked per use. Three profiles: `rom` (IM 1, ROM floats, returns to BASIC), `kit` (Game Kit IM 2, Kit printing), `bare`. Float via the ROM calculator first, an own bit-exact implementation later. |
| Optimiser | Ranked by payoff: 8-bit narrowing, static frames, contract-aware calls, cost-driven register allocation (staged: simple first, bytewise optimal later), SSA cleanups, loop idioms (DJNZ, pointer induction), alignment, inlining, Float demotion for BASIC, peephole. Each optimisation can be switched off and its payoff is measured in exact T-states by a benchmark suite run on every change. |
| Debugging | **First-class, designed in from M1.** Every IR instruction carries a source location; a `debug` build profile with exact stepping and variables, optimised builds with honest best-effort info. Our own format `build/<name>.fdbg` (line table incl. inlining, scopes, typed variables with location lists, types, unwind table, call sites), also for hand-written asm. Source view, line and conditional breakpoints, line stepping, call stack with arguments, typed locals/watches/hover, and a **source-level profiler** with exact T-states per line, function and frame. The same info serves the AI tools and the zx-unit test runner. |
| Targets | CPU and machine are target options: plain Z80 on 48K/128K now; Z80N and the Next's 8K MMU pages can be added later without redesign (section 1). |
| Testing | Unit + IR interpreter + emulator end-to-end; C differential vs gcc/clang and a generated-program fuzzer; BASIC differential vs a pinned zxbc in `target/` (dev only); own conformance tests per documented feature (Boriel's docs are AGPL, not copied). |

## 1. Goals, non-goals, Boriel compatibility

### Goals

1. **No external toolchain.** A user (or the AI designer) writes BASIC or C
   in the studio and presses Build; the result is a `.tap`/`.tzx` through
   zx-pack, exactly like an asm project today.
2. **Good code.** Fast enough for 50 fps game logic: typed BASIC and C that
   come within a small factor of hand-written asm on game kernels, measured
   (section 6). The user wants an optimising compiler that is fun to work on:
   the benchmark scoreboard is the game.
3. **One calling convention** for BASIC, C and asm, so the Game Kit and
   future libraries are called from all three, with arguments placed
   directly in the registers each routine's contract names.
4. **Boriel-compatible BASIC** (below) and **standard C99 semantics** with
   `int` = 16 bits.
5. **Source-level debugging and profiling** of C, BASIC and hand-written
   asm in Ferrite's debugger, as a first-class goal (section 7): it shapes
   the IR, code generation and the debug-info format from the first
   milestone. Diagnostics as `file:line:col` everywhere (studio, AI tools,
   CLI); deterministic output (same input, same bytes: needed for live
   reload, tests and baselines).
6. Usable by the AI designer through the same tools it already has.
7. Pure Rust with no dependencies like z80-asm and zx-pack, so the
   compilers also run in the web port if wanted.

### Non-goals

* C++, full C11/C17, K&R C, `long long` (first versions), VLAs, complex.
* Separate compilation, object files, a linker: programs fit in 64K, so the
  compiler sees the whole program.
* Binary or ABI compatibility with zxbc's output or runtime internals: same
  observable behaviour, not the same bytes, addresses or timing. Inline asm
  that calls zxbc runtime labels (`__PRINT...`-style internals) is not
  supported; asm that follows the documented conventions is.
* Other machines (MSX, CPC), Boriel features its docs mark as proprietary
  (`--cow-strings`, `--bool-short-circuit`).
* Replacing `zx-basic` (typed-in Sinclair BASIC run natively on the host
  via LLVM): different job, it stays.

### Future work: ZX Spectrum Next, kept additive

Next support is deferred (a big project; NextZXOS/ROM licensing is
unverified). Nothing below is designed in detail; the point is that adding
it later needs no redesign:

* **CPU is a target option** (`cpu = "z80"` now). `z80n` later adds
  instruction-selection and peephole patterns (`MUL D,E`, `ADD HL/DE/BC,A`,
  `LDIX`/`LDDX`/`LDPIRX`, `NEXTREG`, `PIXELAD`/`PIXELDN`, `SWAPNIB`,
  `PUSH nn`, ...) and their rows in the cost table, which is keyed by CPU.
  z80-asm would need the opcodes (Boriel's `--zxnext` maps to this option).
* **Memory placement is abstract**: the layout pass assigns sections to
  *pages* described by size and mapping window (16K banks at $C000 through
  port $7FFD on the 128K; 8K MMU pages anywhere, 2 MB, through NEXTREG on the
  Next). Pointers stay 16-bit; far calls and banked data go through a
  trampoline and an API parameterised by the paging mechanism.
* **Machine facts come from a target table** (screen and attribute
  addresses, paging port, ROM entry points, system variables, interrupt
  setup), not literals spread through the runtime; contracts and bindings
  carry no 48K/128K assumptions. Where that costs nothing it is done from
  M1.

### What "Boriel-compatible" means in practice

* **Source compatibility** with the dialect at
  <https://zxbasic.readthedocs.io/en/latest/>, milestone by milestone
  (table). A program inside the supported subset compiles unchanged.
* **Same observable results** as zxbc for conformance programs: final
  screen (6912 bytes), border, values of named variables, PRINT output.
  Checked by differential tests against a pinned zxbc (proposed: 1.18.7,
  the latest PyPI release, 2026-02-10; see open questions).
* **Inline ASM** works when it uses documented conventions: `FASTCALL`
  registers (first argument in A / HL / DEHL / C,DE,HL for Float),
  `STDCALL` stack layout, `ASM ... END ASM` with `; IN`/`; OUT`/`; RETURN`
  annotations, `_name` symbols for globals (observed in zxbc's `-f asm`
  output). zxbasm-only syntax (`PROC`/`LOCAL`/`ENDP`, `#include` inside
  asm) is rewritten by an adapter in the frontend; anything else is a clear
  error.
* Command-line options of zxbc that change semantics map to manifest keys:
  `--array-base`, `--string-base`, `--sinclair`, `--ignore-case`,
  `--explicit`, `--strict`, `--heap-size`, `--org`, `--debug-array`,
  `--debug-memory`, `--enable-break`, `-D`.

| Level | Contents | Milestone |
|---|---|---|
| B1 core | Byte/UByte/Integer/UInteger/Long/ULong, String; DIM (scalars, arrays, initialisers `=> {..}`, `AT`), CONST; all operators incl. `bAND bOR bXOR bNOT SHL SHR MOD`; IF/ELSEIF/ELSE, FOR/STEP/NEXT, WHILE/WEND, DO/LOOP WHILE/UNTIL, EXIT/CONTINUE, GOTO/GOSUB/RETURN, labels and line numbers; SUB/FUNCTION with ByVal/ByRef, recursion, FASTCALL/STDCALL; `@` address-of; PEEK/POKE/IN/OUT; inline ASM; preprocessor `#include` (`"..."` and `<...>`), `#include once`, `#define` (with parameters), `#ifdef/#ifndef/#if/#else/#endif`, `#pragma` (bases, case, explicit/strict); PRINT (AT, TAB, `;` `,` `'`, INK/PAPER/BRIGHT/FLASH/INVERSE/OVER, embedded colour codes, integers, strings), CLS, BORDER, PAUSE, BEEP, INKEY, CHR/CODE/LEN/STR/slicing, RANDOMIZE/RND, END/STOP | M2 |
| B2 full | Float (ROM format) and Fixed 16.16, SIN..SQR/VAL/INT/ABS/SGN/PI, PLOT/DRAW (lines, arcs)/CIRCLE/POINT/ATTR/SCREEN, DATA/READ/RESTORE, ON GOTO/GOSUB, TYPE records, DIM DYNAMIC/REDIM/ERASE, LBOUND/UBOUND, CAST, LOAD/SAVE/VERIFY (CODE, SCREEN$), INPUT and the documented library includes (`keys.bas`, `string.bas`, `print42`/`print64`, `hex`, `attr`, `point`, `screen`, `pos`/`csrlin`) as our own implementations, `--sinclair` mode, BOLD/ITALIC | M6 |
| B3 2.0 | MODULE/USE/FROM..USE, `--arch zx128k --split-modules`, `--bank-layout`, ANDALSO/ORELSE, CONSTRUCTOR | M8 (after a zxbc 2.0 release exists to test against) |

**Unsupported features are errors, never silent.** Each carries the feature
name, the milestone that adds it and the fallback; `zxc check --compat`
lists all of them at once (not just the first):

```
main.bas:12:1: error[B0107]: MODULE is not supported yet (planned: M8, 128K banking)
   12 | MODULE tiles
      | ^^^^^^
  note: to build this program with an installed zxbc instead, set fallback = "zxbc" in [basic]
```

**The zxbc fallback** is opt-in per project (`[basic] fallback = "zxbc"`,
path to the user's own zxbc). It builds the **whole program** with zxbc
(`-f bin -S <org>`, plus `-M` map and `-d` debug file) when our frontend
reports only "unsupported" errors (never on user errors), and zx-pack
packages the binary as a block. The build report says so and why. A fallback
build cannot mix in our C code or our Kit bindings (zxbc has its own
runtime and ABI); Ferrite's debugger can still read zxbc's `.dbg` file
(section 7). zxbc is AGPL-3.0: it runs as a separate program, is never
bundled, never a runtime dependency of Ferrite.

**Clean room.** The BASIC frontend and runtime are designed from Boriel's
public documentation and from zxbc's observable behaviour (its output
programs run in the emulator, `-f asm` listings, memory maps). Nobody
working on zxc reads zxbc's compiler sources (`src/`). Each semantic rule
that the docs leave open (type promotion is one: the operators and CAST
pages do not give the rules) is settled by an oracle experiment that
becomes a named test, so the origin of every rule is recorded.

## 2. Crates, pipeline and integration

### Pipeline

```
 .bas --zxc-basic: preprocess, parse, check, lower --+
 .c   --zxc-c:     preprocess, parse, check, lower --+--> zxc-ir (SSA) --> passes --> zxc-z80 --> asm text --+
 contracts of .asm routines --zxc-contract ---------+    isel, regalloc, frames, layout, peephole          |
 .asm (project, kit/) with include expansion -------------------------------------------------------------+--> z80-asm (one assembly)
 runtime modules actually used (zxc-rt) ------------------------------------------------------------------+      | chunks, symbols, listing
                                                                                                                  v
                                                          .fdbg (lines, variables, unwind) <-- listing      zx-pack: blocks, ZX0, turbo, loader
```

### Crates

| Crate | Contents | Depends on |
|---|---|---|
| `zxc` | Driver: project build (manifest, include expansion, generating bindings, layout, calling the frontends, backend, z80-asm, zx-pack), diagnostics, debug info, the `zxc` CLI binary | everything below, z80-asm, zx-pack; `zx` behind a `run` feature |
| `zxc-ir` | IR types, builder, verifier, text format (parse/print), interpreter, optimisation passes, call graph | - |
| `zxc-z80` | Backend: instruction selection, register allocation, frames, static-frame overlay, peephole, branch relaxation, asm emission, the exact cost table (T-states, bytes) | zxc-ir |
| `zxc-c` | C preprocessor, parser, type checker, lowering | zxc-ir |
| `zxc-basic` | Boriel preprocessor, parser, type checker, lowering, inline-asm adapter | zxc-ir, zx-romfp |
| `zxc-rt` | Runtime library: Z80 asm modules with contracts, C headers, BASIC include files, embedded with `include_str!`; module dependency table | zxc-contract |
| `zxc-contract` | Contract parser and checker, binding generators (C header, BASIC declarations) | - |
| `zxc-debug` | The debug-info model and the `.fdbg` reader/writer, queries (address -> line, line -> breakpoint addresses, variable location at a PC, unwinding), the source-expression evaluator for watches and conditions, typed value formatting; importer for zxbc's `.dbg`. Small so that readers (ferrite, ferrite-ai, zx-unit) do not depend on the compilers | zx-romfp |
| `zx-romfp` | `zx-basic/src/romfp.rs` moved out unchanged (it needs only the 48K ROM image, not LLVM); zx-basic re-exports it | - |

Names are a proposal (open question 6).

### What is reused

| Existing | Used for |
|---|---|
| `z80-asm` | Assembles everything in one pass set: generated code, runtime, Kit, user asm. Its listing (line -> address) gives the line map; its symbol table gives variable addresses. No changes needed until 128K banking (M8 needs pages/banks in its output). |
| `zx-pack` | Tapes, loader, ZX0, turbo, report. Needed changes: split `build` into assemble + package (`package(&Manifest, &Assembly, read)`), parse the new manifest keys, 128K bank blocks in M8. The driver passes the layout's CLEAR so the BASIC stack sits below the heap. |
| `zx-basic` | `romfp` (bit-exact ROM float): constant folding of Float expressions, literals via DEC-TO-FP exactly as the ROM stores them, compile-time STR$ via PRINT-FP, the oracle for our own Float routines, and the debugger's Float formatting. Its parser is not reusable (tokenised Sinclair BASIC with ROM rules, not Boriel's text dialect); its screen/gfx ports and the "compare against the ROM in the emulator" test method are models for the PRINT/PLOT runtime tests. |
| `zx` | Headless test harness: load the image, set PC/SP, run to a sentinel, read T-states, memory, screen; profiler (T-states per address) for per-line costs and PGO; debugger core (breakpoints, step over/out, `run_to`). |
| `ferrite` | Project tab, live reload (`project::patches`), symbol tables, debugger UI, assembler window (becomes a code editor with BASIC/C modes). |
| `ferrite-games` | Kit sources and the timing harness (`time_call`) for Kit binding tests. |
| `ferrite-ai` | `build`/`assemble`/`run_build`, `routines`, `call_routine`, `debug_run` gain language support (below). |
| `zx-unit` (being built now) | The unit test runner (`tests/*.toml`: call a routine, check registers, memory, screen, T-states) and the `call` machinery behind `call_routine`. `Program::from_image` already anticipates compiler output; it gains the `.fdbg` (functions and variables by name, failures at source lines) and contracts (arguments by name). Its `routines` comment extraction is where the `;@` parser plugs in. |

Today `include "file"` expansion and the zx-pack call are implemented four
times (`ferrite/src/project.rs`, `ferrite-ai/src/tools/build.rs`,
`ferrite-games/src/project.rs`, and zx-unit's project build). The
driver's `zxc::Project::build()` becomes the one build path they all call
(M1), with the same `Origin` line map they use now; its output carries the
assembly, the tapes and the debug info.

### Emit text, not an in-memory form

**Decision: the backend emits Ferrite assembler text** (z80-asm syntax), and
keeps its own machine IR internally for exact sizes and timings.

* Mixed-language programs need no linker: generated code, runtime modules,
  the Kit and user asm are assembled together, so symbols resolve across
  languages for free.
* The listing maps every generated line to an address: the line table falls
  out without changing z80-asm.
* Users and the AI can read `build/<name>.asm` (with source lines as
  comments and per-line T-states), which is both the best debugging aid for
  the compiler and a teaching tool.
* Cost: formatting and re-parsing a few thousand lines, milliseconds. If it
  ever matters, z80-asm can grow an API taking parsed statements.
* The backend still computes every instruction's size itself (all Z80
  sizes are known from the mnemonic), so it chooses JR vs JP and never
  relies on assembler relaxation (z80-asm has none: an out-of-range JR is an
  error, which would be an internal compiler error with a test).

Symbols: C and BASIC globals and functions are `_name` (Boriel's
convention, and it keeps C names like `a` or `hl` clear of z80-asm's
reserved register names), so asm calls C with `call _update`. Runtime
symbols start with `__zxc_`. Asm routines keep their own names.

### Manifest and mixed-language projects

```toml
name    = "dodge"
model   = "48k"
source  = "main.bas"                # .asm | .bas | .c: where the program starts
sources = ["enemies.c", "fx.asm"]   # new: more files, any language
kit     = true                      # new: link the Game Kit, generate its bindings

[compile]                           # new; every key optional
opt     = "balanced"                # speed | size | balanced | debug
runtime = "kit"                     # rom | kit | bare (default: kit if kit = true, else rom)
float   = "rom"                     # rom | own (own: M6)
org     = 0x8000
heap    = 4768                      # bytes for strings / dynamic arrays (0 = none)
checks  = false                     # bounds, heap and BREAK checks (zxbc's --debug-* / --enable-break)

[basic]
array_base  = 0
string_base = 0
ignore_case = false
explicit    = false
fallback    = "none"                # "zxbc": whole program through an installed zxbc if ours cannot
zxbc        = ""                    # path, for fallback only

[c]
signed_char = false

[kit]                               # M4: the Kit's folder, modules and ;@ config values
path     = "kit"                    # default
modules  = ["core", "sprites"]      # plus what they use; default: every module
im2_page = 0xBE                     # any ;@ config of a selected module (any case)
strip    = true                     # M3: leave out routines nothing references (default false)
inline   = false                    # M3: never paste ;@ inline routines in (default true)
```

(M4 implements `kit`, `[kit]`, `heap` and `checks`; `runtime` follows from
the main's language and `kit`, the other new keys come with M2 and M6.)

* `source = "main.asm"` keeps working exactly as today. C and BASIC files
  in `sources` of an asm project are compiled as libraries: their functions
  are callable from asm through generated contracts, and asm calls
  `__zxc_init` (zero globals, set up the heap) once at start. This lets an
  existing Kit game move its logic to C one routine at a time.
* With a BASIC or C main, the runtime's start-up code is the entry.
* Bindings are generated into `build/include/` on every build (`kit.h`,
  `kit.bas`, and `asm.h`/`asm.bas` for the project's own asm routines);
  sources include them. Unknown manifest keys stay errors.

### Studio, AI tools, CLI

* **Studio**: the Project tab builds any language (same Build, Build & Run,
  live reload). The assembler window becomes a code editor with BASIC and C
  highlighting; errors click through to `file:line`. "Show assembly" shows
  the generated code of the function at the cursor, source lines
  interleaved, T-states per line. New-project templates: asm, BASIC, C,
  each with or without the Kit. **Live reload**: recompile on save; globals
  are laid out before code and functions in a stable order, so a code edit
  rarely moves data; if the data layout changed the game is rebuilt and
  restarted instead of patched (said in the status line).
* **AI tools** (coordinated with the builder currently changing
  ferrite-ai; nothing is changed there now):

| Tool | Change |
|---|---|
| `new_project` | `language: asm \| basic \| c` |
| `assemble`, `build`, `run_build` | go through the driver; errors `file:line:col` in any language |
| `compile` (new, read-only) | diagnostics; generated asm of a function or line range with source lines and T-states; code/data size; the function's contract |
| `routines` | also lists compiled functions with their contracts; parses `;@` contracts and reports contract errors and checker findings |
| `call_routine` | `args` by name when the routine has a contract (asm or compiled): values placed per contract, outputs decoded by type |
| `debug_run`, `step`, memory tools, `frame_budget` | source level: `file:line` breakpoints and conditions, line stepping, variables by name, per-line costs (section 7) |

* **CLI** (`zxc`, from crate `zxc`): `zxc build [dir]`,
  `zxc compile f.c --emit ir|asm|bin|tap`, `zxc check --compat f.bas`,
  `zxc run f.bas --frames N --screenshot out.png` (headless `zx`),
  `zxc bench [--ablate]`, `zxc bindings kit/*.asm`,
  `zxc contracts --check kit/`.

## 3. The IR

### Level and form

* **Mid-level, typed, SSA with block parameters** (no phi nodes), one
  function = CFG of basic blocks. SSA makes constant propagation, DCE, CSE,
  range and known-bits analysis (the basis of 8-bit narrowing) simple and
  cheap. Frontends emit memory slots for locals; `mem2reg` builds SSA for
  every local whose address is not taken.
* **Below the IR**, the backend has a Z80 machine IR: real Z80 instructions
  over virtual 8- and 16-bit registers plus the flags, so compares stay in
  flags and branch on them directly.
* **Text format** (parse and print) for pass tests, and an **interpreter**
  that runs IR with exactly the target semantics (16-bit int, wrapping, ROM
  floats through romfp). Used for constant folding, for checking each pass
  (interpret before/after on random inputs) and to localise miscompiles
  (frontend vs optimiser vs backend).

### Types

| IR type | Size | Used for |
|---|---|---|
| `i1` | flag | comparisons; materialised as 0/1 in A only when stored or passed |
| `i8`, `i16`, `i32` | 1, 2, 4 | all integers; signedness is on operations (`sdiv`/`udiv`, `slt`/`ult`, `sext`/`zext`), as in LLVM |
| `f40` | 5 | Float: the ROM's 5-byte format (`[exp, m1..m4]`, small-integer form included). Ops `fadd fsub fmul fdiv fneg fcmp`, conversions, intrinsics (`sin`, `sqr`, ...) |
| `ptr` | 2 | data and code addresses; `ptradd p, n` keeps the base object visible for alias analysis and address folding (`ld a,(table+3)`) |
| memory types | - | arrays, structs, records: layouts computed by the frontend; never IR values, only memory (loads/stores at base + offset, `memcpy`/`memset` intrinsics) |

**Fixed 16.16** is `i32` (add, sub, compare, negate are plain i32 ops)
with `fix.mul`, `fix.div` and conversion intrinsics, so folding and strength
reduction still see them. **BASIC strings** are `ptr` handles managed by
runtime calls (`str.concat`, `str.slice`, `str.assign`, `str.free`, ...),
declared with contracts like any routine.

### Memory model

* Flat 16-bit address space; 128K banking appears as placement attributes
  and far calls (M8), not in pointers. As built (M8 decisions): a
  function's bank is `attrs.section = "bankN"` (C `__bank(n)`, BASIC
  `#pragma zxc_bank`), a variable's is `Module::data_banks`; the driver's
  banking pass (`zxc::banking`) does the rest after code generation.
* **Globals**: name, size, alignment, section (`fast`, `draw`, `cold`,
  `contended`, later `bank n`), initial bytes, flags (const, volatile,
  address-taken). Initialised data is simply part of the loaded image
  (tapes load RAM: no copy loop); zeroed data is cleared at start.
* **Frame slots** per function; whether they become static or stack slots is
  decided later by the backend from the call graph (section 4).
* **Aliasing**: distinct objects never alias; non-address-taken locals are
  SSA values; loads and stores through pointers may alias any address-taken
  object. **No type-based aliasing** (game code type-puns constantly).
* **Volatile**: C `volatile`; BASIC PEEK/POKE and variables named in an asm
  block's `; OUT` annotation; port I/O and `halt`/`di`/`ei` are ordered
  operations.
* **Integer overflow wraps** in both languages (C signed overflow is
  defined as wrapping: no UB-driven surprises in game code). Division by
  zero returns a defined value without trapping (C) or as zxbc does
  (BASIC, settled by oracle test).

### How the two languages map onto it

| Concept | C | BASIC (Boriel) | IR |
|---|---|---|---|
| integers | `char` u8 (unsigned by default), `short`/`int` i16, `long` i32, `_Bool` | Byte, UByte, Integer, UInteger, Long, ULong | `i8` `i16` `i32` + signed/unsigned ops |
| truth values | comparisons give `int` 0/1 | comparisons and logic give UByte 0/1 | `i1`, `zext` when stored |
| fixed point | - (library type later if wanted) | Fixed 16.16 | `i32` + `fix.*` |
| floating point | none at first (open question 4) | Float (ROM 5-byte), the default type of undeclared variables | `f40` |
| strings | `char *`, NUL-terminated | heap strings up to 65535 chars | `ptr` / `ptr` handle + `str.*` calls |
| arrays | `T[n]`, row-major, base 0 | row-major, base 0 or 1, bounds `lo TO hi`; descriptor when passed ByRef or DYNAMIC | memory + index arithmetic lowered by the frontend (bounds checks when `checks`) |
| records | `struct`/`union` (bitfields later) | `TYPE ... END TYPE`, always ByRef | memory layout + `ptradd` |
| references | pointers, function pointers | `@x`, ByRef parameters | `ptr` |
| locals | `auto` | DIM in SUB/FUNCTION | SSA values or frame slots |
| control | if/while/for/do/switch/goto | IF/FOR/WHILE/DO/EXIT/CONTINUE/GOTO/ON GOTO | CFG; `switch` -> jump table or compare tree by cost |
| subroutines | functions | SUB/FUNCTION; GOSUB/RETURN in the main program | `call`; GOSUB becomes a real CALL/RET inside the main body (main-level variables are globals, so nothing SSA crosses it) |

### Debug information in the IR

Designed in from M1 so it never has to be retrofitted:

* Every IR instruction carries a **source location** (file, line, column),
  a **scope** (function, lexical block) and, after inlining, an
  **inlined-at** chain. Frontends attach them; every pass must keep or
  merge them by fixed rules (a moved instruction keeps its line only if it
  stays in the same statement; merged instructions get the common
  location or "line 0" meaning "compiler-generated").
* **Variable tracking**: `dbg.declare var, slot` (a variable lives in
  memory) and `dbg.value var, %v` (from here on the variable's value is
  this SSA value or constant) intrinsics, which `mem2reg`, narrowing,
  constant propagation and the register allocator update, so locations can
  be followed down to registers and bytes.
* **Statement markers**: in `debug` builds each source statement starts with
  a `stmt` marker that is a code-motion barrier and a point where every
  variable is in its home location (section 7).
* A **debugify** test mode (as in LLVM): attach synthetic locations and
  variables to every instruction, run each pass, and fail on any location
  dropped or made invalid.

### Example: what narrowing does

```
; C: uint8_t x, dx;  x = x + dx;   (C promotes both to int)
before:  %a = zext i8 %x to i16
         %b = zext i8 %dx to i16
         %s = add i16 %a, %b
         %r = trunc i16 %s to i8
after:   %r = add i8 %x, %dx            ; only the low 8 bits are demanded
```

On the Z80 that is `add a,e` (4 T) instead of
`ld l,a / ld h,0 / ld d,0 / add hl,de / ld a,l` (33 T).

## 4. Calling convention and ABI

### Every function has a contract

A **contract** says where each input is (register, flag, static slot or
stack), where each output is, which registers are clobbered (everything else
is preserved), and what it costs. Asm routines **declare** theirs in their
header comment. Compiled functions **have one computed** by the backend
(bottom-up over the call graph: the registers the body and its callees
really change). At each direct call the compiler uses the callee's actual
contract: arguments are computed straight into the callee's input registers,
and the caller saves only what is live and clobbered.

The **default ABI** below is simply the contract used when the callee's
real one cannot be relied on: calls through function pointers, compiled
functions referenced from hand-written asm (their entry must stay stable
while the body changes), runtime entry points, and asm routines without a
contract (with a warning).

### Default ABI

| | slot 1 | slot 2 | slot 3 | more |
|---|---|---|---|---|
| 8-bit argument | A | E | C | static slot or stack |
| 16-bit argument / pointer / string handle | HL | DE | BC | static slot or stack |
| 32-bit / Fixed (low word in the first pair) | DEHL (slots 1+2) or BCDE (slots 2+3) | | | |
| Float | AEDCB (all three slots: the order the ROM's STK-STORE takes and STK-FETCH returns) | | | |

| Result | Where |
|---|---|
| 8-bit | A |
| bool | A = 0/1 **and** the Z flag set iff false, so callers branch on the flag (`call f / jr z,...`) without `or a` |
| 16-bit, pointer, string | HL |
| 32-bit, Fixed (HL fraction, DE integer part) | DEHL |
| Float | AEDCB |
| record (BASIC returns records by value) | caller passes a destination pointer as a hidden first argument |

* **Preserved**: IX, IY, SP, I, the interrupt mode and state. **Clobbered**:
  AF, BC, DE, HL and all shadow registers. Callee-saved registers are
  expensive on the Z80 (PUSH+POP = 21 T per pair) and the register file is
  tiny; with contracts the caller learns what a callee really clobbers, so
  the blanket rule costs little.
* Slots are taken left to right by argument; the rule is short enough for
  people writing asm: "first argument in A or HL, second in E or DE, third
  in C or BC". 32-bit values use DEHL like Boriel's FASTCALL and z88dk's
  fastcall.
* **More arguments**: for non-reentrant callees the caller stores them
  directly into the callee's static parameter slots (`ld (slot),a`, 13 T);
  for reentrant callees they are pushed right to left as words (an 8-bit
  value in the low byte) and the caller pops. (Varargs: see "M6
  decisions".)
* Compared with SDCC's `__sdcccall(1)` (first argument A or HL, second L or
  DE, 16-bit results in DE, from its manual): same idea, but HL is kept for
  16-bit results because Kit routines and most hand-written Z80 code return
  addresses in HL.

### Frames: static where possible

| Access | static slot | IX frame |
|---|---|---|
| load / store 8-bit | `ld a,(nn)` 13 T, 3 bytes | `ld a,(ix+d)` 19 T, 3 bytes |
| load / store 16-bit | `ld hl,(nn)` 16 T, 3 bytes | `ld l,(ix+d) / ld h,(ix+d+1)` 38 T, 6 bytes |
| entry + exit | nothing | `push ix / ld ix,-n / add ix,sp / ld sp,ix` and `ld sp,ix / pop ix`: 78 T, 14 bytes |

* **Static frames** for every function that is not in a call-graph cycle
  and not reachable from two contexts (main and interrupt). Most game code
  qualifies; so do most BASIC SUBs (Boriel supports recursion, so the
  analysis is needed rather than assumed).
* **Overlay**: functions that can never be active at the same time share
  frame memory (call-graph colouring), so static frames cost little RAM.
* **Stack frames** (IX as frame pointer, or SP-relative for tiny frames) for
  recursive functions, functions in cycles through function pointers
  (indirect calls are resolved conservatively to all address-taken
  functions of a matching type), and BASIC functions whose inline ASM reads
  parameters through `(ix+n)` (Boriel's STDCALL layout, below).
* **Callbacks from asm** (a C function used as a Kit hook, or called by an
  asm routine that was itself called from C) get a non-overlaid static frame.
  With `checks = true` every static-frame function has a re-entry guard that
  stops with a report instead of corrupting memory.

### Interrupts, reentrancy, IY

* **Kit profile**: the Kit's IM 2 ISR saves every register and calls
  `isr_hook`. A compiled handler is registered with the Kit binding and
  marked as an interrupt root (`__interrupt` in C, `#pragma zxc isr name`
  in BASIC); everything reachable from it is "interrupt context".
* **Bare profile**: the compiler emits a full ISR for an `__interrupt`
  function (saves exactly the registers it uses, `EI`, `RETI`) and the
  runtime installs an IM 2 table like the Kit's.
* A function reachable from both contexts is **cloned** (one copy per
  context) rather than made reentrant, keeping static frames. The string
  heap and the ROM float calculator are not interrupt-safe: using them in
  interrupt context is a compile error.
* **IY**: in the `rom` profile IY must hold `$5C3A` whenever interrupts are
  on (the ROM's IM 1 handler uses it) and whenever ROM routines run, so it
  is **reserved**. In `kit` and `bare` it is callee-saved and allocatable
  (a second `(IY+d)` pointer for struct-heavy loops); the ROM float wrapper
  sets IY around ROM calls.
* **Returning to BASIC** (`rom` profile): start-up saves SP, IY and HL' and
  restores them, IM 1 and EI at exit, as the z80-asm README requires.

### Boriel FASTCALL / STDCALL and asm calling compiled code

* A BASIC function declared `FASTCALL` receives its first argument as
  Boriel documents it (A, HL, DEHL, or C/DE/HL for Float) and returns in
  A / HL / DEHL / CDEHL. One declared `STDCALL`, or with no modifier but
  containing an ASM block, gets Boriel's STDCALL layout (arguments pushed in
  reverse order, 8-bit values in the high byte, cleaned up by the callee;
  the exact frame layout taken from zxbc's `-f asm` output). These are the
  only places Boriel's conventions are visible, so only they pay for them.
* Any BASIC function referenced from asm gets a Boriel-convention entry
  `_name` (a small thunk that unpacks the stack arguments and jumps to the
  fast body), so existing asm that calls BASIC keeps working.
* C functions referenced from asm keep the default ABI at `_name`, and the
  generated `build/include/asm.*` and the asm listing carry their contract
  as a `;@` header.

### The machine-readable contract

Today's headers are prose ("A = slot, B = x ... Clobbers AF") and the AI
designer is being taught to write them. The proposal adds **`;@` lines**
inside the same comment block: prose stays for people, the `;@` lines are
for the compilers, the binding generator, the `routines` tool and zx-unit
(whose `routines` module already extracts these comment blocks; with
contracts its tests and `call_routine` can pass arguments by name).

```
;@ name(LOC=param:type, ...) -> LOC=out:type, ...     signature (one per routine; several per block are fine)
;@   clobbers AF AF' D HL      changed and not outputs: A..L F, AF BC DE HL, IX IY IXH IXL IYH IYL, AF' BC' DE' HL', alt, all
;@   cost 386                  T-states, uncontended: terms N | A..B | ~N, each optionally "per ITEM", joined by +
;@   cost 120 + 40 per pixel + 11 per byte
;@   stack 4                   most bytes pushed below the return address (callees included)
;@   stack 6+ | stack ?        at least 6 / unknown: it calls a hook or callback of unknown depth
;@   di | ei                   leaves interrupts off / may turn them on
;@   pure                      writes no memory; the result depends only on the inputs (may be CSE'd or hoisted)
;@   noreturn
;@   pages none                never pages $C000-$FFFF nor uses memory there: banked code may call it (M10b)
;@   sp guarded GX_GUARD       SP points into data with interrupts on, deliberately: the routine keeps at least
;@                             N bytes (a number or config) below SP inside memory it will still overwrite,
;@                             so an interrupt's pushes there are harmless (PUSH fills; the checker allows it)
;@   requires kit_init called  precondition, free text (shown to people and the AI)
;@ var frames:u16 volatile     a data label exported as a variable
;@ var spr_tab:sprite[SPR_SLOTS]  ... of a record or array type
;@ const SPR_SLOTS             an EQU exported as a constant
;@ const FT_ON 1               ... with its value written down (checked against the EQU)
```

Declarations for the Kit's modules, records and self-modifying code (M4):

```
;@ module sprites uses core bg util     this file is Kit module "sprites", needing those
;@ config SPR_SLOTS 8                   an EQU a game may set in [kit] (spr_slots = 12); default 8
;@ config GLYPHS                        ... no default: defined only when set
;@ reserve SPR_TAB 32*SPR_SLOTS page fast    memory the layout places: SIZE (an expression of
;@                                           EQUs and configs), page | align N, fast | draw | contended | any
;@ struct sprite SPR_SIZE               a record (size optional: the end of the last field)
;@   field flags:u8 @S_FLAGS            a field at an offset (an EQU or number; default: after the last)
;@   field gfx:ptr<u8>
;@   field user:u8[16]                  arrays: T[N], N a number, an EQU or a config
;@   field next:ptr<sprite>             records may point at records
;@ callback task_fn(A=elapsed:u8)       a routine shape the Kit calls (a signature and its attributes,
;@   clobbers all                        like a contract); fields and arguments of type fn<task_fn>
;@ patch bg_lines.cc -> fwd_copy bwd_copy   a CALL/JP whose target the code writes: the targets it
;@ patch fr_tasks.call -> task_fn            may have, or any routine of a callback's shape
```

* Types gain `fn<CALLBACK>`, record names and `T[N]` (fields and
  variables only). `.label` sites belong to the last global label.
* A callback whose shape is the default ABI's (arguments where a C
  function takes them, result in A/HL/DEHL, `clobbers all`) becomes a C
  function-pointer typedef, so a C function can be stored where the Kit
  expects one; other shapes are `void *` (asm routines only).

* LOC: `A B C D E H L IXH IXL IYH IYL`, `BC DE HL IX IY`, `DEHL BCDE`
  (32-bit), `AEDCB` (Float), `stack` (pushed right to left, caller pops),
  and for bool outputs a flag condition `Z NZ C NC PE PO P M`.
* Types: `u8 i8 u16 i16 u32 i32 bool char ptr ptr<T> fixed float fn`.
* Every register that is neither an output nor listed in `clobbers` is
  preserved, **including F**: a routine that changes flags must say so.

A real Kit routine, today (`games/kit/screen.asm`) and with its contract:

```
; ---------------------------------------------------------------------
; print_glyph: draw glyph A at cell B = column, C = row with attribute
; E. Out: B, C, E kept. Clobbers AF, D, HL.  (279 T)
; ---------------------------------------------------------------------

; ---------------------------------------------------------------------
; print_glyph: draw glyph A at cell B = column, C = row with attribute
; E. B, C, E are kept.
;@ print_glyph(A=glyph:u8, B=col:u8, C=row:u8, E=attr:u8)
;@   clobbers AF AF' D HL
;@   cost 386
; ---------------------------------------------------------------------
```

Writing it down exposed two drifts the **contract checker** is meant to
catch: the routine's two `EX AF,AF'` leave AF' changed, which the header's
clobber list omits (the Kit README's table does list AF'); and the header
says 279 T where the README table says 386 T. The checker is a static
analysis over the assembled code: from the entry, follow control flow,
track PUSH/POP pairs and registers written, follow calls through the
callees' contracts, and report any register changed but not declared.
Computed jumps and self-modifying code make it say "not checkable" rather
than guess. Costs are measured with the Kit's `time_call` harness or
`call_routine` and written back by `zxc contracts --measure`.

More shapes from the Kit:

```
;@ spr_set(A=slot:u8, B=x:u8, C=y:u8, HL=frame:ptr, D=and_mask:u8, E=or_mask:u8) -> IX=slot_ptr:ptr
;@   clobbers AF
;@   cost 225..312
;@ any_key() -> NZ=pressed:bool
;@   clobbers AF
;@ bcd_cmp(HL=a:ptr, DE=b:ptr, B=bytes:u8) -> C=less:bool, Z=equal:bool
;@   clobbers AF BC DE HL
;@ rand() -> A=value:u8, HL=seed:u16
;@   clobbers F
;@   cost 102
```

(These are the converted Kit's contracts, M1: the checker and the
measurements corrected the drafts here, e.g. `any_key` only changes AF and
`bcd_cmp` also changes C. An output `C` is the carry flag for a `bool` and
register C for any other type.)

### Binding generation

From the contracts the driver writes, on every build:

```c
/* build/include/kit.h - generated from kit/*.asm, do not edit */
/* kit/screen.asm:62  print_glyph: draw glyph A at cell B = column, C = row with attribute E. */
void kit_print_glyph(uint8_t glyph, uint8_t col, uint8_t row, uint8_t attr)
    __contract("print_glyph(A=glyph:u8, B=col:u8, C=row:u8, E=attr:u8) clobbers AF AF' D HL cost 386");
bool kit_any_key(void) __contract("any_key() -> NZ=pressed:bool clobbers AF BC DE HL");
extern volatile uint16_t kit_frames;    /* frames = KIT_VARS+0 */
#define KIT_SPR_SLOTS 8
```

```basic
' build/include/kit.bas - generated, do not edit
DECLARE SUB kit_print_glyph(glyph AS UByte, col AS UByte, row AS UByte, attr AS UByte) _
    CONTRACT "print_glyph(A=glyph:u8, B=col:u8, C=row:u8, E=attr:u8) clobbers AF AF' D HL cost 386"
DECLARE EXTERN kit_frames AS UInteger AT "frames"
```

A call `kit_print_glyph(65, x, 3, $47)` with `x` a static UByte compiles to
`ld a,(_x) / ld b,a / ld c,3 / ld e,$47 / ld a,65 / call print_glyph`, with
no saves if the caller holds nothing in AF, AF', D or HL.

* `__contract(...)` (C) and `DECLARE ... CONTRACT` / `DECLARE EXTERN`
  (BASIC) are Ferrite extensions, used by generated files; zxbc does not
  accept them. For fallback builds the generator can also write
  `kit_zxbc.bas` with ordinary FASTCALL wrapper SUBs (slower, portable).
* Bindings get a `kit_` prefix (except names already starting `kit_`):
  Kit names such as `rand`, `memset`, `cls` would otherwise collide with the
  C library. The project's own asm routines keep their names.
* The first output is the return value; further outputs are optional
  pointer parameters the compiler fills from the registers after the call.
* The Kit's configuration EQUs (`KIT_VARS`, `IM2_PAGE`, `SPR_SLOTS`, ...)
  are generated by the driver from `[kit]` for C and BASIC mains.
* **Extending the Kit afterwards**: add C-friendly entry points where the
  current register shapes are awkward (e.g. `spr_move(slot, x, y)`), and
  once the compiler is good, write some new Kit code in C as a dogfood test.

## 5. Runtime library

All our own, Z80 asm with contracts (plus C and BASIC headers), in
`zxc-rt`; only the modules a program uses are assembled (dependency table).

### Profiles

| Profile | Interrupts | Printing | Float | IY | Exit | Default when |
|---|---|---|---|---|---|---|
| `rom` | IM 1 (ROM handler keeps FRAMES) | own fast PRINT (ROM look) or RST 16 | ROM calculator | reserved ($5C3A) | returns to BASIC | no Kit |
| `kit` | Kit IM 2 | Kit glyph planes on the draw screen (`scr_hi`), 32x24 | own (M6); ROM only if the map keeps the system variables | allocatable | halts / restarts | `kit = true` |
| `bare` | none or own IM 2 | own fast PRINT | own (M6) | allocatable | halts | chosen explicitly |

### Components

| Module | Contents |
|---|---|
| start-up | set SP, save IY/HL'/SP (rom), zero BSS, init heap, call main, exit |
| integer | 8x8, 16x16 (and ->32), 32x32 multiply; signed/unsigned div/mod 8/16/32 (restoring division; unrolled variants in speed mode); variable shifts; 32-bit compare |
| Fixed | mul (32x32 -> middle 32 bits), div, int/Float conversions, PRINT |
| Float | `__zxc_f*` entry points over AEDCB; ROM-backed or own (below) |
| strings, heap | allocator, BASIC string ops, C `string.h` |
| PRINT | rom/fast/kit backends with Boriel's PRINT semantics (AT, TAB, colours, OVER/INVERSE, scrolling) |
| graphics | PLOT, DRAW (line and arc), CIRCLE, POINT, ATTR, SCREEN |
| input | keyboard scan, INKEY, Kempston; INPUT library (B2) |
| sound | BEEP (ROM BEEPER in `rom`, own beeper loop otherwise) |
| tape | LOAD/SAVE/VERIFY via the ROM's LD-BYTES/SA-BYTES (interrupts off while running) |
| C library | `stdint.h stdbool.h stddef.h string.h`, `stdlib.h` (abs, rand/srand, atoi, malloc/free on the same heap), `stdio.h` (putchar, puts, a small printf: `%d %u %x %s %c`), `zx.h` (border, ports, attributes, screen addresses, `halt`/`di`/`ei`, keyboard) |
| 128K | paging helpers (Kit's `page_c000` when the Kit is linked), far-call trampoline (M8: generated per build by `zxc::banking`, one entry a used bank plus return entries; register-transparent, 355 T a call, 576 T under the Kit's `page_out`) |

### Float: ROM calculator or our own

| | ROM calculator (RST 28) | Own routines |
|---|---|---|
| Code size | almost none (SIN, LN, EXP... come free) | roughly 1.5-3 KB (estimate) for + - * / compare and conversions; transcendentals more |
| Results | the ROM's, so identical to zxbc and Sinclair BASIC | bit-exact only if written to match romfp; tested against it |
| Speed | slow: calculator dispatch per operation (to be measured; thousands of T-states) | 2-3x faster expected for + - * / |
| Requirements | IY = $5C3A, system variables (STKBOT/STKEND/MEM/MEMBOT), calculator stack space, 48 BASIC ROM paged, ROM error handling (ERR_SP pointed at our handler) | none |
| Conflicts | Kit maps that reuse $5B00-$5CFF (the demo puts KIT_VARS at $5B00 and SPR_TAB at $5C00, over the system variables) | none |

**Decision**: one API (`__zxc_fadd` ... over AEDCB) with two
implementations. M6 starts with the ROM calculator (small, exact, enough
for BASIC programs written like Sinclair BASIC) and adds `float = "own"`:
+ - * / compare and conversions in Z80, bit-exact with romfp (tested on
millions of random operands), transcendentals still via the ROM when its
requirements hold. Using Float under a Kit map that overwrites the system
variables without `float = "own"` is a build error naming the conflicting
EQU. `romfp` folds Float constants at compile time in both cases.

### Strings and heap

* A string variable is a pointer to a heap block `[length:u16][bytes]`; 0 is
  the empty string (no allocation).
* Heap: first-fit free list with coalescing in a fixed region (`heap`,
  default 4768 bytes like zxbc). Out of memory: with `checks`, a report; else
  the empty string, as zxbc documents for builds without `--debug-memory`.
* **Temporaries are statement-scoped**: every intermediate string of a
  statement is freed at its end (a mark/release on a temp list), so there is
  no garbage collector and no leaks; assignment reuses the block when the new
  value fits; `a$ = a$ + b$` appends in place when there is room.
* PRINT of a concatenation prints the pieces instead of building it.

### Memory layout

48K, `rom` profile (default):

| Range | Use |
|---|---|
| 0000-3FFF | ROM |
| 4000-5AFF | screen |
| 5B00-5BFF | printer buffer: free on the 48K, reserved on the 128K (128 BASIC's paging code) |
| 5C00-5CB5 | system variables (ROM float, ROM printing, return to BASIC) |
| 5CB6-5DFF | channel data, BASIC loader, its variables, calculator stack |
| 5E00-7FFF | heap and cold data (contended RAM is fine for strings); CLEAR goes below it |
| 8000-... | code, constants, initialised data, zeroed data, static frames (uncontended) |
| ...-FF57 | stack (SP set by start-up, saved and restored for BASIC) |
| FF58-FFFF | UDGs |

`kit` profile: the Kit's map (as in `games/kit/demo/main.asm`: KIT_VARS
$5B00, sprite tables $5C00-$67FF, tile maps $A000, IM 2 table $BE00, stack
below it, glyph planes $F800, mirror from $DB00); the layout pass places
compiled code and data in what is left, by section:

| Section | Placement |
|---|---|
| `fast` (default for code and data) | $8000-$BFFF, uncontended |
| `draw` (128K double buffering) | below $C000 or in the mirror region: anything used between `db_begin` and `db_end` |
| `cold` | anywhere, including bank 0 at $C000 |
| `contended` | $5E00-$7FFF (heap, rarely used tables) |

C: `__section("cold")` on a function or object; BASIC: `#pragma zxc
section cold` before a SUB. Overflowing `fast` is an error listing the
biggest functions. 256-byte tables indexed by a u8 are page-aligned
automatically when it costs little padding (section 6).

**128K banking (M8, built 2026-12-07; details in "M8 decisions")**:
banks 1, 3, 4, 6 (and 0, 7 when named; under the Kit, bank 7 holds the
second screen and the mirror) hold banked code and data at $C000. C
places with `__bank(n)` after a function's or variable's declarator,
BASIC with `#pragma zxc_bank = n` (holds for the SUBs and FUNCTIONs
after it, like zxbc's options; `= main` ends it); `[compile] banks =
"auto"` places what does not fit main memory by itself. A banked
function `_f` is a 7-byte stub in main memory that enters a trampoline
(one a bank) and keeps every register; it costs 355 T a call and return
more than a plain CALL in the `rom` profile (BANKM), 576 T under the
Kit (`page_out`); same-bank calls are plain CALLs. Banked variables are
seen only by their bank's code (an error otherwise). z80-asm has `BANK
n` / `ENDBANK` sections; zx-pack loads them from the tape with the 128K
bank loader. Boriel's `--split-modules` (B3) waits for zxbc 2.0.
Hand-written routines that never page $C000-$FFFF nor use memory there
(`;@ pages none`, or read from their code) may be called from banked
code; the bank map hints when hot banked code sits in a contended bank
(M10b, "M10b decisions").

## 6. Optimiser

### Pass pipeline (`balanced`)

1. Frontend lowering, `mem2reg` (SSA).
2. SCCP, instruction simplification, CFG simplification, DCE.
3. Inlining (small functions, functions called once), then 2 again.
4. GVN/CSE, LICM, loop rotation (do-while form), induction variables:
   pointer strength reduction, count-down normalisation (DJNZ candidates).
5. Known/demanded bits and value ranges; **narrowing**; BASIC **Float
   demotion**.
6. Call graph: recursion, interrupt contexts, cloning, frame kinds, overlay;
   contracts of internal functions (IPRA).
7. Backend: instruction selection, register allocation, frame layout,
   peephole, branch layout and JR/JP choice, emission.

Every pass has a switch (`-fno-narrow`, ...), and the IR verifier runs after
every pass in tests.

### Ranked by payoff for Z80 games

| # | Optimisation | Why it pays on the Z80 | Measured by |
|---|---|---|---|
| 1 | **8-bit narrowing** (demanded bits, known bits, ranges) | C promotes every `char` operation to 16-bit `int`; 8-bit ops are several times cheaper (33 T vs 4 T above) | ablation on the suite; 16-bit ops left in hot loops |
| 2 | **Static frames + overlay** | `(nn)` access 13/16 T vs `(ix+d)` 19/38 T; no 78 T prologue/epilogue | ablation; RAM used for frames |
| 3 | **Contract-aware calls, IPRA** | arguments computed straight into the callee's registers; saves only of what is live and really clobbered; internal functions get custom contracts (e.g. a bool result left in a flag) | PUSH/POP count, call-overhead micro-benchmarks |
| 4 | **Register allocation** (below) | spills and shuffles dominate naive Z80 code | T-states, size, spill count |
| 5 | SCCP, DCE, GVN/CSE, copy propagation, CFG simplification | enable everything else | IR instruction count |
| 6 | Loops: DJNZ (`djnz` 13 T vs `dec / jr nz` 16 T, and frees A), loop rotation, LICM, pointer induction instead of `base+i` per iteration, LDIR/LDI for copy and fill loops | loop overhead and index arithmetic are most of a game's inner loops | loop micro-benchmarks |
| 7 | Addressing and layout: page-aligned u8-indexed tables (`ld h,page / ld l,a / ld a,(hl)` 18 T vs 39 T through `add hl,de`), constant addresses folded, `(HL)` vs `(IX+d)` vs `(nn)` by cost | Z80 address arithmetic is expensive | bench; padding bytes |
| 8 | Inlining, tail calls (`call f / ret` -> `jp f`, 27 T saved), cloning | many tiny helpers in game code | ablation |
| 9 | Strength reduction: multiply/divide/modulo by constants as shifts and adds, chosen by exact cost | runtime 16-bit multiply/divide cost hundreds of T-states | micro-benchmarks |
| 10 | **Float demotion** (BASIC) | undeclared BASIC variables are Float; a loop counter that provably holds small integers, used only in + - * and compares, gives identical results as an integer (the ROM's small-integer form) | BASIC suite, Float vs typed versions |
| 11 | Peephole on Z80 code, branch layout: fall-through for the likely path, JP when taken (10 T) vs JR (12 T taken / 7 not) by expected direction | cleans up after isel and regalloc | ablation, rule hit counts |
| 12 | BASIC string temporaries | heap traffic per statement | string benchmarks |
| 13 | Profile-guided: Ferrite's profiler (T-states per address, mapped to blocks through debug info) gives block frequencies for allocation and inlining; hot functions speed mode, cold size mode | Ferrite already measures this exactly | suite with recorded input scripts |
| 14 | Superoptimised peephole rules: an offline search for shorter sequences, each verified in the emulator over all inputs | the fun one; done last | rule hit counts |

### Register allocation for the Z80

The Z80 is irregular: A is the only 8-bit accumulator, HL the 16-bit one and
the most flexible pointer, DE and BC are weaker pointers (only with A), IX/IY
cost 4 T and a byte extra but have displacements, the shadow set swaps as a
whole (`EXX`), and pairs are both one 16-bit and two 8-bit registers.

* **Stage 1 (M1)**: correctness first. Every value has a home (a static slot
  in static-frame functions, cheap on the Z80); a per-block register cache
  with pair-aware constraints keeps values in registers within a block and
  writes them back at block ends and calls. Decent code quickly.
* **Stage 2 (M3)**: global allocation over SSA live ranges with register
  classes for A, pairs and halves, cost-driven coalescing (so `ld a,b`
  shuffles disappear), rematerialisation of constants and addresses, spill
  to static slots.
* **Stage 3 (M7)**: **bytewise, cost-optimal allocation** after the
  published work of P. K. Krause ("Optimal register allocation in
  polynomial time", CC 2013; "Bytewise register allocation", SCOPES 2015):
  each byte of a value is placed independently (a 16-bit value may live in
  H and E), and assignments are searched exhaustively over a tree
  decomposition of the control-flow graph (structured programs have small
  tree width), with the exact T-state/byte cost table as the objective and
  a bounded search per node (falls back to stage 2 at the bound, so compile
  time stays inside the live-reload budget).

**Cost model**: an exact table of T-states and bytes for every instruction
the backend can emit (uncontended), checked in a test against the Z80 core
(run each instruction, count T-states) and z80-asm (assemble, count bytes).
Contention is not modelled; hot code is placed in uncontended RAM instead.

### Size vs speed

`opt = speed | size | balanced | debug`; the cost function weighs T-states
against bytes accordingly (unrolling, inlining, JP vs JR, LDI vs LDIR,
unrolled division). Per function: C `__speed`/`__size`, BASIC `#pragma zxc
speed`. `debug` is the debugging profile of section 7 (exact stepping and
variables). PGO (13) chooses per function automatically. `[compile]
compact = "cold" | "all"` (M11) shares repeated instruction sequences as
subroutines in cold code (C `__cold`, BASIC `#pragma zxc_cold`, a stored
profile) or everywhere. Every profile
writes debug info; for the optimised ones the suite also tracks its
quality (section 7), so an optimisation that ruins debuggability shows up
like a speed regression.

### Benchmark suite

Exact T-states in Ferrite's emulator, deterministic, run on every change:
`cargo test -p zxc --release --test bench` (target: under 10 s; at ~365x
real time a benchmark of 50 M T-states takes ~40 ms).

| Benchmark | Languages | Stresses |
|---|---|---|
| sieve | C, BASIC | arrays, loops, narrowing |
| insertion/shell sort (u8, u16) | C, BASIC | compares, swaps, indexing |
| crc16 | C | shifts, bit operations |
| xorshift + histogram | C, BASIC | 16-bit shifts, array increments |
| fill/copy (attributes, buffers) | C | LDIR/LDI idioms |
| Bresenham line + plot | C, BASIC | branches, screen address arithmetic |
| masked 16x16 sprite blit | C | pointer walking, unrolling; vs the Kit's `spr_blit`; `blit_step` (M12b) is its twin with the asm reference's algorithm (the screen address stepped a row at a time), so the gap to the asm splits into the algorithm's share and the compiler's |
| tile map redraw (32x22 via glyph planes) | C, BASIC | nested loops, page-aligned tables |
| entity update (8 structs: move, bounce, collide) | C, BASIC | struct access, IX/IY, calls |
| Fixed / int32 Mandelbrot | C, BASIC | 32-bit multiply |
| Float Mandelbrot | BASIC | Float runtime, demotion |
| fib / Ackermann(2, n) | C, BASIC | recursion, stack frames |
| string building (concat, slices, STR) | BASIC | heap, temporaries |
| PRINT throughput | C, BASIC | print runtime |
| state machine (`switch`, ON GOTO) | C, BASIC | jump tables |
| Kit demo frame (C and BASIC ports) | C, BASIC | T-states per frame, 50 fps headroom |

* Metrics: T-states (interrupts off, so they are the code's own), code
  bytes, data/frame bytes, compile time, and for optimised builds two
  debug-quality numbers: the share of source statements with a breakpoint
  address, and the share of (variable, statement) pairs where the variable's
  location is known.
* `crates/zxc/bench/baseline.txt` is committed; a regression beyond 1 %
  T-states or 2 % size fails unless re-blessed (`ZXC_BLESS=1`). `--ablate`
  prints, per optimisation, what switching it off costs: that is how every
  row of the ranking above is "measured".
* Scoreboard references: hand-written asm for four kernels (sieve, crc16,
  fill, the Kit's blit), zxbc -O2 for BASIC (dev oracle), and optionally SDCC
  for C (open question 3).

## 7. Source-level debugging and profiling

A first-class goal: being able to stop a C or BASIC game on a source line,
see its variables with their types and step through it, and to see exactly
how many T-states each line costs, is what makes the compilers pleasant to
use. It is designed in from M1: the IR carries locations (section 3), the
backend records everything the debugger needs while it generates code, and
the same debug info drives Ferrite's debugger, the profiler, the AI tools
and the zx-unit test runner. Only the UI waits for M5.

### Build profiles

| | `debug` | optimised (`balanced`, `speed`, `size`) |
|---|---|---|
| Steps | every source statement starts at a breakpoint address; no code moves across statements | best effort: the first surviving instruction of each statement is a statement start; merged code gets the dominant line or "compiler-generated" |
| Variables | each in its home (static slot or frame slot) at every statement start; values written from the debugger take effect | location lists per address range (static address, frame offset, register bytes, constant, pieces); "optimised away" shown honestly, never a stale value |
| Off | inlining, tail calls, cross-statement CSE/LICM, IPRA custom contracts (so the call stack is complete) | nothing |
| Still on | static frames (exact anyway), optimisation within a statement, peephole within a statement | everything |
| Code | slower (target: within 2x of `balanced`, measured by the suite) | full speed |

Both write the same format, and the debugger says which profile it is
looking at. The studio's Debug button builds the `debug` profile; Build &
Run uses the manifest's `opt`.

### What code generation records

* For every machine instruction: the source location (through IR, machine
  IR and the emitted asm line, which z80-asm's listing turns into an
  address).
* The exact **stack depth** at every instruction (the backend knows each
  PUSH, POP and SP change) and where a caller's IX/IY were saved: an unwind
  table, so the call stack is exact without frame pointers.
* **Call sites**: each CALL's address, return address, callee (direct,
  indirect, or an asm routine through its contract) and statement.
* Function entry and the "prologue end" address (parameters in their
  homes), for function breakpoints.
* **Hand-written asm gets debug info too**: every instruction line is a
  statement in the line table (through the include line map, so the Kit's
  and the project's `.asm` files show as themselves), every label is a
  symbol, routines with contracts become functions whose parameters are
  their entry registers, and `;@ var` data labels become typed variables.
  Unwinding through asm is exact when the contract declares `stack`,
  otherwise heuristic (the nearest stack word that follows a CALL to a
  known routine) and marked as such. This works for today's asm-only
  projects from M1.
* Runtime, Kit and ROM code are "not my code": stepping skips them unless
  asked.

### The `.fdbg` format

Our own format, `build/<output>.fdbg` next to the tapes, and also kept in
the driver's build output so the studio does not re-read it. JSON (people,
the AI and diff can read it; small for a 64K program),
`"format": "ferrite-debug", "version": 1`, written and read by `zxc-debug`
without dependencies. It identifies the build (compiler version, profile,
CPU, model, a checksum per loaded chunk); if memory no longer matches, the
debugger says so and falls back to disassembly. Every address is a
(page, address) pair, "flat" for now, so 128K banks and Next MMU pages need
no format change.

| Part | Contents |
|---|---|
| files | id, project-relative path, language, content hash (a source edited since the build is flagged) |
| lines | sorted address ranges -> file, line, column, flags (statement start, prologue end, epilogue start), inline site |
| inline sites | callee, call site file:line:column, parent site: virtual frames in the call stack; stepping over an inlined call |
| scopes | program > file > function > block, with address ranges and their variables |
| functions | name, symbol, language, entry, ranges, frame kind (static / IX / SP), frame layout, contract (parameters and results with locations), step-skip flag |
| variables | name, type, scope, declaring line, location list of (address range, location); location = static address, frame offset (IX+d or SP+d), register bytes (`E`, `HL`, `DEHL`, per-byte pieces), constant, or optimised away |
| types | integers (size, signedness), bool, char, Fixed 16.16, Float (ROM 5-byte), pointers, arrays (element, dimensions with bounds and base), C struct/union and BASIC TYPE (fields, offsets), enums, BASIC strings (heap handle), C strings (`char *`), functions, typedef names |
| unwind | per address range: SP offset of the return address; where the caller's IX/IY are saved |
| call sites | CALL address, return address, callee, statement |
| symbols | every label with its page; data objects with types |

zxbc's `.dbg` (the JSON zx-source-debug v1 format, documented in Boriel's
docs) is imported into the same model, so fallback builds can be stepped at
source level too, with less detail. (Implemented from the format
description; no code taken.)

### Debugger features

| Feature | How |
|---|---|
| Source view | the code editor (today's Assembler tab, generalised) shows the file with the current line highlighted and follows PC while stepping; breakpoint gutter; per-line T-states |
| Line breakpoints | machine breakpoints at the line's statement starts (several when code was duplicated, e.g. by loop rotation or inlining) |
| Conditional breakpoints | written in the file's language (`lives = 0 AND x > 10`, `p->x > 100 && hit`). `zxc-debug` parses it and, with the variable locations at that address, lowers it to the emulator's existing condition language (`peek`, `wpeek`, registers, integer arithmetic; Fixed compares as 32-bit integers), so it is tested at full speed in the emulation thread. Float and string conditions are evaluated by the debugger each time the address is hit |
| Data breakpoints | watch a variable (`score`, `grid(3,4)`) = a memory watchpoint over its address |
| Step into / over / out by line | into: run to a statement start of another line (or a new iteration of the same one), entering functions with debug info; over: the same, but a CALL runs to its return address with SP back at the caller's depth (safe under recursion); out: run to the return address found by unwinding, with SP above the frame. If an interrupt arrives while stepping, its handler runs through to RETI |
| Run to cursor | a temporary line breakpoint |
| Step back | Ferrite already steps backwards (save states + instruction counts); by line = back to the previous statement start |
| Call stack | from the unwind table: function, file:line, arguments; inlined calls as frames; asm routines with their contract's register arguments |
| Locals, watches | typed and expandable: structs, records, arrays with their bounds, pointers followed, BASIC strings read through the heap, Fixed as a decimal, Float decoded with romfp exactly as PRINT would show it; editing a value writes its location (memory or register) |
| Hover | the value of the variable under the mouse, in the scope of the current PC |
| Mixed view | source lines interleaved with their instructions, addresses and T-states |

Everything reads the debugger snapshot the emulation thread already
publishes (registers and a 64K memory image), so browsing never stops the
machine.

### Source-level profiler

Ferrite's unique advantage: the emulator counts every T-state exactly,
contention included, with no sampling and no instrumentation in the game.

* **Self time per line and function**: the existing per-address T-state
  profile summed through the line table.
* **Execution counts per line**: a per-address counter next to the T-state
  one, so a line shows "412 T x 22 = 9064 T per frame".
* **Inclusive time and call paths**: a call/return event hook in the debug
  core attributes T-states to the call stack exactly; interrupt time is kept
  apart.
* **Per frame**: profiles bucketed per 50 Hz frame together with the frame
  budget meter: the busiest frames broken down by function and line, the
  frames that overran.
* Shown as a **heat map in the editor gutter** (T-states per execution, per
  frame, share of the total), a function table and a worst-frame view, next
  to the compiler's static per-line estimate. The same data feeds PGO and the
  AI's `frame_budget`.

### Integration points

| Component | Change |
|---|---|
| `crates/zx` debug core | has conditional breakpoints, watchpoints, step over/out, run to, instruction counts, save states, the per-address profile and frame usage; adds per-address execution counts, a call/return event hook, and "run interrupts through while stepping" |
| `crates/ferrite/src/ui/debug` | Source, Variables, Watch and Call stack panels; mixed view; profiler by line and function |
| `crates/ferrite/src/symbols.rs` | a symbol source from the `.fdbg`: labels, and `file:line` for any address in `describe`/`annotate` |
| editor (`ui/assembler.rs`, generalised) | current line, breakpoint gutter, hover values, heat map, BASIC and C highlighting |
| live reload | the new build's debug info is swapped in; breakpoints are re-resolved by file:line |
| AI tools | `debug_run`/`step`: `file:line` breakpoints, source-language conditions, stepping by line, stop reports with the source line, call stack and locals; `call_routine`: compiled functions by name, arguments by name, results by type; `read_memory`/`write_memory`: variable names; `frame_budget`: per function and line |
| zx-unit | tests call C and BASIC functions by name with named arguments, check variables by name and type (`player.x = 10`), and report failures at source lines (where the routine stopped, the line that last wrote an unexpected value) |

### Testing the debug info

* Debugify after every pass (section 3); line-coverage and
  variable-availability numbers in the benchmark suite (section 6).
* Headless debugger tests: compile, set line breakpoints, step, and check
  the sequence of stops and the variables' values. For `debug` builds the
  sequence of lines visited must equal the IR interpreter's statement trace;
  for optimised builds every value shown must be correct (unavailable is
  allowed, wrong is a failure).

## 8. Testing strategy

| Layer | What |
|---|---|
| Unit | Lexers, parsers (golden ASTs and error messages with positions), type checking, preprocessor; IR text round trips; each pass IR-in/IR-out; isel patterns; regalloc invariants; contract parser and checker; layout. |
| Cost table | Every instruction the backend can emit: T-states against the Z80 core, size against z80-asm. |
| IR interpreter | Pass checking: interpret before and after each pass on random inputs; same results required. |
| End-to-end | Compile, load into a `zx::Machine` (48K and 128K; Pentagon when timing must exclude contention), run to an exit trap, check memory, screen (golden `.scr`/PNG), border, T-states. Projects built through zx-pack and loaded from tape as in zx-pack's own tests. |
| C differential | Programs using fixed-width types only, run on the host (gcc/clang with `-fwrapv -funsigned-char`), on the IR interpreter (before and after optimisation) and in the emulator; a checksum of all globals must match. Four results localise a bug to frontend, optimiser or backend. |
| C random programs | Our own csmith-style generator (16-bit `int`, our C subset, safe-arithmetic wrappers so host and target semantics agree) plus a delta-debugging reducer for failures. Nightly-sized runs (10 000+ programs) before each milestone, a few hundred in the normal test run. |
| BASIC differential | zxbc pinned (proposed 1.18.7) installed by `tools/zxbc-oracle.sh` into `target/zxbc-venv` (dev only, never a runtime dependency; tests skip with a message when absent). Same `.bas` through both compilers, both binaries run in the emulator; compare screen, border and named variables (addresses from zxbc's `-M` map and `.dbg`, and ours). A random generator of typed BASIC programs (integers and strings first, Float later). |
| Conformance | One test per documented feature, written by us from the docs page and citing its URL. Boriel's docs are AGPL-3.0 (the repository README puts everything outside `library/` and `library-asm/` under AGPL), so doc examples are not copied into the repo; a dev-only script may fetch them into `target/` to run against both compilers. |
| Kit bindings | Every Kit routine with a contract called from C and from BASIC, compared with the asm demo; contract checker clean on all of `games/kit`; C and BASIC ports of the Kit demo at 50 fps with no overrun on 48K and 128K (like `kit_demo_runs_at_50fps`). |
| Robustness | Random token soup and mutated programs never panic either frontend (as zx-basic's fuzz test does). |
| Debug info | Debugify after every pass; headless stepping tests against the IR interpreter's statement trace (section 7); asm-only projects get a line table from M1; zx-unit failures point at source lines; debug-quality numbers in the suite. |
| Benchmarks | Section 6; regressions fail the run. |

## 9. Milestones

Sizes are relative units (the smallest milestones are 2).

| M | Contents | Acceptance | Size |
|---|---|---|---|
| M0 | This design, reviewed | open questions answered | - |
| M1 | `zxc-ir` (SSA, verifier, text, interpreter, basic passes, source locations and `dbg.*` tracking), `zxc-z80` (isel, stage 1 regalloc, static and stack frames, default ABI and contract calls, cost table, line/variable/unwind/call-site recording), C subset (integer types, pointers, arrays, structs/unions, enums, typedef, all operators, all statements incl. switch/goto, recursion, initialisers, string literals, preprocessor), runtime core (start-up, mul/div, mem*), driver (`source = "main.c"`, mixed asm, one build path for studio/AI/ferrite-games/zx-unit), `zxc-debug` with the `.fdbg` writer/reader (also for asm-only projects) and the `debug` profile, zx-pack split, `zx-romfp` | 50+ end-to-end C programs; 10 000 generated programs with no mismatch against gcc and the interpreter; a C project builds, runs and live-reloads in the studio and through the AI's `run_build`; `.fdbg` for C and asm projects; headless stepping tests at `debug` pass; debugify clean; zx-unit calls a C function by name and reports a failure at its source line; cost table test; benchmark baseline recorded | 9 |
| M2 | BASIC frontend B1 (with debug info like C), string heap, PRINT/CLS/BORDER/BEEP/INKEY runtime (`rom` profile), inline-asm adapter, FASTCALL/STDCALL, unsupported-feature errors, zxbc oracle harness and fallback | conformance tests for every B1 feature; BASIC stepping tests at `debug`; differential corpus identical to zxbc 1.18.7 (screens, variables); `check --compat` lists all unsupported features; a small BASIC game builds and runs | 6 |
| M3 | Optimiser I: narrowing, SCCP/GVN/LICM, loop idioms (DJNZ, induction, LDIR), static-frame overlay, inlining, tail calls, peephole, stage 2 regalloc, alignment, location lists and inline sites in the debug info; `--ablate`; leaving out unreferenced asm routines (`[kit] strip`); pasting `;@ inline` asm routines into compiled callers, with inline sites | suite at least 2x faster than the M1 baseline (geometric mean); sieve/crc16/fill within 1.5x of hand-written asm; typed BASIC faster than zxbc -O2 on most benchmarks; zero differential mismatches; optimised builds never show a wrong variable value in the stepping tests, debug-quality numbers recorded | 4 |
| M4 | Contracts: `;@` format, parser shared with `routines` and zx-unit, checker, `--measure`; Kit headers converted; `kit.h`/`kit.bas` and project bindings; `kit` profile and layout sections; AI `call_routine args`, `compile` tool | checker clean on the Kit; C and BASIC Kit demo ports at 50 fps on 48K and 128K; every Kit routine called from both languages in tests | 2 |
| M5 | Debugger and profiler UI on the M1 debug info: source view in the editor, line/conditional/data breakpoints, step into/over/out/back by line, run to cursor, call stack with arguments, typed locals/watches/hover, mixed view; source-level profiler (execution counts, call/return hook, per-line/function/frame heat map); AI tools by `file:line` and variable name; zxbc `.dbg` import | UI tests in the headless studio; conditions lowered to emulator conditions run at full speed; profiler totals equal the machine's T-state count per frame; the AI stops on a BASIC line and reads a record field | 4 |
| M6 | BASIC B2 (Float via ROM, Fixed, graphics, DATA, TYPE, dynamic arrays, INPUT, LOAD/SAVE, library includes, `--sinclair`), own Float (`float = "own"`), C additions (varargs and printf, designated initialisers, bitfields, C float if wanted); **Kit bindings for BASIC as clean as C** (user, 2026-12-07): `;@ struct` records generated as BASIC `TYPE`s so a routine returning `ptr<sprite>` gives a typed record (`s.x = s.x + 2`, no PEEK/POKE with field offsets), and `String` arguments accepted by text parameters, the binding passing the characters' address itself (no `PEEK(UInteger, @s) + 2`); anything zxbc has no equivalent for is a marked zxc extension that `zxc check --compat` reports | B2 conformance and zxbc differential incl. Float; own Float bit-exact with romfp over 10^6 random operations; `games/kit/demo-bas` rewritten without field PEEK/POKE or the string trick, at the same frame cost as before (within 1%) | 6 |
| M6.5 | Ergonomics pass (added 2026-12-07, the user adopted ERGONOMICS.md's top 10): the items not done in M6: #1 optional and split extra outputs (rest), #2 the C side of the address rule, #4 `;@ internal`, #5 named constants, #6 `;@ doc` and hover, #7 diagnostics that name the fix, #10 `kit_setup`/`kit_start`/`kit_frame_begin`/`kit_frame_end`, and the cheap F12-F21 items; check that BASIC `LPRINT`, `LLIST` and `COPY` work under the `rom` profile (`docs/HARDWARE.md`) | the ERGONOMICS.md "after" demos build and match the "before" demos' speed; every diagnostic in its §3 table has a test | 2 |
| M7 | Optimiser II: bytewise optimal regalloc, IPRA custom contracts, PGO from the profiler, Float demotion, superoptimised peepholes | further measured gains on the suite, no compile-time regression beyond the live-reload budget (300 ms for a 5000-line program), zero mismatches | 5 |
| M8 | 128K: banked code/data, far calls, z80-asm per-bank output, zx-pack bank loading; Boriel B3 (MODULE/USE, split modules) once zxbc 2.0 is released | a 128K program with more than 40 KB of code runs; B3 conformance | 4 |
| | *Status 2026-12-07:* banking built and accepted ("M8 decisions"; 55.7 KB of generated C and 50.7 KB of generated BASIC run from .tap and .tzx on the 128K, +2A and +3); B3 waits for a zxbc 2.0 release (B0107 stays) | | |
| M9 | C code quality on game code (added 2026-12-07): where C loses to the asm on Glimmerwood 2 and Saltglass, measured per function and instruction class; fixes behind `--next` in payoff order; `--next` on by default | Glimmerwood 2 play logic -25 % bytes, median update -15 % (measured either way) | 2 |
| | *Status 2026-12-07:* `phi8`, `flags`, `hl-reuse`, `search-args` built, `--next` on by default ("M9 decisions"); play logic -4.6 % bytes, median update -2.8 %: the targets need register allocation work (pointer homes in IY/IX), PROGRESS.md "M9" | | |

The user's order is kept (C core, BASIC, optimiser, Kit bindings, debugger
UI). Two things move into M1 because later work depends on them: the
contract *format* and contract *calls* (the ABI rests on them; only the Kit
conversion and generators wait for M4), and all debug-info *production*
(locations through every pass, the `.fdbg`, the `debug` profile), so it is
never retrofitted; M5 is the UI and the profiler on top of it.

### Risks

| Risk | Mitigation |
|---|---|
| Z80 register allocation is hard; quality decides whether the compilers are worth using | staged allocator; the benchmark scoreboard against hand-written asm and zxbc shows where we stand at every change |
| Boriel semantics the docs leave open (type promotion, overflow, division by zero, FOR edge cases) | oracle experiments recorded as named tests; clean-room log |
| Inline ASM written for zxbasm and zxbc internals | adapter for documented constructs; explicit errors for the rest; fallback |
| Float's ROM requirements vs Kit memory maps | profiles; build error naming the conflict; own Float in M6 |
| z80-asm and zx-pack are flat 64K | banking is the last milestone, with their extensions planned there (done in M8: `BANK n` sections, bank blocks from the assembly) |
| Scope: two compilers, an optimiser, a debugger | each milestone is usable alone (M1 already lets an asm Kit game write logic in C) |
| Live reload of compiled code moves addresses | data before code, stable order, rebuild-and-restart when data moved |
| Debug info under optimisation (wrong values are worse than none) | `debug` profile exact; location lists elsewhere with "optimised away"; debugify and stepping tests; debug-quality numbers tracked like speed |
| Contract format churn while the AI learns prose headers now | decide the `;@` syntax now (question 1); the parser tolerates prose-only headers (default ABI + warning) |
| Concurrent work in ferrite-ai / designer | tool changes land after that work, behind the same schemas |
| Compile time of the optimal allocator | bounded search per node, time budget per function, fall back to stage 2 |
| Licences | zxbc only as a separate dev/fallback program; no AGPL source read; Boriel docs not copied; SDCC/z88dk documentation only |

## 10. Open questions for the user

1. **Contract syntax.** Approve the `;@` lines (section 4) now, so the AI
   designer is taught this format instead of prose, and so the Kit's headers
   can be converted (comments only, no code change)?
2. **Boriel version.** Pin zxbc 1.18.7 (latest release, 2026-02-10) as the
   oracle and compatibility target, and treat features the docs describe for
   2.0 (MODULE/USE, split modules, ANDALSO/ORELSE) as M8, after a 2.0
   release exists?
3. **SDCC as a second C oracle and scoreboard.** The SDCC installed here
   (4.5.0) has only the mcs51 port. Install a build with the Z80 port (and/or
   z88dk) for dev-time comparison (its `int` is 16-bit like ours, a better
   oracle than the host), or skip it?
4. **Floating point in C**: none (C99 subset without `float`), the ROM's
   40-bit format (fast to add, shares the BASIC runtime, not IEEE), or IEEE
   single soft-float?
5. **Boriel's MIT library** (`library/`, `library-asm/`): write every
   compatibility include ourselves (proposed: their code depends on zxbc's
   runtime ABI anyway), or vendor pure-BASIC files with attribution where
   that works?
6. **Names**: the `zxc` crate family and the `zxc` binary; the `kit_`
   prefix on generated bindings.
7. **Order after M1**: BASIC first as listed, or Kit bindings (M4) straight
   after M1 so a Kit game can use C sooner?
8. **Fallback scope**: is "the whole program through zxbc, without our C or
   Kit bindings" acceptable for the fallback?

### Decisions (user, 2026-12-06)

1. **Contracts:** the `;@` syntax is approved. The AI designer is taught it,
   and the Kit's headers are converted (comments only).
2. **Boriel version:** the newest release that installs cleanly as the
   oracle and target. That is GitHub v1.19.0 if it installs, else 1.18.7
   (the newest on PyPI). Install it under `target/`, for development only.
3. **SDCC:** a Z80-enabled SDCC is installed for development-time
   comparison and as a benchmark scoreboard.
4. **Floats in C:** the ROM 40-bit format first, shared with BASIC. IEEE
   only if needed later.
5. **Boriel library:** we write our own compatibility includes.
6. **Names:** the `zxc` crates and binary; the `kit_` prefix on bindings.
7. **Order:** M1, then M4 (Kit bindings), then M2 (BASIC), then the rest
   as listed.
8. **No "cannot compile" end state.** The goal is that our compiler
   handles every program the target Boriel version accepts (and every
   C99-subset program in scope), so that no fallback is needed. The zxbc
   whole-program fallback exists only as a temporary safety net while
   coverage grows:
   * Every fallback use is reported to the user and logged as a
     compatibility gap, naming the feature and the source location.
   * A conformance corpus of our own, written from the documentation, is
     tracked as "compiled by zxc / total" on every change. The target is
     100%.
   * When the corpus and the gap log are clean, the fallback is switched
     off by default. It then stays only as an optional comparison tool.

### M1 decisions (implementation, 2026-12-06)

Choices the design left open, made while building M1 (each is marked
"M1 decision" so it can be revisited):

* **IR semantics** (section 2), M1 decision: everything C leaves
  undefined is defined in the IR and implemented exactly by backend and
  runtime: wrapping arithmetic; `udiv x,0` = all ones, `urem x,0` = x,
  `sdiv x,0` = -1 or 1 by the dividend's sign, `srem x,0` = x;
  `MIN / -1` = MIN, `MIN % -1` = 0; shift counts at least the width give
  0 (`shl`, `lshr`) or the sign (`ashr`); variable counts above 255 are
  clamped before the runtime shift. `zxc-ir` depends on `zxc-debug` (one
  type table for IR and `.fdbg`); `zxc-contract` depends on `z80` (the
  checker disassembles).
* **Default ABI beyond three arguments** (section 4), M1 decision:
  arguments 4+ go on the stack, pushed right to left, caller pops; 8-bit
  stack arguments are words (value in the low byte), 32-bit ones push the
  high word first. Bool results: A = 0/1 and Z set iff false. `clobbers
  all` includes IX and IY.
* **Frames** (section 4), M1 decision: static frames overlaid on the call
  graph (base = the largest top of any caller's frame; indirect calls reach
  every address-taken function; functions named in hand-written asm are
  treated as called by every function that calls asm). IX frames for
  recursion (call-graph cycles) and for everything an interrupt handler
  reaches; at most 128 bytes in M1 (an error beyond). Indirect calls push a
  return label and jump with `push hl / ret`.
* **Stage-1 register use** (section 6), M1 decision: a register cache over
  per-value homes (8-bit values dirty only in A, 16-bit in pairs, 32-bit
  always in memory); branch arguments are coalesced with their parameters
  when their live ranges do not interfere and the class carries at most one
  source variable (so the debugger never shows one variable's value for
  another); the remaining edge copies are a sequenced parallel copy.
  `JR` whenever in range.
* **Debug profile** (section 7), M1 decision: no mem2reg/simplify, the
  register cache is flushed at every statement, so every variable is in
  memory at every statement boundary; in release builds values named by
  `dbg.value` are written through to their homes, and a variable's location
  across blocks is the one all predecessors agree on (else optimised out).
  `.fdbg` addresses are `page << 16 | addr`.
* **Runtime** (section 5), M1 decision: the 32-bit helpers take operands in
  the memory scratch `__zxc_l`/`__zxc_r` (not reentrant: interrupt handlers
  must not use 32-bit multiply/divide/shift in M1). Zero-initialised data
  (static frames included) is not stored on the tape; `__zxc_start` (C
  main) or `__zxc_init` (asm main) zeroes it. Freestanding headers
  (`stdint.h`, `stdbool.h`, `stddef.h`, `limits.h`) live in `zxc-c`, library
  headers (`string.h`, `stdlib.h`, `zx.h`) in `zxc-rt`.
* **C front end** (section 3), M1 decision: structs are packed (alignment
  1); struct arguments and results go through hidden pointers; falling off
  the end of a non-void function returns 0; plain `char` is unsigned unless
  `[c] signed_char`. Unsupported features (`float`/`double` in C, `long
  long`, bit-fields, VLAs, variadic functions) are errors naming M6. (M6
  added bit-fields and variadic functions; the others stay errors, see
  "M6 decisions".)
* **Contracts** (section 4), M1 decision: `RegSet`s print in a canonical
  order; the checker follows contract-less callees inline and calls
  without a contract into the ROM are "not checkable".
* **Project builds** (section 2), M1 decision: `zxc::project::build_project`
  is the one build path. M1 reads `sources`, `[compile] opt` (`debug`, or
  `balanced`/`speed`/`size` = the release profile) and `org`, and
  `[c] signed_char`; the other new keys are errors ("not supported yet")
  until their milestones. With an asm main the compiled code follows the
  asm (or goes to `[compile] org`), the asm's `END` becomes `ENT`, and a
  plain asm project assembles byte-identically to before.
* **40-bit floats** are not in the M1 backend (an error); M2/M6 add them.

### M4 decisions (implementation, 2026-12-06)

* **Bindings** (section 4): `zxc_contract::bind` writes `kit.h`/`kit.bas`
  from the selected Kit modules and `asm.h`/`asm.bas` from the project's
  own asm with `;@` lines (no prefix); they are served to the build from
  memory (`#include "kit.h"`, also `<kit.h>` and
  `build/include/kit.h`) and written to `build/include/` by the studio's
  and the AI's `build`. Order: constants (`KIT_` + name; configs and
  reserves only when they have a value), callback typedefs, records
  (`typedef struct kit_X kit_X;` then the fields at their offsets with
  `_padN` filler, `/* +offset */` comments), variables (`extern`, C name
  `kit_X` aliased to the asm label by a generated `_kit_X equ X`), then
  routines with their header comment's first sentence. A routine is
  skipped (with a comment) when C cannot call it: an argument or result
  in an index half (IXH ...) or in the ROM float order, a result on the
  stack.
* **Calls**: arguments in IX/IY are loaded through the stack; IX/IY are
  saved around a call that changes them (the default ABI keeps them);
  outputs after the first are pointer parameters stored after the call
  (NULL, or a constant 0, skips the store); flag results are materialised
  as 0/1. A `bool` result in A is 0/1 and Z is set iff false.
* **Kit profile** (`zxc_rt::Runtime::Kit`, start-up `kitstart.asm`): DI,
  SP = `STACK_TOP`, clear the zeroed data, call `main`; when `main`
  returns, and on `exit()`, interrupts off and a loop. `main` calls
  `kit_init` itself.
* **Layout** (section 5, "Memory layout"): the driver writes
  `build/kit.asm` first: the configs (`[kit]` values, else defaults;
  names the game's asm defines itself are left to it), then the reserves:
  `contended` (and `any` while it fits) upwards from $5B00 below $8000,
  `fast` and `draw` downwards from `STACK_TOP - STACK_SIZE`, `page` =
  align 256. With a compiled main the heap is a contended block too, and
  an assert keeps compiled code and data below the lowest fast block.
  For `games/kit/demo-c` it gives `MIRROR_BUF` $5B00, `SPR_OWN0/1`
  $5F00/$6200, the heap $6500-$779F, `KIT_VARS` $BB00, `SPR_TAB` $BA00,
  `TILEMAP` $B700, `ATTRBG` $B400, `BGQ` $B200, code from $8000; the asm
  demo, which includes the Kit and sets its own EQUs, is unchanged byte
  for byte.
* **Modules**: a Kit module is any `.asm` in `[kit] path` (default `kit`)
  with `;@ module`; `[kit] modules = [...]` selects some (plus what they
  use, plus `core`), without it all are linked; modules the game's asm
  already includes are not added again. K1's modules plug in by declaring
  themselves; nothing in the driver names a module.
* **Heap** (section 5, "Strings and heap"): `zxc-rt/asm/heap.asm`,
  address-ordered first-fit free list with coalescing on free; blocks
  have a 2-byte header (size, bit 0 = in use; at least 4 bytes, even);
  allocation splits off the tail of a free block (the front stays in the
  list); lazy initialisation on the first malloc. `realloc` keeps the
  block when it fits, else moves (OOM keeps the old block); `calloc`
  checks the product. Placement: the Kit layout's contended block; with
  the `rom` profile at $5E00 when the code starts at or above $5E00 +
  size, else after the zeroed data. `[compile] checks` stops with a
  report (red border, `__zxc_report_code`: 1 out of memory, 2 a free or
  realloc of something that is not an allocated block). Not
  interrupt-safe. M2's strings call the same four entry points.
* **Checker** (section 4): register-byte identity tracking (`LD r,r'`
  copies back are not changes), the return address as two bytes (`EX
  (SP),HL` pairs), SP as a data pointer between `LD (nn),SP` and its
  restore (interrupts must be off), `;@ patch` sites, JP/JR into a
  routine with a contract as a tail call through it, interrupts per path
  (`di`/`ei` must match what paths do; HALT with interrupts off is
  reported), `noreturn` checked, `stack N+` for routines that call
  something of unknown depth. The Kit declares its patches and open
  stacks, and `tests/kit_contracts.rs` has no hand-kept exception lists.
* **`--measure`**: zx-unit owns calls, and `zxc` cannot depend on it, so
  the measurement is `ferrite --test-project DIR --measure` (the tests'
  T-states per routine beside its `cost`, whether it holds) and
  `--write-costs` (rewrites or adds the `;@ cost` line of routines whose
  cost is missing or does not hold; costs with per-item terms are only
  reported).
* **Tests by name**: zx-unit `args` work for routines with a contract
  (placed per contract) and for C functions past three arguments (stack
  arguments pushed right to left, caller pops); the AI's `call_routine`
  takes `args` the same way and reports outputs by name and type.

### M2 decisions (implementation, 2026-12-06)

* **Oracle**: zxbc 1.19.0 (decision 2; it installs, with Python 3.14) in
  `target/zxbc-venv` (`tools/zxbc-oracle.sh`). It is run, never read: its
  installed package files are not opened either. Where the documentation
  is silent, the rule is an experiment kept as a named test
  (`crates/zxc/tests/basic_oracle.rs`, 22 rules), and the corpus and
  generated programs compare zxc with zxbc on the emulated machine
  (screen, border, every global variable by its debug type:
  `zxc::differ`). The M2 acceptance's "1.18.7" reads 1.19.0.
* **Fallback on by default** (decision 8, replacing "opt-in" in section
  1): `[basic] fallback = "zxbc"` unless `"none"`, while the conformance
  corpus is below 100%. It applies to a BASIC-only program (no C, no Kit,
  no project asm) whose errors are all features of a later milestone (a
  `B01xx` code); zxbc builds the whole program (`-f bin -S org`), the
  binary is wrapped as an asm main (`incbin`, the map's labels as EQUs)
  and packaged as usual. Each such feature is a warning, a line of
  `ProjectBuild::gaps` and of `build/compat-gaps.log`
  (`file:line:col: [Bnnnn] ...`). A user error never goes to zxbc.
* **The dialect is zxbc's, not more**: what zxbc 1.19.0 rejects, zxc
  rejects with a message saying how to write it (`EXIT SUB` / `EXIT
  FUNCTION`: use `RETURN`; `DIM a AS T, b AS U`: one type per DIM, after
  the last name; `NEXT` repeating the FOR variable). ANDALSO/ORELSE,
  TYPE and initialised String arrays, which 1.19.0 does not build, stay
  B3/B2 errors. Prefix operators parse at their own level only (`1 +
  bNOT a` is an error in both); built-in functions of one argument may be
  called without parentheses, binding tighter than any operator.
* **Arithmetic follows zxbc's observed rules**: integer `/` truncates,
  MOD is the floor modulo for signed and constant operands, Byte
  `-128 / -1 = -128` and `-128 / 3 = 42` (zxbc's results, reproduced);
  implicit variables take the type of their first value (`DIM b = 300`
  is UInteger; untyped without a value is Float, an M6 error); constant
  folding is Python-like (zxbc's host); a UByte FOR counting down to 0
  never ends, as in zxbc. zxbc's defects are not copied: a 16-bit shift
  by a constant 0 keeps the value in zxc (zxbc 1.19.0 gives unrelated
  values), recorded as an oracle test that notices a fix.
* **Strings**: a String is a 2-byte handle to a heap block
  `[length:u16][bytes]` (0 = ""), on M4's heap. Temporaries made by a
  statement are freed at its end, a variable's old value on assignment,
  String locals and ByVal parameters on return. `STR$` of Long/ULong is
  the ROM's number format beyond 99999999 (STR$ takes a Float in the
  dialect): the value goes through the ROM's PRINT-FP into a buffer, so
  rounding and `E` notation are the ROM's (our own decimal rounding
  differed in 14239 of 2 million cases against `zx_romfp::print_fp`).
* **PRINT** is our runtime on the ROM's font and colour variables, with
  zxbc's observed behaviour: the 32nd character moves to the next line at
  once, comma pads with spaces to column 16 or 32, TAB prints spaces,
  `AT` with row > 23 or column > 32 is ignored and column 32 is the next
  row, INK/PAPER 8 keep the screen's colour.
* **Arrays have no descriptor**: an array's symbol is its elements
  (zxbc's is a descriptor whose second word points at them). `@a(i)` is
  the same address in both; the differential reads zxbc's arrays through
  the descriptor.
* **Linking**: a BASIC module and a C module are merged into one IR
  module before the backend (`zxc_ir::link`): file and type indices are
  renumbered, an extern the other side defines becomes a direct call
  (signatures must agree), a name defined twice is an error. One call
  graph and one set of static frames for the whole program.
* **Calling conventions**: SUBs and FUNCTIONs use the default ABI
  (section 4), so C, asm, zx-unit and the AI tools call them like C
  functions; `FASTCALL`, `STDCALL` and a body with inline ASM (Boriel's
  default is STDCALL there: the ASM may read the stack frame) use
  Boriel's layouts (`CallConv::Stdcall` / `Fastcall`: words pushed right
  to left, 8-bit values in the high byte, the callee pops). zx-unit and
  `call_routine` place arguments by the function's convention.
* **Kit bindings from BASIC** (`kit.bas`): `DECLARE ... CONTRACT
  "..."` per routine, extra outputs as `BYREF` parameters; an output
  named like an input is `{name}_out` (BASIC names are case-insensitive
  under `ignore_case`). Kit records are reached with `PEEK`/`POKE` and
  the `KIT_` offsets (TYPE is B2; since M6 they are `TYPE kit_*`
  records reached through `T PTR` results and table arrays, see "M6
  decisions").
* **Inline ASM and debugging**: an ASM block becomes one IR `asm` op per
  instruction, each at its source line with a statement mark, so every
  ASM line takes a breakpoint and steps; the backend gives inline
  instructions the statement flag and the frame (an ASM block must leave
  the stack as it found it). Labels and ASM blocks no BASIC statement
  reaches (after `END`, `GOTO`, `RETURN`, or in a source that is not the
  main program) become a detached internal function, so data and
  routines there are kept; `@label` is an assembler label at the label
  (`__zxc_lbl_<function>_<label> equ $`).
* **Constant BEEP**: worked out at compile time exactly as the ROM's BEEP
  command does (`zx_romfp::beep`, the calculator code run from the ROM
  image) and played by calling BEEPER directly: no calculator at run time
  (about a frame saved per BEEP; zxbc also precomputes). Out of the ROM's
  range it is the ROM's BEEP, which stops with report B.
* **Kit layout**: a reserve whose size is 0 (a feature configured off)
  still gets an address, so code naming it assembles.

### M3 decisions (implementation, 2026-12-06)

* **Stage 2 register allocation** (release): instruction selection runs
  first with every SSA value in memory between blocks, then again with
  boundary locations chosen from what that run learnt: values are grouped
  into coalescing classes (a block parameter with its edge arguments), and
  each class gets one register, pair or memory home at every block
  boundary, chosen by benefit (uses weighted by loop depth; edge arguments
  by the shallower end) against the penalty of the clobbers it lives
  across (a pair's penalty is the worse of its halves). Two searches run,
  with and without clobber penalties, each refined up to three times; the
  cheapest estimated T-states wins, so stage 2 is never worse than the
  all-memory start. Block-end parallel copies use loads, stores and
  `ex de,hl` only, and are hoisted before a conditional jump when the
  other edge needs nothing. Inside a block, 8- and 16-bit operations work
  in place in the register or pair a value already lives in when the
  operand dies there.
* **Global promotion** (`passes/globals.rs`): a scalar global lives in a
  local slot (then a register) inside one function when an estimate says
  so: each access saved, weighted by loop depth (8 per level), against
  copies at about two accesses each: in at entry, out before every call
  that may read it, back in after every call that may write it, out at
  returns; a global the function only writes counts half. Any call to a
  compiled function counts as reading every global (its frames show the
  global's memory to a debugger), as do asm, indirect calls and calls to
  unknown externals; runtime helpers count as neither; `exit` reads.
  Interrupt code and everything it reaches keep their globals in memory.
  (The first version promoted any global used in a loop: Dodge's frame
  work grew 3%; with the estimate it is 16% below M1.)
* **Narrowing, rotation, idioms, peephole**: narrowing computes truncated
  sums, products, bitwise operations and shifts in the narrow type (only
  the low bits are demanded), compares extended values narrow and turns
  sign-bit tests into `< 0`; rewritten instructions keep their values, so
  debug locations follow; loops are
  rotated (the test is copied to the latch, headers up to 8
  instructions) so the loop body ends in one conditional jump, with the
  copy's debug bindings restated at both targets; dead block-parameter
  cycles are removed; byte-fill and copy loops become `memset` / forward
  `memcpy` (LDIR) only when the semantics are exactly those (pointers
  stepping by one byte; a forward LDIR is the byte-by-byte copy even when
  overlapping; trip counts exact, 65536 included); a backend peephole forwards copies,
  folds `ex de,hl` pairs and drops dead loads, never across a line a
  debugger shows a value in (release only; `--fno-peephole`).
* **Runtime**: `__zxc_mul32` checks whether both operands are 16-bit
  values sign-extended and then does one 16 x 16 multiply and two
  corrections (fixed-point code: mandel 1.5x).
* **Static-frame overlay** (`zxc-z80/src/frame.rs`): static frames are
  laid out like a compile-time stack, so only functions that cannot be
  active at once share bytes. A function that calls an assembler routine
  counts as calling every compiled function the asm names and every
  address-taken function (a routine may call back through a pointer,
  e.g. the scheduler's tasks) unless that would only make a cycle;
  recursion and interrupt-reachable functions get IX frames.
* **Debug information in optimised builds**: variables have location
  lists (`VarLoc::Regs`, memory, constants, optimised out); bindings are
  followed per instruction and deferred past a statement's first
  instruction, so at a statement's breakpoint a variable shows the value
  it had before the statement. Parameters and locals read as optimised
  out after their last use when their register is reused. In outer frames
  of a backtrace only PC, SP and IX are known, so a register-held variable
  there reads as optimised out (`DebugInfo::read_outer_variable`), never
  as a wrong value. The stepping test (`crates/zxc/tests/stepping.rs`)
  compares every scalar variable at every statement of release builds
  with debug builds of 103 programs.
* **Leaving out unused asm routines** (`[kit] strip`): a routine is the
  text from its `;@` contract to the next contract. It is kept when
  anything kept names one of its labels (global labels, `.local` labels,
  EQUs) in any form: instructions, `dw`/`db` tables, EQU expressions,
  every `;@` line other than the contract signatures (records with
  `fn<...>` fields, patches, hooks), compiled code, the runtime and every
  line outside a routine. A routine that falls through keeps the next one;
  data is only left out inside a dropped routine's range; a routine with
  conditional assembly, macros, `org`, includes or unbalanced `rept` is
  never left out. Analysis is in zxc (`crates/zxc/src/strip.rs`), not the
  assembler: left-out lines are commented out of the generated text.
  Opt-in, `[kit] strip = true`: off by default for every project, because
  tools call routines by name that the program never references (the
  AI's `call_routine`, zx-unit; on by default the ferrite-ai test calling
  a project routine `is_even` failed), and asm-only projects (Glimmerwood,
  the Kit 1 asm demo, Gauges, Vector) stay byte-identical.
* **Pasting asm routines in** (`;@ inline` or `;@ inline N`, N the byte
  limit, 16 by default): a compiled call to such a routine becomes its
  body (saving CALL and RET, 27 T) when the body, from the label to its
  one final `ret`, is plain instructions within the limit: local labels
  and local branches only, no other `ret`, no jump out, no data or
  directives, pushes and pops balanced, SP otherwise untouched, no
  `;@ patch` site, nothing addressing the routine's own labels. Registers
  follow the contract exactly as for a call. Local labels are renamed per
  copy; the peephole leaves pasted lines alone. Each copy is an inline
  site in the `.fdbg`: its rows are the routine's own source lines, and
  `DebugInfo::unwind` shows the routine as a frame of its own at the same
  PC. Release builds only (debug builds always call);
  `--fno-asm-inline` and `[kit] inline = false` switch it off; a routine
  every caller pasted in is then left out by `strip`. Kit 1 routines
  marked: `idle_halt`, `rand`, `mul8`, `cell_pix`, `cell_attr`,
  `bg_index`, `spr_old`, `spr_slot` (comment lines only; assembled bytes
  unchanged).

* **Differential testing of optimised BASIC**: `zxc differ --release`
  and the `generated_programs_match_zxbc` test compare release builds
  with zxbc too (before, debug only). A mismatch found that way (seed
  5266) was a frontend rule, not the optimiser: zxbc computes MOD by a
  constant power of two on Byte and Integer as a mask (-201 MOD 4 = 3)
  and division by the constant 2 as an arithmetic shift (-3 / 2 = -2);
  zxc follows (rule test `power_of_two_mod_and_halving`). A second
  (seed 1143, debug profile): in zxbc `0 <= c` and `0 > c`, where `c` is
  an `=` of 16- or 32-bit operands, give `c` and `NOT c` rather than
  comparing the 0/1 result with 0 (byte equalities, `<>` and the other
  orders behave normally; `+ 0` and `* 1` around `c` fold first); zxc
  follows, observed by running zxbc only (rule test
  `zero_against_a_wide_equality`).

### M3 decisions, second part (2026-12-06)

Chosen from the exact profiler (`ZXC_PROF=... cargo test -p zxc
--release --test bench -- --ignored profile`) on the slowest-ratio
programs, kept only when the suite's geometric mean improved; each new
pass has a `--fno-` switch and is in `ZXC_ABLATE`.

* **Runtime**: decimal output converts 16-bit values by subtracting
  powers of ten (no division; `__zxc_utoa16`, also the 32-bit `utoa`
  below 65536); PRINT draws a character from the ROM font straight to
  the screen when no INVERSE/OVER/colour masks apply (eight rows
  unrolled, the attribute once), and sends digits and printable string
  characters there without the control-code dispatch; `__zxc_udiv16`
  divides by a byte with the remainder in A (8 steps when the dividend
  is a byte too) and by a word in 8 steps (the quotient is a byte);
  `__zxc_umul16x32` multiplies a byte at a time, unrolled. Output stays
  identical to zxbc in the differential tests.
* **Instruction selection**: 32-bit shifts by a constant inline (byte
  moves, then at most 7 bit steps); 16-bit shifts by 7 through A and the
  carry; `add hl,hl` for left shifts unless shifting in place elsewhere;
  adding whole pages changes the high byte only; in-place results and
  byte loads and stores use a pair that holds nothing live rather than
  evicting HL; a word in HL stored through another pair moves to DE
  first; a branch on a 0/1 byte tests it where it is (`inc r / dec r`),
  before the block-end copies take registers.
* **Narrowing** also sinks extensions below `and`/`or`/`xor`/right
  shifts and compares in bytes or unsigned when value ranges (from
  masks, extensions, shifts, unsigned division and remainder) allow.
* **Sinking** (`passes/sink.rs`): a pure computation moves to just
  before its first use within its statement, never past a call, asm,
  the branch's comparison or a `dbg.value` of its own variable, and only
  while its operands stay live anyway (one dying operand may come along
  when the result is as wide); its `dbg.value`s move with it, so a
  statement start sees the same bindings. `*g++` then loads before the
  increment, which works in place.
* **Value numbering** (`passes/gvn.rs`): constant chains reassociated
  through a sum used once (a chain whose steps are all used, like an
  unrolled `p += 1`, stays step by step); `(a as int) op (b as int) != 0`
  as `a op b` and a branch on `a && b` / `a || b` as two branches with
  `b` computed in the second block (BASIC's `AND`/`OR` of comparisons);
  common subexpressions over the dominator tree, but cheap ones (casts,
  adds, compares, address arithmetic) only within a block, since keeping
  them live across blocks costs a register or a spill; a load reuses a
  value stored or loaded at the same address in the block or a chain of
  single-predecessor blocks, unless a store that may overlap (distinct
  globals and slots, and disjoint offsets from one base, do not), a call,
  an intrinsic or asm intervenes. Volatile accesses and absolute
  addresses are never forwarded. BASIC's GOSUB return stack in straight
  code folds away entirely (bm5).
* **Full unrolling** (`passes/unroll.rs`): a rotated loop with one latch
  that is also its only exit, no calls or asm, a counter starting at a
  constant, stepping by a constant and compared with one, running 2 to 16
  times and at most 128 instructions in all, is copied per iteration;
  the counters fold away. This is what brings crc16 within 1.5x of the
  asm (which uses DJNZ): eight copies of the bit step. Copies keep their
  source lines (the loop's test line is hit fewer times; the stepping
  test compares only lines hit equally often).
* **Live-range splitting** (`passes/split.rs`): a value an inner loop
  carries without using it is written to a frame slot before that loop
  and read back after it (new block parameters where the two meet), when
  the inner loop has more than 6 bytes live, is entered only on some
  iterations of its outer loop (the entry block does not dominate the
  outer latch), and the outer loop has at most 6 bytes live. The value
  then gets a register in the outer loop (sieve's `i`: 1.61x -> 1.41x
  the asm). Inside the inner loop the debugger shows it optimised out.
  `i1` values are never split (no memory form).
* **Backend fixes**: an `i1` live out of its block is materialised, not
  kept only in the flags; a branch's condition is tested before the
  block-end copies (which may then take A); a value written to its own
  memory home in a parallel copy counts as there (a later copy may take
  its register); a byte spilled through A shows in memory only once
  written. All four were latent and surfaced with the new passes (fuzz
  seeds and the stepping test).
* Code size grows where loops are unrolled (crc16 121 -> 260 bytes,
  bas/tilemap 443 -> 575 with and without `--fno-unroll`);
  there is no size-optimising profile yet (`opt = size` of section 6 is
  not implemented), so `--fno-unroll` is the way to keep loops whole.

### M5 decisions (implementation, 2026-12-07)

The source-level debugger and profiler of section 7. Progress and the
remaining items are in PROGRESS.md, "M5".

* **One engine, no UI.** `crates/zxdb` holds every source-level rule:
  breakpoints by file:line, conditions, data breakpoints, steps by line,
  stop classification, the call stack, values, the mixed view and the
  profile. The studio's emulation thread owns one (it runs the machine),
  the Source tab owns another for inspection only (pure functions of the
  published registers and 64K image, so browsing never stops the
  machine), and `ferrite-ai` one per workspace. No LSP or DAP; the
  requests are DAP's shape (set breakpoints per source line with a
  condition, data breakpoint, next / stepIn / stepOut / stepBack,
  stackTrace, scopes, variables, evaluate; stop events with a reason), so a
  DAP adapter can wrap `Engine` unchanged.
* **Breakpoints by line.** A line resolves to all its statement starts
  (code duplicated by loop rotation or inlining has several). A line with
  no code moves to the next one with code (up to 50 lines on); a
  function's first line goes past the prologue. One breakpoint per line.
  When the debug info changes (live reload) breakpoints are resolved again
  by file:line; data breakpoints are dropped (addresses move).
* **Conditions run in the emulator.** Written in the language of the
  line's file. `zxc-debug::expr` types the expression with the variables'
  locations at each site and lowers it to `zx::Condition` text: statics as
  `peek`/`wpeek`, frame slots through IX or SP plus the offset,
  registers by name. C uses 16-bit `int` with the usual conversions and
  wraps (masks) like the target; BASIC arithmetic is exact (no wrap: the
  question asked is mathematical); Fixed is a 32-bit integer (literals
  scaled by 65536). zx keeps one condition per address: conditions that
  share an address (two lines' code, an asm breakpoint from the Debugger
  tab) are ORed. zx reads a parenthesised group starting with a register
  pair, or a lone number, as a memory read, so lowered groups are written
  `(0 + ...)` and ORs `(0 || ...)`. Float and string conditions are
  "host" conditions: the machine stops at the address, the engine
  evaluates and resumes inside the same frame loop (no round trip to the
  UI; one stop per hit). Test: a condition false five times gives exactly
  one machine stop.
* **Steps by line** use `Machine::run_to_points` (the instruction at PC
  runs first; interrupt routines run through). Over: the statement starts
  of the function and its callers, each conditioned on the canonical frame
  address (from the unwind rows, `IX/SP + offset >= CFA now`) so a
  recursive call does not stop it; into: the starts of every other line,
  and of the same line only in a deeper frame; a statement of the same
  line in the same frame (a `for`'s increment, `a: b` on one line) is not
  a new line. Out: the return address found by unwinding, with SP at or
  above the caller's; out of an inlined call: the statement starts
  outside the inline site. A stop in the middle of a line (after out) is
  reported as such.
* **Step back by line** replays from the debugger history (150 frame
  states, about 3 s, kept while a debug tab is visible) on a scratch
  machine to find the last statement start of another line (or of the
  same line in another frame) before now, then goes there with the
  existing instruction-exact `go_to_instruction`. Limits: only as far back
  as the history; it is instruction step back underneath, with the same
  caveats; a C interrupt routine's lines are lines like any other (a step
  back can land in one).
* **Data breakpoints** are watchpoints over a variable's bytes
  (`address_of`); a local's address is the one it had when set; the stop
  names the line that wrote it and the old and new values.
* **Honest values.** A value the debug info has no location for is
  "optimised out here"; register-held values of outer frames are
  "optimised out in this frame" (the unwinder does not track callee-saved
  registers); nothing is guessed. The stepping test runs through the
  engine: debug vs release builds of the corpus, 103 programs, 2349 values
  compared, 933 optimised out, none wrong. BASIC: names are case
  insensitive, `s$` finds the string `s`, BYREF parameters read through.
  A `;@ var` that C or BASIC binds as `extern` keeps its record type (it
  showed as UByte before; debug info only, the tapes are unchanged).
* **Profiler.** S1's recording with `PerfConfig::profile`: per address,
  T-states and executions, and per frame a call tree from a shadow stack
  (`PerfFrame::profile`/`calls`); recording never changes emulation (the
  zx test runs with the profiler on). A line's time is the sum of its
  addresses, its executions the count at its statement start; a
  function's self time is by address range, its inclusive time from the
  call tree (recursion counted once). A routine running when recording
  began (the main loop) or jumped to has no call, so its inclusive time
  is unknown and shown as such, not as its self time. Every recorded
  frame sums to `t_end - t_start`, the machine's T-states (tests in zx,
  zxdb and the studio); interrupt routines are marked. The heat map uses
  a log scale (the idle HALT would wash out the rest).
* **Studio.** A Source tab (bottom dock; Debug menu "Source (C,
  BASIC)"): run/pause, step into/over/out/back, run to the clicked line,
  the file with a click-to-toggle breakpoint gutter, the current line and
  the heat map (T-states and executions per frame per line), the mixed
  view of the current function (scrolled to the PC), the call stack with
  arguments (a click selects the frame), locals, globals and watches
  (expandable records, arrays, pointers), hover values, breakpoints with
  editable conditions and hit counts, data breakpoints, the profile by
  function and line and a per-frame strip. The code editor (Assembler tab)
  gets the breakpoint gutter and the current line for the project's files.
  Commands are `Command::Source`, the state `Status::source`; the build's
  debug info is sent on every build (live reload included). Asm
  breakpoints of the Debugger tab and source breakpoints are merged per
  address. Visual tests: `--open-window source-break=FILE:LINE`,
  `source-if=COND`, `source-after=N`, `source-profile[=N]`,
  `source-watch=EXPR`, `source-mixed` (with `project-run`).
* **AI tools** (with PERF.md section 7): the `performance` tool stays
  PERF.md's; M5 extends existing tools: `debug_run` takes `file:line`
  breakpoints with conditions in the source language and watches by
  `variable`; `step` takes `line: into|over|out`; `disassemble` takes
  `source: true` (the mixed view; the address may be `file:line`);
  `frame_budget` takes `by_source` (functions and lines); a new
  `variables` tool reads names and expressions (frame, globals, the
  stack). Stop reports give the line, its text, the variables on it, the
  call stack and the locals.
* **zxbc `.dbg` import** (`zxc_debug::zxbc::import`), clean room: written
  from the `zx-source-debug` format's public description only; no zxbc
  source or installed package file was read. zxbc 1.19.0 (the fallback's
  version) writes no `.dbg`, so the tests use hand-written files; the
  mapping: statements to line rows (columns 1-based, ends exclusive; extra
  ranges from `addressToStatement`), callables to functions with
  `prologue_end` at the body, IX frames to unwind rows (return address at
  `returnSlotOffset`), variables by zxbc type name (unknown types are
  skipped, never guessed), arrays to their bounds, `byRef` to pointers,
  call sites. Not wired to a build yet (nothing produces the file).
* **Not done in M5:** banked code (flat addresses only; pages are
  ignored), editing values from the Variables view, hover in the code
  editor (it is in the Source tab), the compiler's static per-line
  estimate next to the measured one, PGO.

### M6 decisions (implementation, 2026-12-07)

BASIC B2, own Float, C additions, Kit records in BASIC and the debugger
for all of it. Progress and the remaining items are in PROGRESS.md, "M6".

* **Float is a memory object.** A Float is 5 bytes in the ROM's format;
  its IR value is the address of the 5 bytes (a variable, a constant in
  the program's data, or a temporary of the statement). Float arguments
  pass the address (the callee copies); a Float FUNCTION result goes to an
  address the caller passes last. Runtime routines take `(dst, a, b)`
  addresses. Coordinates, indexes and other integer uses round or floor
  as zxbc does (`INT` floors; graphics coordinates round to nearest, as
  the ROM's).
* **Float arithmetic: the ROM calculator, or our own.** By default
  `fcalc.asm` calls the ROM's calculator at run time (no ROM code is
  bundled). `[compile] float = "own"` links `fown.asm` instead for
  `+ - * /`, negation and comparisons: a clean-room implementation that
  is bit-exact with `zx-romfp` (our model of the ROM's arithmetic,
  checked against the ROM): 1,020,000 random operations, 0 mismatches
  (`zxc-rt/tests/fown.rs`, ignored test `fown_million`; 300,000 in the
  default run), 2.0-6.0x faster than the ROM. 1,535 bytes and 16 bytes of
  scratch. The ROM's own rules are kept, e.g. integers in the small form,
  -65536 as the ROM gives it. The rest of Float (`fmath.asm`: SIN COS TAN
  ASN ACS ATN LN EXP SQR, `^`, VAL, STR$, PRINT of a Float) always uses
  the ROM: these are not hot in games and their exactness is the ROM's
  own.
* **Float under a Kit map.** A Kit map that places EQUs inside the
  system variables ($5C00-$5DFF) breaks the ROM calculator. Then Float
  arithmetic without `float = "own"` is a build error naming the first
  clashing EQU (`MIRROR_BUF equ $5B00 (... bytes, Kit module core)`) and
  the fix; with `float = "own"`, the Float operations that still need the
  ROM (list above) are an error listing the ones used.
* **Fixed (16.16)** divides exactly (a 32-bit quotient of the 48-bit
  dividend, not a reciprocal), prints the exact decimal (as zxbc), and the
  debugger shows the exact decimal (`zxc_debug::fixed_text`).
* **zxbc's rules where they differ from the ROM's**: VAL uses the ROM's
  VAL (calculator literal $1D) so its result is the ROM's; `ON x GOTO /
  GOSUB`: 0 takes the first label, past the list it goes on (zxbc);
  `READ` after the last item starts again at the first, an item of the
  other kind reads as 0 or "" (zxbc). DATA is one table of tagged items
  (`bdata.asm`); `RESTORE label` sets the pointer to the label's item.
  Constant expressions fold with zxbc's types: a decimal literal is
  Fixed when it is a fraction between -32768 and 32767; PI, a maths
  function, VAL or CAST to Float of constants is Float; an operator or
  ABS on constants makes a new number typed by its value, like a
  literal, even from Float operands (`PI / 7 + n`, `-SIN(200) + n` and
  `ABS(PI) + n` are Fixed sums with an Integer n, `SIN(200) + n` a Float
  one). INT is always a Long, also of an integer or a constant
  (`-INT(b)` of a UByte 150 is -150, `SGN(f) - INT(44688)` is -44689).
  A constant assigned to a Float keeps its exact value. (These four
  were found by `zxc differ --fuzz-float`.)
  Not copied: zxbc's optimiser regroups the constants of a Float product
  (`(n * PI) * (m * PI)` becomes `n * m * PI²`, which can change the last
  bit); zxc computes in the order written, as the ROM's BASIC does. `LBOUND`/`UBOUND`, `CAST` as documented. Optional parameters
  (`= value`) come last and are filled at the call.
* **Records.** `TYPE` (documented Boriel syntax; zxbc 1.19 rejects it,
  so it is a zxc extension in practice), arrays of records, records in
  records, `name AS T PTR` (zxc-only: a typed address; `p.x` reads
  through it), `FUNCTION f() AS T PTR`, records passed by reference.
  Copying a record (`s = t(1)`) is Boriel's value semantics; copying one
  reached through a PTR (`s = kit_spr_slot(i)`, `s = p`) is an error
  naming the fix (ERGONOMICS F8: the copy would leave the Kit's record
  unchanged in silence).
* **zxc extensions** are reported by `zxc check --compat` with Z codes:
  Z0101 TYPE, Z0102 PTR, Z0103 DECLARE EXTERN, Z0104 CONTRACT, Z0105 a
  String passed for a text (`ptr`) parameter. They are notes, not errors
  (zxc builds them); zxc's own library code (`zxc/arc.bas`) is not
  reported.
* **Kit bindings for BASIC** (refines M5): `;@ struct` records become
  `TYPE kit_*` with padding fields `_padN` where the record has gaps (a
  test compares every generated TYPE's offsets with its `;@ struct`);
  `ptr<record>` results and fields are `T PTR`; `;@ var name:T[N]`
  tables are BASIC arrays (`DECLARE EXTERN kit_act(0 TO 5) AS kit_actor
  AT "act"`), and `;@ var name:T[N] at LABEL` places a table at an EQU
  (`;@ var spr:sprite[SPR_SLOTS] at SPR_TAB` gives `kit_spr(i).x`).
  `;@ var ... readonly` / `;@ internal` are accepted. Declarations inside
  an assembly-time `IF`/`IFDEF`/`IFNDEF` block that the configuration
  leaves out are not bound (`spr2_mblit` exists only with `SPR_MIRROR`).
* **Address parameters (ERGONOMICS F2, BASIC side).** For a contract
  input of type `ptr`: an array's name passes its first element's
  address (`kit_sfx_play(sfxZap, 1)`); a non-constant UByte/Byte value
  is an error naming the fix (`play: effect is an address, and b is a
  UByte (its first byte); write @b`); UIntegers and constants pass.
* **Text (ERGONOMICS F9).** Every heap string has one spare byte after
  its characters (`str_new` and append allocate it: 6 T, no other
  string operation changes). A String passed to a Kit text parameter goes
  through `__zxc_str_text`, which writes the 0 into that byte and gives
  the characters' address (about 60 T, no copy; "" gives a static empty
  text). Writing the 0 on every allocation instead cost 48 T each and made
  the `strings` benchmark 1.75% slower. Constant text (literals, `CHR$`
  of constants, joined) is 0-terminated static data passed as `ld
  hl,text` (10 T, no heap). Plain string literals keep their layout (no
  extra byte).
* **Bit tests (ERGONOMICS F3, BASIC side).** In a condition, a logical
  `AND`/`OR`/`NOT` with a constant single bit (a power of two from 2 up)
  whose other operand is not already 0/1 (a comparison, a logical
  operation, 0 or 1) gives a warning naming `bAND`/`bOR`/`bNOT`. The
  demos and `games/dodge` stay silent.
* **Graphics: user decision, 2026-12-07.** PLOT, DRAW (lines and arcs),
  CIRCLE, POINT, ATTR and SCREEN$ are built on the Kit's pixel routines
  (`games/kit/pixel.asm`: `gx_plot`, `gx_xplot`, `gx_unplot`, `gx_point`,
  `gx_line`, `gx_circle`), linked automatically into any BASIC program
  that draws (with or without `[kit] modules`, in every profile; unused
  routines are stripped; its 1,280-byte table is zeroed BSS, 256-aligned)
  under a thin BASIC layer (`zxc-rt/asm/bgfx.asm`). **Default: the fast
  Kit pixels. `--sinclair`: the ROM's pixels exactly, as an option.**
  Programs that rely on the ROM's exact pixels, such as POINT tests after
  DRAW, should use `--sinclair` (`zxc --help` and `zxc check --compat`
  say so).
  - Coordinates: origin bottom left. Default: zxbc's 192 lines (0-191);
    `--sinclair`: the ROM's 176 (0-175). Numbers with a fraction round to
    nearest.
  - Colour: the statement's colour items are temporary (as the ROM's
    CLASS-09: MASK_T, P_FLAG), and every touched cell's attribute is set
    as the ROM's PO-ATTR does (ATTR_T with MASK_T, INK 9 / PAPER 9). This
    is the ROM's behaviour in both modes; zxbc overwrites the whole
    attribute (a PLOT on a red-paper cell makes it white paper in zxbc,
    not in zxc or the ROM).
  - OVER 1 flips, INVERSE 1 clears, both together leave the pixel (the
    ROM's); COORDS ($5C7D) is kept up to date.
  - Off the screen: report B (Integer out of range), as the ROM. Default
    mode checks before drawing (nothing is drawn); `--sinclair` stops
    where the ROM stops (the part already drawn stays). zxbc ignores such
    statements in silence.
  - Lines: default `gx_line` (Bresenham from the upper end, error from
    half the larger distance). It picks other pixels than the ROM's
    DRAW-LINE where the error ties: 15 of 96 random lines differed by one
    pixel at a tie (zxbc's own lines differ from the ROM's on 31 of 96).
    DRAW never changes its start pixel (the ROM's rule; `gx_line` draws
    both ends, so the start is restored). `--sinclair` runs the ROM's
    DRAW-LINE algorithm in our runtime (`__zxc_gdraw_s`, pixel-exact, also
    under the kit and bare profiles).
  - Circles: default `gx_circle` (midpoint), COORDS afterwards (x + r,
    y); `--sinclair` calls the ROM's CIRCLE (pixel-exact; needs the ROM's
    system variables, so under a Kit map that overwrites them it is a
    build error).
  - Arcs (`DRAW x, y, a`): default zxc's own polyline (`zxc/arc.bas`,
    linked only when used: 4-252 segments of about 3 pixels from a Fixed
    rotation, each a `gx_line`), every pixel within 1.6 of the true arc
    and both ends exact; `--sinclair` calls the ROM's DRAW (pixel-exact).
    The polyline is all Fixed, with its own sine (a 7th-order polynomial,
    about 1/10000): the ROM's SIN/COS/SQR cost more than the drawing (the
    arc benchmark went 145 -> 23 million T, zxbc 73, the ROM 95). Fixed
    multiplication is four 16 x 16 partial products (`__zxc_fixmul`,
    zero halves skipped), no longer 32 shift-and-add steps: same results
    (zxc-rt `fixed_multiply` checks the rounding rule), at most 4,127 T
    where it took about 14,900 T.
  - POINT/ATTR/SCREEN$ need `#include <point.bas>` / `<attr.bas>` /
    `<screen.bas>` as in zxbc (our own one-line modules), or `--sinclair`.
    SCREEN$ compares with the font at CHARS (codes 32-127, also inverse).
  - `--sinclair` is also zxbc's: array and string base 1,
    case-insensitive names, POINT/ATTR/SCREEN$ built in. zxbc's own
    `--sinclair` keeps 192-line graphics; zxc's makes them the ROM's.
* **Library includes**: `<point.bas>`, `<attr.bas>`, `<screen.bas>`,
  `<keys.bas>` (GetKey, GetKeyScanCode, MultiKeys, KEY* scan codes),
  `<string.bas>` (left, mid, right, UCase, LCase) are zxc's own modules
  written from zxbc's public documentation only (clean room).
* **C varargs** (replaces section 4's "Default ABI", where varargs were
  to be pushed right to left): the
  caller stores the promoted variadic arguments one after another, at
  increasing addresses, in a block of its own frame (int and pointers 2
  bytes, long 4, structs their size); the callee gets the block's address
  as a hidden last parameter (after the named ones; a struct-return
  pointer stays first), 0 when there are none, shown by the debugger as a
  local named `...`. No backend change. `va_list` is `unsigned char *`,
  `va_end` does nothing, `va_copy` is an assignment; `va_arg` of
  char/short warns (promotion), of void/array/function/incomplete types
  is an error. A variadic asm routine's `__contract` lists the pointer as
  its last parameter (as `stdio.h` does).
* **stdio**: two runtime modules so `sprintf` alone does not link PRINT:
  `stdfmt` (sprintf, vsprintf, snprintf, vsnprintf and the formatter, 872
  bytes + 35 zeroed) and `stdio` (printf, vprintf, puts, putchar through
  BASIC's PRINT runtime, 66 bytes; printf links bprint and bnum: a
  plain program is 52 bytes, sprintf-only 942, printf 2018). printf and
  puts start like a PRINT statement (temporary colours reset), putchar
  continues the current one (AT/INK sequences one character at a time);
  `\n` is 13 except as a control code's parameter. Conversions d i u x X
  o c s p %, flags `- 0 + space #`, width and precision (also `*`),
  lengths h hh l j (z t accepted). `%p` is `0x` and 4 hex digits, `%s` of
  NULL is `(null)`; no %f/%e/%g/%n; not reentrant (not from interrupts).
  snprintf returns the full length. 306 random sprintf calls match glibc.
* **C bit-fields**: SDCC's Z80 layout (measured): from the lowest bit; up
  to 8 bits never cross a byte; 9-16 bits start on a byte in a 2-byte
  unit, 17-32 (long) a 4-byte unit; a narrow field may share a wide one's
  last partial byte; `:0` ends the byte; union bit-fields start at bit 0.
  Plain `int` bit-fields are signed (gcc's choice; SDCC's are unsigned).
  Values promote as C says (narrower than 16 bits or signed 16: int;
  `unsigned :16`: unsigned int; long of 17+ bits: long). `&` and `sizeof`
  of a bit-field are errors. Debug info: `Type::BitField { ty, bit, bits
  }` (JSON kind `"bitfield"`), shown as `unsigned int:3`; watches and
  conditions extract the bits (sign-extended); no debugger writes to a
  bit-field yet.
* **C designated initialisers**: C11 6.7.9 in full (`.m`, `[i]`, nested
  `.a.b[2]`, positional items continuing after a designator, a later
  braced item overriding earlier ones for its sub-object, a union holding
  the member named last, arrays sized by the largest index); GNU ranges
  `[a ... b]` are an error. Anonymous struct/union members initialise as
  one member (fixing their earlier flattening).
* **C float: not in zxc (decided at M6).** The 5-byte ROM format is not
  IEEE 754 (precision, range, no Inf/NaN/subnormals, rounding), so C
  results would differ from gcc and the differential corpus and fuzzing
  would no longer hold; a real IEEE soft-float runtime with promotions,
  `%f` and debugger display is not cheap. `float`, `double`, floating
  constants, `long long`, complex types and VLAs are errors that say what
  to use instead (no longer "planned"). BASIC keeps Float.
* **M6 / M6.5 split (coordinator, from the user's adoption of the
  ERGONOMICS.md top 10, 2026-12-07).** M6 owns: #3 (BASIC logical
  AND/OR/NOT on a bit constant), #8 (Kit tables as typed arrays, TYPE
  padding, the `ptr<record>` copy rule), #9 (text without tricks), the
  BASIC side of #2 (the address rule) and the `check --compat` report of
  zxc-only constructs (bug 4). M6.5 (a short ergonomics pass straight
  after M6, before M7) gets the BG-task items: #1 (rest: optional extra
  outputs), #2 (C side and the generated array declarations), #4 `;@
  internal` hiding, #5 named constants (incl. `KIT_TXT_*`), #6 `;@ doc`
  and hover, #7 diagnostics that name the fix, #10 `kit_setup` /
  `kit_start` / `kit_frame_begin` / `kit_frame_end`, the cheap F12-F21
  items, and checking LPRINT/LLIST/COPY under the rom profile.

### M6.5 decisions (implementation, 2026-12-07)

The rest of M6's B2, then the ergonomics pass. Clean room as before:
zxbc was run (target/zxbc-venv), never read.

* **Array descriptors.** An array with run-time bounds is reached through
  a descriptor: `[data:u16][dims:u8]` then `[lo:i16][count:u16]` per
  dimension (at most 4 dimensions). An array parameter (`a() AS T`) holds
  a descriptor's address: the caller passes a constant descriptor next
  to a global array, one built in its frame for a local array, or a
  dynamic array's own. Element `a(i, j)` is `data + ((i - lo0) * count1 +
  (j - lo1)) * size`; no bounds checks yet (`checks` could add them).
  Array parameters are always ByRef, as zxbc requires ("Array parameter
  'y' must be passed ByRef"; zxc: "leave out BYVAL"); LBOUND/UBOUND read
  the descriptor, dimension 0 is the number of dimensions (zxbc's
  answer). ASM and CONTRACT routines take no array parameters (an
  error; pass `@a(lo)` instead).
* **Dynamic arrays are a zxc extension (Z0107).** zxbc 1.19 has none
  ("Array bounds must be constants"; REDIM and ERASE are undeclared
  functions). zxc follows FreeBASIC: an array DIMmed with run-time
  bounds, or `DIM DYNAMIC a(...)`, is a descriptor whose elements are on
  the heap, zeroed when the DIM runs (a DIM run again starts afresh);
  `REDIM a(...)` makes new zeroed elements, `REDIM PRESERVE` keeps the
  old ones in their order in memory (as many as fit; for more than one
  dimension that is not their positions) and zeroes new ones; `ERASE`
  frees them (strings too). A local dynamic array is freed when its SUB
  returns. Out of memory: no elements (data 0; `checks` reports it), as
  the heap does elsewhere. REDIM/ERASE of an array parameter is an error
  (its bounds are the caller's).
* **GOSUB inside a SUB or FUNCTION is a zxc extension (Z0106).** zxbc
  rejects it ("GOSUB not allowed within SUB or FUNCTION"). Each
  activation has its own return stack in its frame (32 deep), so
  recursion works; in a SUB, RETURN with a GOSUB pending goes back after
  it, otherwise it leaves the SUB; in a FUNCTION, `RETURN value` always
  returns from the function.
* **Optional ByRef parameters** take zxbc's rule: the default is passed
  by reference, so a call that leaves the argument out needs a variable
  as the default (`BYREF b AS UByte = g`); a constant default is an
  error that names both fixes. Optional parameters of CONTRACT routines
  are filled at the call like any other.
* **LOAD/SAVE/VERIFY** (CODE [start[, length]], SCREEN$) call the ROM's
  SA-ALL ($075A) with the header the BASIC statements build (type 3,
  name padded or cut to 10, length, start, 32768; `""` loads the first
  CODE block; SAVE `""` is report F), so the prompt, "Bytes: name",
  BREAK and report R are the ROM's. zxc-rt module `tape`. zxbc 1.19
  prints the same prompt, but its blocks never pass SA-BYTES's entry, so
  the emulator's recorded tape cannot be compared with ours. In a Kit
  game they are errors that say why (the Kit owns the machine).
* **The ZX Printer (Z0108)**: LPRINT prints through stream 3 with RST
  $10, LLIST calls the ROM's LIST-ALL on the program in memory (a
  compiled program's loader), COPY is the ROM's COPY. Their output is
  compared with Sinclair BASIC's own statements on the emulated printer.
  zxbc 1.19 has none ("Undeclared function LPRINT"). Kit games: an error.
* **INPUT** is an identifier, as in zxbc (its INPUT is `input.bas`'s
  function); `INPUT a$` is an error naming `#include <input.bas>` and
  `a$ = input(n)`.
* **BASIC TYPEs in the debugger** are a Typedef named as the TYPE over
  the struct (and `T PTR` over the pointer), so the type reads `Pt`.

The ergonomics pass (ERGONOMICS.md's top 10 and the cheap F-items):

* **Extra outputs are optional** (F1). A contract's outputs after the
  first are trailing pointer parameters in C and trailing BYREF
  parameters in BASIC, and a call may leave any tail of them out
  (`kit_rand()`); BASIC reports the omission as Z0109 under
  `check --compat`. Outputs into a BYREF parameter, an array element or
  a run-time pointer compile (they were internal errors).
* **The contract language grows, the generated files follow.** `;@ doc
  TEXT` (parameter words, into kit.h/kit.bas comments and hover data),
  `;@ setup|start N [R=V]` and `;@ frame begin|end N` (step lines),
  `const NAME[:type] [V] [flag]`, `readonly [by R]` and `volatile` on
  variables and fields, nested arrays `T[A][B]`, `ptr<const T>`,
  `callback NAME(R=p:T, ...)` with `fn<NAME>` parameters, and `internal`.
  Types are read as words outside `<...>`, so `ptr<const T>` is one type.
  What a frontend needs beyond the declarations travels as hints in the
  generated files: `#pragma zxc internal|flags|readonly|absent|callback
  ...` in kit.h and `#pragma zxc_NAME = "..."` in kit.bas (zxbc ignores
  unknown pragmas). `absent` lists the routines and names of the Kit
  modules the game did not select, so a use of one says which module to
  add, once per module.
* **Internals** (`;@ internal`; 36 of Kit 1's routines) are declared after the
  public ones under `#ifdef KIT_INTERNAL` (C) and the same in kit.bas; a
  call without it is an error naming the routine as internal.
* **kit_setup / kit_start / kit_frame_begin / kit_frame_end** (F10) are
  generated routines (`build/kit-steps.asm`): the selected modules' step
  lines in their order (N), each a CALL with its register arguments, the
  last a JP. Unused ones are stripped. Cost: one CALL per wrapper.
* **`__at(ADDR)`, a zxc C extension**: `extern T name[N] __at(0xB700);`
  declares data at a fixed address, so the address is a constant in the
  IR and `kit_bg_map[r][c]`, `&kit_spr[3]` and `kit_spr[i].x` fold like
  the cast constants games wrote before. kit.h and asm.h emit it for every
  `;@ var` whose address the Kit's layout knows (EQUs and reserves); the
  project build checks each `__at` against the assembler's symbol and
  fails ("Kit binding") on a mismatch. It is an error on anything but an
  uninitialised `extern` object.
* **Typed callbacks and step lists.** `;@ callback act_fn(HL=actor:
  ptr<actor>)` makes `typedef void (*kit_act_fn)(kit_actor *actor)`, so
  a handler is `void on_actor(kit_actor *a)` with no cast; animation,
  path and wave step lists are `ptr<const anim_step>` etc., and asm
  data declared `;@ var gfx_x:anim_step[] readonly` is `const` in asm.h.
  asm.h may now name Kit records (it is generated after kit.h); a
  declaration it cannot type is a warning "(left out of asm.h)", not a
  silent drop.
* **Read-only state** (F13): `readonly by R` on a Kit variable or field
  is `const` in C and an error in BASIC, both worded "X is set by R;
  games read it" ("the Kit" without `by`). `by R` names the writer for the
  message only: `[kit] strip` does not count it as a use of R. Kit 2's
  actor `path`, `time`, `cmd`, `event` and the sprite extension's
  animation fields are read-only.
* **Names** (F12, F14): Kit variables bind lower case (`;@ var
  fr_task_tab:fr_task[N] at FR_TASK_TAB`); no Kit parameter, output or
  callback parameter may be a BASIC word or C keyword (a Kit test, not a
  silent rename). The debugger names a `;@ var` after its asm label
  (`SPR_TAB`, `FR_TASK_TAB`); kit.h's `kit_spr` is the C binding of it.
* **Diagnostics that name the fix** (F7, §3; every row has a test):
  * A Kit name from an unselected module: "X is in Kit module 'M', which
    ferrite-game.toml does not select: add "M" to [kit] modules", once
    per module at its first use; never an implicit variable or function.
  * Did you mean: a case-only difference, or an edit distance (an
    adjacent swap counts 1) of at most 1 for names of 4-5 characters and
    2 for longer ones; up to three ties in declaration order ("a or b").
    In C an undeclared call is then an unprototyped `int f()`, so one
    error, no cascade. A `kit_` name is never given DIM advice.
  * Arity errors show the signature (BASIC) or a note with kit.h's
    declaration and line (C); "1 argument".
  * Constant arguments of contract routines: out of range for an 8- or
    16-bit input is a warning ("300 does not fit colour (UByte, 0-255):
    it becomes 44"); breaking a `requires` is an error
    (`zxc_contract::broken_requires`); in C an integer for a pointer
    parameter or the reverse is an error naming the parameter.
  * Bit tests: BASIC warns on logical AND/OR with a `flag` constant
    (even one of value 1); C warns on `&`, `|`, `^` against `==`/`!=`/
    `<`... without parentheses.
  * Callbacks: BASIC checks `@name` against the callback's shape (a SUB,
    its parameters), a bare SUB name asks for `@`; 0 and variables pass.
    C's pointer warning names the parameter.
  * kit.h / kit.bas / asm.* outside a project build: "is generated by
    the project build: run zxc build on the folder with
    ferrite-game.toml", and nothing else. `zxc build DIR` exists for it
    (F18): the project build from the command line, files written as the
    studio writes them.
  * `'x' undeclared: it is in asm.h (generated from F.asm); add #include
    "asm.h"` when the name is in a generated header not included.
  * `zxc check --compat` (F17): one summary line per generated file
    (Z0100), then the game's own zxc-only uses (Z0105, Z0109-Z0112).
* **Record initialisers in BASIC** (a zxc extension, like TYPE in zxbc
  1.19): `DIM p(1) AS kit_path_step => {{KIT_PATH_VEL, 16, 0, 50}, {KIT_PATH_END}}`;
  a record is the list of its fields in order, nested records and array
  fields take their own lists, trailing fields may be left out (zero, as
  in C), address fields take a constant or `@name [+ k]`. Locals copy
  from a constant table, as local arrays do.
* **Code generation found on the way**: common subexpression elimination
  also shares "costly" values (a multiply by 16 or more or by a variable,
  divisions, variable shifts, 16-bit shifts left by 4 or more, and element
  addresses from them) by structural value number across blocks, which
  the demos' `kit_spr[i]` needed; the bench is unchanged. A C pointer
  difference by a power-of-two element size is an arithmetic shift, not
  a division call. A FASTCALL/STDCALL routine whose first stack
  parameter is a byte copied its static frame one byte late (the byte's
  home is the slot's high byte); the copy now starts at the block.
* **BASIC library includes** are found in any case (`<MemCopy.bas>`)
  and carry `#pragma once`.

### M7 decisions (implementation, 2026-12-07)

Optimiser II. Every optimisation is switchable (`--fno-NAME`,
`ZXC_OFF=a,b` in every build, `ZXC_ABLATE=1` in the bench); gains are
measured with the bench (T-states between the markers, 48K, interrupts
off), each when it was added and again by ablation of the final build
(the table at the end). Clean room as before: zxbc was run
(target/zxbc-venv), never read.

* **Inlining** (`inline`, zxc-ir passes/inline.rs). Compiled C and
  BASIC functions are inlined bottom-up over the call graph, before the
  per-function pipeline. Inlined: a function called once that can then
  be removed (file-local, address not taken, not named by assembler);
  bodies of at most 3 instructions always (they do not grow the code);
  up to 12 instructions anywhere and up to 40 inside loops while the
  copies that grow the program stay within 2% of its size (at least 48
  instructions: Swarm's 48K budget); a caller stops growing at 1,500
  instructions. Sizes are measured on cleaned-up copies (mem2reg and
  simplify). Never: recursion, inline assembler, interrupt handlers,
  STDCALL/FASTCALL, zxc's own library (`zxc/...`, stepped over by the
  debugger). An empty function that stays (exported, address taken, or
  a BASIC SUB) keeps its calls: a test harness or a breakpoint can stop
  at it (Kit's `finished()` sentinel; emptiness is judged on the
  cleaned copy, BASIC's `SUB f / END SUB` being a jump to its return
  until simplified; crates/zxc/tests/inline.rs). A function inlined at
  every call and removable is left out of release builds (zx-unit
  cannot call it there; debug builds keep everything). Debug info: each
  copy is an inline site (callee name, call location, parent site); the
  call stack shows the callee as a frame of its own with its variables;
  a breakpoint on a line whose code is all an inlined call stops at
  each copy's start. Knobs: `ZXC_INLINE_LIMIT=n` (bisection),
  `ZXC_INLINE_TRACE=1`, `ZXC_INLINE_GROWTH=pct`. A function with a loop
  of its own is not copied where the copy grows the code: its call costs
  little beside the loop (found by the final ablation: c/print's `putu`
  inlined twice cost 79 bytes and ran 0.3% slower, c/fill's `copy` 23
  bytes for 0.1%; the rule saves 99 bytes, geomean 0.9999x).
* **Jump threading** (simplify `thread_consts`): a block that only tests
  one of its parameters (`b(p): t = cmp ne p, 0; condbr t, x, y`, what
  `&&`, `||` and a returned truth value leave once inlined) is skipped
  by every edge that passes a constant: the edge goes to `x` or `y`
  itself. Only when nothing the block defines is used outside it.
  Found by the final ablation too: c/entities ran 4.5% faster with
  inlining off, its inlined `overlap()` storing 0/1 and testing it on
  each of 2,800 calls; with threading c/entities -7.2% (now 2.9% faster
  than without inlining), geomean 1.0020x, -20 bytes.
* **Self tail calls as loops** (`tailrec`), **tail calls** (`tail`:
  `call f / ret` as `jp f`, IX frames too, only for calls with nothing
  of the caller's on the stack) and **IPRA** (`ipra`: a call of a
  compiled function assumes only the registers the callee really
  changes, callees compiled first). With inlining, when added: geomean
  1.0052x over the suite.
* **Size profile** (`-Os`, `[compile] opt = "size"`): no unrolling,
  only inlining that shrinks the code. A program whose code and data
  pass the Kit's fast RAM gets "N bytes past $AEB0" with the remedies
  (was a bare assembler assert).
* **Compares against zero canonicalised** (simplify): unsigned `x > 0`
  is `x != 0`, `x <= 0` is `x == 0`, `x < 0` false, `x >= 0` true (both
  operand orders); the loop-idiom guard accepts `n != 0` as well as
  `0 < n`. When added: bas/sort -4.37%, c/sort_u8 -2.06%; geomean
  1.0018x.
* **Bytewise register allocation** (zxc-z80 isel; release builds):
  * `dead-regs`: a register holding a dead value is as free as an empty
    one for a value computed in place (stage 2's `spare`), except in a
    terminator (its arguments no longer count as uses while the edge
    moves place them) and except an operand of the instruction being
    lowered (a store's value may still be read after its result's
    register is written: found by the M6 fuzzer, seed 89). When added:
    bas/tilemap -22.3%, c/xorshift -16.3%, c/line -11.5%, bas/hist
    -9.7%, c/blit -8.9%; geomean 1.0225x. Cost: bas/bm7 +8 T a loop (a
    value rescued into DE and spilled anyway two instructions later;
    avoiding it needs a look at the register pressure ahead).
  * `bytes` (zxc-ir passes/bytes.rs): a 16-bit or/xor/and tree of
    zero-extended bytes, shifts by 8 and masks (the screen address
    `0x4000 | (y & 0xC0) << 5 | ...`) is computed byte by byte; the
    root becomes `zext hi << 8 | zext lo`. `known-bytes` (isel): bytes
    of 16-bit values fixed by their definitions (zext, `<< 8`, masks)
    are known; `x | y`, `x ^ y`, `x + y` whose bytes each come from one
    operand are two byte moves, and a `zext t` or `zext t << 8` used
    only there costs no code of its own (`Remat::Byte`, read where it
    is used; never a block parameter or branch argument, which may
    share a home). `next-use`: a byte load or store through a pointer
    goes through DE or BC when what HL holds is needed sooner; among
    live values the register given up is the one needed last (Belady);
    a value only later blocks use, with no register there, is not
    copied to a spare register (it goes to its home anyway). When
    added: c/line -17.6%, bas/line -16.1%, c/print -9.2%, c/blit -6.4%
    then -14.0% more (Belady), bas/entities -4.0%, bm5/bm6 -3.7%;
    geomean 1.0149x, then 1.0074x.
* **Superoptimised peephole** (`no_borrow`, zxc-z80 peep.rs):
  `sub 0 / ld a,r / sbc a,K` (K a constant or a register) is
  `ld a,r / sub K`: `sub 0` leaves no borrow, so the `sbc` is a `sub`
  with the same result and flags. A 16-bit compare with a constant
  whose low byte is 0 (`hl < 768`) becomes the high bytes' alone, the
  low byte's load then dead. Proved by running both sequences on the
  Z80 core for every value of the registers they read and a spread of
  incoming A and flags, undocumented flag bits included
  (crates/zxc-z80/tests/superopt.rs, over 1.5 million cases, 0.1 s).
  -60 bytes over the suite, geomean 1.0003x.
* **PGO** (zxc-ir passes/pgo.rs). The profile is a text file: `# zxc
  profile 1`, `total T`, `fn NAME T`, `line FILE LINE T` (T-states,
  inclusive through inline sites; sorted, so deterministic). Written by
  `zxc run --profile-out FILE` or the studio profiler's "Save for
  compiler" (`[compile] profile` in the project, else
  `profile.zxcprof`); used by `zxc --profile-use FILE` or `[compile]
  profile = "file"` in release builds (an input of the build: a changed
  profile rebuilds). Hot means at least 5 per mille of the total. With
  a profile, a call that grows the code is inlined only on a hot line
  (measured heat replaces the loop depth), and a function that never
  ran is not unrolled. Same profile, same program; results never change
  (crates/zxc/tests/pgo.rs). On the bench, each program with its own
  profile: no measurable gain (c/line -0.02%; the suite's hot code is
  already inlined by the loop rule); kept for games, whose cold code is
  most of their size.
* **Float demotion** (BASIC, zxc-basic demote.rs and lower.rs; release
  builds; `demote`): a FOR loop over a Float variable (global or local
  scalar, not volatile or external) with whole constant start, end and
  step (|x| <= 65536, step != 0) runs on an integer (u16 if it never
  goes below 0, else i16). Proof per loop at compile time: the loop's
  own Float operations (the constant stores, the compare, the add at
  NEXT) are simulated on zx-romfp, and every value the counter takes,
  the exit value included, must be exactly the normalised whole number
  zxbc and zxc write; every Float test must agree with the integer
  test. General rule, a unit test: whole numbers within +-(2^31-1) add,
  subtract, multiply, negate and compare exactly in the ROM.
  Write-through: after every step the Float home is rewritten
  (`__zxc_ffromu16`/`__zxc_ffromi16`, exhaustively equal to
  `__zxc_ffromi`, at most 463 T), so memory, PRINT, SUBs reading a
  global, END or GOTO out of the body and the debugger see the Float
  loop's bytes (never "optimised out", never stale). Refused: a body
  that assigns the counter (LET, READ, nested FOR, DIM, ByRef argument)
  or takes `@counter`, has inline asm, GOSUB/ON GOSUB or a label jumped
  to; for global counters, any call when the program has asm in a
  function, or when a SUB or FUNCTION writes that name, or when the
  callee is not plain BASIC. In the body `+`, `-`, `*` and compares of
  counters and whole constants stay integers while the range allows.
  bas/floatloop 10,853,352 -> 599,658 T (18.1x), -156 bytes (zxbc -O2
  12,145,294 T); no other bench program has a Float FOR counter. Not
  done: writing the home only at loop exit (it needs a proof that
  nothing in the body can stop the program or read the home), counters
  that are not FOR counters, fractional or variable bounds, Fixed
  counters.
* **BASIC compatibility found on the way** (each settled by experiment
  with zxbc 1.19 and kept in basic_oracle.rs):
  * `<<` and `>>` are SHL and SHR (zxbc's output is byte-identical).
  * zxbc gathers the constants of a Fixed or Float sum or product one
    level down, folded as Python folds them: `(a * c1) * c2`,
    `c1 * (a * c2)` (either order) are `a * (c1 * c2)`;
    `(a + c1) + (b + c2)` is `(a + b) + (c1 + c2)`. Not `-` or `/`, not
    deeper (`((a * c1) * b) * c2` stays), not through an inner sum or
    product of another type (`(n * 3) * 0.1`, n an Integer). Fixed
    multiplication rounds and wraps, so this shows; zxc does the same
    (`--fuzz-float` seed 2028). Integer sums and products are left
    alone; with an overflowed byte constant zxbc's result is unexplained
    (`b * 16 * 16` prints 1 for b = 1 UByte) and not copied.
  * A FOR with constant bounds that cannot run is left out, start
    assignment included, unless its body has a GOTO or GOSUB at any
    depth (then the counter gets its start; not for ON ... GOTO, EXIT
    FOR, END, RETURN or a call).
  * zxbc 1.19 does not test a Float in `IF f THEN` (`DIM e AS Float =
    0: IF e THEN` takes THEN); zxc follows BASIC (basic_demote keeps
    that program checked against zxc's own builds only).
  * Fixed division stays exact (zxbc divides through an imprecise
    reciprocal; M2 decision), so the Float fuzzer still avoids it.
  * 8-bit signed division by zero is -1 for every dividend but -128,
    which gives 1 (zxbc; zxc gave -1: fuzz seeds 2687 and 2835 of the
    integer fuzzer, which had been run to seed 299 before).
  * A shift whose count holds `x OR <a true constant>` (a truth value,
    1): zxbc 1.19.0 shifts a variable by it as by 1 but an expression to
    0 (seed 615). A zxbc defect: zxc shifts by 1 in both cases, the
    integer fuzzer no longer generates such counts, and
    `shift_by_a_true_or_count` notices when a zxbc version fixes it.
* **M6.5 leftovers done**: 16.8 record fields (`;@ field x:i16.8 @A_XF`:
  a 16.8 value whose fraction byte is at A_XF; C and BASIC see `x_frac`
  and `x`; zxc-debug's `Type::Fixed8` shows it as a fixed-point
  number); generated constants keep the asm's radix (hex addresses and
  masks stay hex); zero-size reserves stay unbound (`KIT_W3_VC`;
  already so, test added); in a project build that does not generate
  kit.h/kit.bas (no `[kit]`) or asm.h/asm.bas (no `;@` asm),
  ERGONOMICS #34's "run zxc build" names what would generate it; BASIC
  library (string functions under string base 1, the missing
  attr/string functions, POS and CSRLIN after AT, `#pragma push/pop`).
  K4's two requests: a `;@ var` length is an expression of numbers and
  consts (`u8[MAP_ITEMS/8]`), and a var whose C name is also a record
  type's is an error at binding time naming both.
* **Compile time**: generated game-like programs of 5,324 lines (C) and
  5,086 lines (BASIC) that fit in memory compile in 99 ms and 102 ms
  (release; 74 ms and 96 ms with the M7 optimisations off; debug 38 ms
  and 67 ms). A program too big for memory took 12 s to report its
  thousands of assembler errors (each looked its line up from the start
  of the listing); the listing is now split once (201 ms for 4,754
  lines).
* **The final build** (bench, 38 programs; ZXC_ABLATE=1, each switch
  off alone against everything on; slow-down geomean, code bytes the
  switch saves, the program it matters most to):

  | switch | off: geomean | bytes | most |
  |---|---|---|---|
  | `demote` | 1.079x | 156 | bas/floatloop 18.10x |
  | `dead-regs` | 1.023x | 217 | bas/tilemap 1.29x |
  | `next-use` | 1.019x | 164 | c/print 1.53x |
  | `bytes` | 1.018x | 184 | c/blit 1.24x |
  | `known-bytes` | 1.008x | 90 | c/blit 1.11x |
  | `inline` | 1.006x | -64 | c/xorshift 1.09x |
  | `peephole` (all of it; `no_borrow` alone 1.0003x, 60 bytes) | 1.005x | 128 | bas/hist 1.04x |
  | `tailrec`, `tail`, `ipra` | 1.000x | 2, -1, 0 | (the suite's calls are inlined first; they matter for Kit games' calls) |

  Jump threading and the compares against zero are part of `simplify`
  (measured when added: 1.0020x and 1.0018x); PGO needs a profile (no
  measurable gain on the bench). Over the 37 programs that existed
  before M7: geomean 1.0550x faster than bench/baseline.txt before M7,
  435 bytes smaller (12,407 -> 11,972); with bas/floatloop, new in M7
  (10,853,352 T without demotion), 1.137x over 38. Slower: bas/bm7 +2.65%
  (dead-regs, above); no other program more than 0.17% (bas/print).
  Most gained: c/line -29.6%, c/blit -26.7%, bas/line -26.3%,
  bas/tilemap -22.5%, c/xorshift -20.1%, c/print -14.6%, bas/hist
  -9.7%, bas/entities -8.0%, c/entities -6.6%.
  bench/baseline.txt is re-blessed with these figures.
* **Not done** (by measured payoff): DJNZ by counter reversal (18
  count-only counters in the 38 bench programs, mostly in loops whose
  values live in memory; at most ~11 T an iteration), pointer
  induction variables / strength reduction (the sieve's inner loop is
  84 T; two IVs would save ~10 T and need range reasoning and a carry
  exit), LICM (no measured case), IX/IY homes, a byte-wise 16x16
  multiply.

### M8 decisions (implementation, 2026-12-07)

128K banking (`crates/zxc/src/banking.rs`; tests in
`crates/zxc/tests/banking.rs`). Results and what is left are in
PROGRESS.md, "M8".

* **Placement, C: `__bank(n)`** after the declarator, where `__at` and
  `__contract` go: `unsigned f(unsigned x) __bank(3) { ... }`, `const
  unsigned char tbl[256] __bank(3) = { ... };`. An attribute rather than
  a pragma because it stays with the declaration it changes and works
  the same for functions and variables; and placement by hand at all
  because a game knows which code is cold (menus, level set-up) and
  which is hot. Banks 0-7 except 2 and 5 (an error names them).
* **Placement, BASIC: `#pragma zxc_bank = n`** before SUBs and
  FUNCTIONs; it holds for those after it until the next one (`= main`
  ends it), as zxbc's `#pragma` options hold from their line on; the
  `zxc_` prefix like `zxc_library`. Functions only (banked BASIC
  variables are not built).
* **Automatic placement: `[compile] banks = "auto"`** (or a list,
  `banks = [4, 6]`; default 1, 3, 4, 6). Only when the program does not
  fit (the plain build goes past $FFFF or past the Kit's limit), so a
  program that fits builds byte for byte as without it. Then two more
  builds: every function that may be banked (not `main`, not the ones
  below) goes into the banks in source order, first fit (neighbours
  call each other); with the main memory that leaves free, functions
  come back nearest `main` first in the call graph (breadth first) while
  they fit, so the main loop's helpers stay near. Explicit placements
  are kept. Chosen by call-graph distance, not heat: PGO's profile could
  pick (left).
* **Not banked** (an error when asked for, never chosen by `auto`):
  STDCALL, FASTCALL and Float arguments (the callee pops, or the
  trampoline's return address would sit between the caller's arguments
  and the callee), and everything an interrupt handler reaches (an
  interrupt comes with any bank paged in, and the trampoline's
  self-modified JP is not re-entrant). A function placed in a bank is
  not inlined into code of another section. M8.1: stack arguments of
  the default ABI (more than three) are banked: the function reads them
  2 bytes further up, past the trampoline's return entry (zxc-z80
  `Options::far_entry`), and is always called through its stub, even
  from its own bank; the trampoline is unchanged.
* **What `auto` leaves in main memory (M8.1)**: functions that reach
  hand-written code (directly or through compiled functions) or call
  through a pointer, and functions called from one that pages $C000
  (the Kit's `db_begin`, `db_end`, `db_other`, `page_c000`): that code
  may page $C000 or expect the back screen, sprite data or the mirror
  there, and banked code runs with its own bank there. The bank map
  lists them with the reason. `__bank(n)` still places them; under the
  Kit, a banked function that calls one of those four routines (itself
  or through main memory) is an error, since it would return into the
  other bank.
* **Far calls.** `_f` is a stub in main memory, `push hl / ld
  hl,_f__b / jp __zxc_farN` (7 bytes); the body `_f__b` is in bank N;
  calls inside bank N are `call _g__b`. The trampoline of bank N stores
  the target in its JP, saves AF, writes the paging shadow and then
  the port (BC saved), puts the return entry for the caller's bank
  (`__zxc_rets` + 8 x bank, aligned to 64) where the caller's HL was on
  the stack, restores AF and HL and jumps. The callee returns into that
  entry (`push bc / ld b,K`), which pages bank K back the same way and
  returns with A, F, BC, DE and HL as the callee left them. Every
  register is kept both ways, so IPRA's assumptions about the callee
  hold and a bool result in Z survives; calls nest and recurse across
  banks on the CPU stack (no bank stack, no depth limit but the stack);
  function pointers, hand-written asm and zx-unit reach a banked
  function through its stub. **Cost**, measured on the 128K: 388 T for
  a call and return of `x + 1` against 33 T in main memory, so **355 T
  a far call** in the `rom` profile and 576 T under the Kit (two
  `page_out` calls). The design's ~100 T assumed a trampoline free to
  clobber registers; a contract for far calls (BC changed, say) would
  save some 60 T (left).
* **Paging state and interrupts: the shadow first, then the port.** In
  the `rom` profile the shadow is BANKM ($5B5C), the 128K ROM's copy of
  $7FFD; the ROM writes the two together, and a routine that pages
  restores the port from BANKM, so with BANKM written first an
  interrupt between the two writes leaves port = BANKM = the new value,
  and the OUT after it writes the same. No DI: DI ... EI would turn
  interrupts on in code that had them off, and the Kit measured that a
  DI longer than the interrupt pulse loses frames. zx-pack's boot code
  leaves $7FFD = $10 without writing BANKM (48 BASIC entered by USR 0
  has cleared the printer buffer, BANKM in it), so the banked start-up
  sets BANKM = $10. Under the Kit the shadow is `bank_port` (KIT_VARS
  may lie over BANKM) and the port is written by the Kit's `page_out`,
  which keeps the screen bit and copes with an interrupt that flips the
  screen. The Kit's ISR does not page; an isr_hook that pages must put
  `bank_port` back (the Kit's rule), and one that reads $C000-$FFFF must
  page its bank itself. Tested with interrupts firing in the stubs,
  trampolines and banked code, from an IM 2 handler that pages bank 7
  the ROM's way (`rom`) and from an isr_hook that pages by the Kit's
  rule.
* **Start-up check.** Each bank section starts with `$5A, n`; the entry
  of a banked program (with a compiled `main`) is `__zxc_bstart`, which
  pages every bank and checks it: on a 48K, or a 128K with paging
  locked, the banks were never loaded, and the program stops ("4 Out
  of memory" in the `rom` profile; a red border and HALT under the Kit).
* **Memory.** In a banked build main memory (code, data, zeroed data,
  heap, stubs and trampolines) must end below $C000: an error says how
  far past and what to move. Banked code that calls a routine at
  $C000-$FFFF outside its bank (the Kit's mirror) is an error. Under the
  Kit, calls from banked code to hand-written routines give a warning:
  they run with the bank paged in, so they must not use the glyph
  planes or the mirror up there, nor page $C000 themselves (`page_c000`,
  `db_begin`, `bk_load`). Hot code is better in banks 4 and 6 on the
  128K and +2 (banks 1, 3, 5, 7 are contended there; 4-7 on the +2A/+3).
* **Banked data: the rule.** A banked variable is at $C000-$FFFF only
  while its bank is paged in, so only code of its bank may name it:
  anything else naming it is an error (checked on the generated code,
  after optimisation, naming the function and the variable). A pointer
  to banked data is valid only in that bank's code; pointers stay 16-bit
  (section 3), so passing one out is not checked. Zeroed banked
  variables are stored as zeros in the bank's tape block. String
  literals of banked functions stay in main memory.
* **z80-asm**: `BANK n` (0-7, not 2 or 5) sends output into bank n at
  $C000-$FFFF with that bank's own location counter (the next `BANK n`
  goes on from there); `ENDBANK` goes back to main memory. Labels keep
  their 16-bit values. Not keywords: `bank` in column 1 stays a label
  (games/gauges: `bank equ VARS+6`). Output in `Assembly::banks`
  ((bank, address, bytes) runs) and `ListingLine::bank`; errors for
  banks 2 and 5, a bank that does not exist, output below $C000 and a
  full bank.
* **zx-pack**: `package` turns each assembled bank into one bank block
  (its first to last byte) beside the manifest's `[[block]] bank = N`
  files; the 128K bank loader that was there loads them from .tap and
  .tzx (turbo too). A full $8000-$BFFF leaves no room for a turbo
  loader, which must be uncontended: zx-pack then says so.
* **Diagnostics**: a function bigger than a bank (16,382 bytes after
  the marker); a full bank (code and data, the five biggest named); a
  banked variable named outside its bank; a function that cannot be
  banked, with the reason; bank 2, 5 or 8+ (C and BASIC); main memory
  too full in a banked build; `auto` with no room left; a banked
  program whose manifest's `model` or `models` names a 48K machine.
  `zxc run`, `zxc FILE` tapes and `--emit bin` refuse a banked program
  (they hold main memory only); `--emit asm` shows the `BANK` sections.
* **Bank map**: `Build::bank_map` (printed by `zxc build` on stderr, with
  the warnings; the studio does not show it yet): main memory
  from org to its end and what is free below $C000, the stubs and the
  trampolines' bytes, and per bank the bytes used and free, its
  functions and variables and how many `auto` placed there. zx-pack's
  report lists the bank blocks.
* **Debug info**: banked lines keep their $C000 addresses in page 0
  (flat), as before M8; the listing knows their bank
  (`ListingLine::bank`) for when the `.fdbg` and the debugger use pages.

### M7.1 decisions (implementation, 2026-12-07)

* **IX frames past 128 bytes** (the "parallel copy deadlock"): homes are
  no longer clamped at (ix-128). After code generation a frame over 128
  bytes is biased: IX = SP - B (`ld ix,-B / add ix,sp` in the prologue;
  after each `ld sp,ix`, `ld ix,B / add ix,sp / ld sp,ix` adds B back),
  and every (ix+d), the CFA (`off`, `ix_saved`) and the debug variable
  locations move by B. The prologue's own
  (ix-2)/(ix-1) restore of HL counts in the span, so a frame fits if
  its span is at most 256 bytes. Past that, or with inline assembler
  (which may name (ix+d) itself), the error says the frame is too big
  for an IX frame and that fewer variables live across calls would fit.
* **Memory homes across classes** (ra.rs `put`): writing a place now
  clears `in_home` for any other class's value whose home overlaps it.
  This changes only programs that were miscompiled (none of the games).
* **`noinline`** is an IR function attribute (`FnAttrs::noinline`,
  printed and parsed); the inliner skips such functions. C takes GNU's
  `__attribute__((noinline))` and `__noinline__`, and zxc's `__noinline`
  keyword (next to `__at`/`__bank`). On a variable or typedef it is an
  error. BASIC: `#pragma zxc_noinline` applies to the next SUB/FUNCTION.
* **`--next`**: one switch for the optimisations that change output.
  `Options::next`, `[compile] next`, `ZXC_NEXT=1|0` (it overrides both,
  for test runs). It applies to release builds only, and each part is
  an `Opt` name (`--fno-lsr` etc.):
  - `lsr` (zxc-ir passes/lsr.rs): an element address `base + iv * C`
    (C >= 3) in a single-latch loop becomes a pointer parameter of the
    header stepping by `step * C`. A byte IV needs a no-wrap proof: the
    back edge's constant bound K, with `start < K` and `K + step <= 256`.
    Loops with calls are skipped (the pointer would live in memory:
    measured slower on Saltglass).
  - `range8` (passes/range.rs): `x op a && x op b` / `||` on a byte (same
    signedness, constants) becomes `(x - lo) <u width`. Words were
    measured slower on Swarm: two high-byte compares are cheaper than a
    16-bit subtraction.
  - `mul8`: a byte times a constant as `add a,a` / `add a,src` from the
    top bit (`neg` for 255), instead of the 16-bit runtime multiply.
  - `shift24`: a 16-bit `>> 5`/`>> 6` goes left 3 or 2 places through A as
    a third byte, then moves a byte.
  - `field-off`: a pointer in BC/DE plus a constant is `ld hl,K / add
    hl,rr`.
  - `known-consts` (peep.rs): in straight-line code, a constant load
    into a register or pair that already holds that constant is
    dropped. It needs the registers an instruction *may* write, not
    `effects`' "certainly written": `set`/`res` on a register and the
    block moves' BC are added (fuzz_10000 found the difference: 9 seeds,
    kept in tests/next.rs).
  - DJNZ by counter reversal was not built and has no switch.
* **Measurement** (bench T with `--next`, each switch off against all
  on): lsr 14-23% on c/entities, c/tilemap and c/structs; field-off
  6.5% on c/structs; shift24 7.6% on c/shifts; mul8 50% on c/cmp8;
  range8 3% on c/cmp8 and c/state; known-consts 0.5-1%. The geomean
  over M1 goes from 2.293x to 2.331x. In the games, code is up to 1.1%
  smaller and frame time moves within ±0.3%. Three goldens move by one
  or two frames: Low Orbit 48K and 128K, and Saltglass play-48k
  (PROGRESS.md M7.1).

### M9 decisions (implementation, 2026-12-07)

* **What to fix**: the per-instruction-class table of Glimmerwood 2's
  play logic (PROGRESS.md "M9") puts a third of the bytes in frame-home
  traffic and register moves. The asm's advantage is a struct pointer
  kept in IY (`(iy+d)`) and DJNZ; that is register allocation, too big
  for M9, so M9 took the smaller gaps in payoff order and measured the
  rest.
* **`phi8`** (zxc-ir `narrow::phis`, after the first narrowing, until
  nothing changes, then GVN): (1) a `switch` on a zero/sign-extended
  byte switches on the byte; (2) a 16-bit block parameter whose every
  use truncates to a byte becomes a byte, when each incoming value is
  the parameter itself, a constant, or a single-use add/sub/mul/and/
  or/xor/shl or extension (a value with other uses would stay wide and
  live across the edge: c/entities was 3.9 % slower without that
  restriction); its `dbg` uses become Undef; (3) a parameter whose
  incoming values are all zero-extended bytes or constants 0..255
  becomes a byte with one zero extension at the block's start. The
  backend's byte `switch` (ra.rs `switch2`) loads A once, not before
  every case.
* **`flags`** (peep.rs `flag_rules`): flag liveness for S, Z, P/V and C
  (H and N are read only by DAA, never emitted). A block label (`.bN`)
  and an edge stub (`.eN`) start with no flags live; any other label,
  a call, a return, inline assembler or anything unknown counts as a
  read. Rules (each proved on the Z80 core under the flags it may
  change, tests/superopt.rs `m9_rules_are_exact`): redundant `or a` /
  `and a`, `cp 0` -> `or a`, `ld a,0` -> `xor a`, `add a,255` / `sub 1`
  -> `dec a` and `add a,1` / `sub 255` -> `inc a`, and `ld a,(hl) / inc
  a / ld (hl),a` -> `inc (hl) / ld a,(hl)`.
* **`hl-reuse`** (peep.rs `hl_reuse`): HL tracked as BC or DE plus an
  offset; the next field is `inc hl`/`dec hl` (up to three) instead of
  `ld hl,K / add hl,rr`; `ld hl,0|1 / add hl,rr` becomes `ld h,r / ld
  l,r` (and `inc hl`). Only where C is not read after the `add`, not
  where the debugger shows a variable in H or L.
* **`search-args`**: M8.1's leftover; the register search's later
  attempts handle the A-locked argument (they gave up before). With
  the other three on it no longer changes Glimmerwood 2.
* **`--next` on by default**: decided after
  `m9_next_changes_timing_only` (ferrite-games tests/m9_sizes.rs) showed
  the games' state unchanged, update by update, in Saltglass and Low
  Orbit while the elapsed frames are the same. `[compile] next` is now
  an `Option` in zx-pack's manifest (`None`: the compiler's default),
  `zxc --no-next`, `ZXC_NEXT=0` switch it off; tests/next.rs compares
  with an explicit `next: false` build. Three goldens re-blessed (Low
  Orbit 48K/128K, Saltglass play-48k), bench/baseline.txt re-blessed.
* **Not built, measured**: page-aligned byte tables (62 bytes and 0.3 %
  of the CPU on Glimmerwood 2, before padding), the intrinsics the user
  asked about (no rotate, nibble-swap or abs/sgn idioms in the games;
  hi/lo bytes already byte selects; one runtime helper call in
  Glimmerwood 2), `__builtin_expect` (conditional jumps 10.2 % of bank
  1's time, at most 2.6 % to win by layout; PGO would be the source).
* **`iy-ptr`, opt-in** (`ZXC_NEXT_EXTRA=iy-ptr`, peep.rs `iy_ptr`; Kit
  runtime only, `iy-ptr-rom` for tests with interrupts off): a copy of
  a BC/DE pointer in IY, fields as `(iy+d)`. A peephole over the whole
  function (register liveness, a must-analysis of "IY equals the pair"
  and of frame homes holding IY's value, dead syncs dropped, IY saved
  on entry). Smaller on Glimmerwood 2 (-46 bytes) but 0.5 % slower (a
  sync at the loop latch every slot; `(iy+d)` in contended bank 1), so
  it stays out of `--next`. Keeping the pointer *only* in IY (`add
  iy,de` at the latch, as the asm does) is register allocation.
* **Kit headers**: kit.h and kit.bas take the Kit's values as assembled
  (`assembled_values`, as the layout already did), so a configured value
  beats a module's `IFNDEF` default there too.

### M9 round 2 decisions (loop register allocation, 2026-12-07)

* **Bound first, by hand.** Before building anything, the hottest loops
  of Glimmerwood 2 were hand-allocated, starting from the compiler's
  output, and spliced into the real build (`ZXC_SUBST_DIR=dir`: a
  function's lines replaced by `dir/SYMBOL.asm`, labels and function
  events kept, IPRA set kept; a dev hook in zxc-z80 `compile`, nothing
  reads it in normal builds). Two pieces measured in the game:
  `light_update` by hand (541 -> 318 bytes) took 722 T off the step's
  median (-2.7 %); `step`'s collide loop with the pointer in IY and the
  counter in a register, 661 T (-2.5 %). The rest, estimated
  statically, makes the bound 2.6-2.9 kT a step: about 10-11 % of the
  step median, 3 % of the whole update (the render is 44 kT of 87 kT
  and is Kit asm). Over the 10 % threshold, so the work went ahead.
* **The pointer in IY for the whole loop** (isel/iyloop.rs, isel
  `Remat::Iy`): a loop header parameter that enters as a constant
  address (Const or Addr) and comes round the latch as itself plus a
  constant, used inside the loop only as a load/store address (`p + K`
  folded into the displacement, -128..127 less the width) or as a call
  argument, is not a value at all: it rematerialises as `(iy+d)`, the
  latch's `p + C` is `inc iy` (|C| <= 4) or `ld de,C / add iy,de` (a
  pair holding nothing live preferred), the loop's entry edges load
  `ld iy,K`, and a call argument is `push iy / pop rr`. So it needs no
  register pair, no home and no edge copy, and BC/DE/HL are free for
  the body; IY survives calls (the ABI and the Kit's contracts keep it).
  The caller's IY is saved in the static frame on entry and restored
  before `ret`. Rejected: any other use (arithmetic, compare, stored as
  a value, live after the loop, used after the latch's step), interrupt
  or non-default conventions, inline assembler, IX frames, debug
  builds, functions with parameter slots. Chosen by weighted address
  uses, at least 16 a function entry (the save and restore cost 40 T);
  several loops per function when they share no block (IY holds one
  pointer at a time; outside its loop it is free). This is what the
  M9 `iy-ptr` peephole could not do: it kept a *copy* in IY and synced
  it at the latch.
* **Kit runtime only.** The ROM's IM 1 handler indexes the system
  variables through IY; `loop-ra-rom` allows it in the ROM runtime for
  tests that run with interrupts off.
* **In `--next` by default** (switch `loop-iy`; `ZXC_NEXT_EXTRA=
  no-loop-iy` for measurements): it met every gate (smaller and faster
  on Glimmerwood 2, not worse on Saltglass or the benchmark, fuzz_10000
  and the generated loop test, the timing-only check on every game
  whose output changes). Low Orbit's goldens were re-blessed for it
  (a frame of timing at play frame 600, the state equal), as at the M9
  flip.
* **Block weights from estimated frequencies** (`ra::block_freq`, the
  `loop-freq` half of `loop-ra`): executions estimated by propagating
  inflow in reverse post-order (a header times 8, exits divided by 8
  per loop left, branches split evenly, capped at 8^depth) instead of
  8^depth. On Glimmerwood 2 it is faster (step median a further -1.2 %)
  but 312 bytes bigger, and on the benchmark it is a loss (`c/state`
  27 % slower and 77 bytes bigger: an evenly split branch makes a rare
  path look as hot as the common one). Kept opt-in, not in `loop-ra`'s
  default half.
* **Not built: the byte counter in B with DJNZ.** It needs the IR loop
  reversed (an up-counter used as an index becomes a down-counter plus
  the index stepped separately) and B reserved across the body, which
  is only free when nothing in the body needs BC; in the hand-allocated
  loops it was worth 1-2 % of the step, less than the pointer in IY, and
  the time went to that. 16-bit values in HL/DE and "spill only what the
  callee clobbers" are what the stage-2 search and the `;@` contracts
  already do; with the pointer gone from the pairs they get the
  registers.
* **Contention is not in the cost model.** An `(iy+d)` instruction run
  from contended memory (bank 1, 3, 5, 7 or $4000-$7FFF on the 128K) is
  held at its prefix, opcode, displacement and five internal cycles, so
  it costs more there than `ld a,(hl)`; the isel estimate does not know
  where the code will be placed. Measured, the transform still wins in
  contended bank 1 (Glimmerwood 2) and in Tideway's $7600-$7FFF code;
  a placement-aware estimate is the refinement. The placement itself is
  worth more: Glimmerwood 2's play logic moved from bank 1 to bank 4 or
  6 (uncontended), with no compiler change, is -9.9 % on the step and
  -6.4 % on the whole update (`M9R2_BANK=4`, tests/m9_sizes.rs
  `m9r2_update_costs`); that is the game's choice (`__bank(n)` in its
  source and its level generator), not the compiler's.
* **The timing-only check, made reusable** (m9_sizes.rs `timing_only`):
  the same comparison as `m9_next_changes_timing_only` for any two
  builds. Three refinements came from running it on Glimmerwood 2 and
  Tideway: pointers into bank 1 are named by bank 1's symbols (bank 0
  has others at the same addresses); the front end's constant tables of
  a game's routines (`*_game`) and bank 1's read-only level tables are
  left out (they move with the code); Tideway's clock stamps
  (`began`, `done_at`: kit_frames readings) are left out. And a game
  is sampled from `main`, not from a fixed frame: when a build's boot
  ends one frame earlier (Tideway: the Kit's asm 7 bytes lower changed
  where a wait met a frame boundary), "the first update after frame
  507" is a different update in the two builds, and the check then
  compares update k with update k + 1 (it showed a 14-frame update
  against a 5-frame one: the same 652,754 T scene change, one update
  apart).

### M10a decisions (the back end's remaining items, 2026-12-07)

* **Counted loops reversed in the IR** (zxc-ir `passes/reverse.rs`, after
  `lsr`, switch `djnz`): one latch, one edge in, a byte header parameter
  `i` entering as a constant `c0` and coming round as `i + 1`, the latch
  going back while `i + 1 < K` (`c0 < K`, so no wrap) or `!= K` (any
  `c0`; a zero trip count is 256, which DJNZ does too), `K` constant.
  The new parameter counts `T = K - c0` down; the latch is `c - 1 != 0`
  (the decrement at the end of the latch, next to its test). Other uses
  of `i` are `K - c` in the block that uses them (exact mod 256); allowed
  only outside the header, the latch and inner loops, in at most two
  blocks of the loop (uses after the loop are free): a re-based index on
  a rare path (a call argument, a store) costs a `sub` there and saves
  `ld a,r / cp K` every trip. Debug uses of `i` become undefined (release
  builds). Bounds loaded inside the loop (`i < g_nlant`, reloaded because
  the body calls) are not reversed: their invariance is not known.
* **The zero test from the decrement's flags** (isel `zf`): `dec r` (or
  an ALU result in A) records that Z and S reflect that byte until an
  instruction writes them (16-bit `add` keeps them), so `v != 0` right
  after needs no `ld a,r / or a`; with it, `add a,255` is `dec a` in A
  (isel never reads that carry) so M9's `inc (hl)` rule applies again; a
  class member whose own home was never asked for takes its class's home
  when stored there (a counter tested only from the flags had made the
  latch's copy non-hoistable).
* **The counter in B, by bonus, not by trade** (ra.rs `choose`): a loop
  counter's B option scores 4 x the latch weight more (DJNZ saves 3 T and
  a byte a trip against `dec r / jr nz`), and the estimate credits 3 T a
  trip where the counter's place is B. A trade that moved another byte
  out of B for it was built and measured: smaller on the benchmark, but
  8 bytes bigger and slower on Glimmerwood 2 (the moves at the loop's
  edges), so it was taken out.
* **DJNZ as a final peephole** (peep.rs `djnz`, after branch relaxation):
  `dec b` then `jr nz,L` (instructions between that touch neither B nor
  the flags stay before it) where `L` is a block or edge stub and the
  fall-through writes S, Z and P/V before reading them; a plain `ret`
  reads no flags here (a compiled function's result is never in the
  flags). After relaxation every `jr` is in reach, and removing the
  `dec` only shortens other jumps. Not where the debugger shows a variable
  in B. Proved in superopt.rs `m10a_djnz_is_exact`.
* **`djnz` in `--next`**: every gate held (PROGRESS.md "M10a").
* **Contention in the estimate, opt-in** (`ZXC_NEXT_EXTRA=contention`):
  the driver lists the functions in contended memory (a `__bank(n)` or
  `auto` placement in a contended bank of a machine in the project's
  `models`: the 128K/+2 odd banks, the +2A/+3 banks 4-7; main-memory code
  when `org` is below $8000) and the estimate adds the ULA's hold on code
  fetches (1.5 T a byte, 3 T an internal cycle with PC on the bus; data
  accesses not counted: homes and tables are in main memory). It changes
  no choice on Glimmerwood 2's bank 1: the estimate only ranks the
  register search's attempts, which differ in where values live, not in
  instruction forms. Left opt-in; it has to reach `choose` and the
  `loop-iy` threshold to matter.
* **Static branch probabilities** (ra.rs `branch_odds`, for `loop-freq`'s
  `block_freq`): Ball and Larus's loop, return and call heuristics in the
  simplest form (leaving a loop 1/8; a way to a return, `unreachable` or
  a call 1/4; switches even). No `__builtin_expect` (not in the C front
  end). `loop-freq` stays opt-in: faster on Glimmerwood 2 and Saltglass,
  but 206 bytes bigger on Glimmerwood 2 and `c/state` 27 % slower.
* **`iy-ptr` removed** with its tests and its superopt proof (the
  rewrites it proved no longer exist); `loop-iy` keeps the pointer in IY
  without copies.

### M11 decisions (compiled code size: compact code, 2026-12-07)

* **Measure both, build the one that pays.** Procedural abstraction
  (outlining) and a compact code form (bytecode run by an interpreter)
  were estimated on Glimmerwood 2 and Saltglass before building either
  (PROGRESS.md "M11"). Outlining: 4.3 % / 7.2 % of all C, 1.6 % of the
  cold code. Bytecode over the optimised IR: 0.82x on GW2's cold
  functions before the interpreter, so a net -0.1 to +0.3 KB. zxc's
  native code is already dense on what games do most (global bytes,
  constant compares), so a VM only pays with super-instructions and a
  small interpreter; not built. Cross-jumping (tail merging) measured
  26-36 bytes: block layout already shares the exits.
* **Outlining on the finished code**, not in the IR: it sees what
  really repeats (frame homes, field chains, `(ix+d)` loads, table
  lookups after register allocation), keeps every earlier pass and IPRA
  unchanged (a stub has the sequence's register and flag effects), and
  needs no new calling convention. Plain CALLs: the ROM owns RST.
  Only straight-line code that does not touch SP (the call pushes) and
  names no compiled function (banking renames those per bank); a
  final `ret` makes the site a `jp`. Greedy by bytes saved, ties by
  length and first position (deterministic).
* **Placement groups.** Stubs are shared only inside one placement
  (main memory, or one bank) and sit before the group's first function:
  banking's `owners` gives lines before a function to it, so a bank's
  stubs are in the bank, and `check_far_targets` accepts `__zxc_ol`
  targets. Sharing a stub between bank code and main code would cost
  main memory, the scarce kind on the 128K.
* **Opt-in, and cold first.** `[compile] compact = "off"` (default),
  `"cold"` or `"all"`; `ZXC_NEXT_EXTRA=outline` / `outline-cold`;
  release builds only. Cold is what the programmer says (C
  `__attribute__((cold))` / `__cold`, BASIC `#pragma zxc_cold`, IR
  `cold`), what a stored profile says (under 0.5 % of its T-states) and
  what only cold code calls. `all` costs 7.6 % of GW2's update and 12 %
  of its step (hot loops pay 27 T a site), so it is for code that is
  not played, or with a profile: then only source lines under 0.01 %
  of the profile's time are outlined (0.05 % already cost 1.6 % of
  GW2's update; 0.01 % costs nothing measurable and keeps 136 of the
  310 bytes). The profile is PGO's (`[compile] profile`), or
  `ZXC_COMPACT_PROFILE` to measure compact code without PGO's other
  decisions. Hotness by line, not by function: the rare branches of
  a hot function (step's dawn, deaths, extra lives) are cold code
  too.
* **Debug info.** A site keeps the first outlined instruction's line,
  statement flag and CFA, and is a call site; the lines it swallowed
  have no address of their own (`ZXC_OUTLINE_STMT=1` keeps every
  statement's breakpoint at some cost in bytes). A stub is a function
  "(compact code)", stepped over, outside every C function's range;
  its lines are line 0 and it unwinds SP-based.
* **The 48K Glimmerwood 2 is a data question.** Its C is 8.6 KB and
  the 48K build is 8.7-8.9 KB too big: no code compaction closes that.

### M10b decisions (front-end and banking leftovers, 2026-12-07)

Results and checks in PROGRESS.md "M10b".

* **Byte multiplies and `1 << n` are rewritten in the IR, in `zxc`
  (`crates/zxc/src/bitlower.rs`), after the optimiser.** Both front ends
  produce the same IR shapes, so one place serves C and BASIC; after the
  passes, because narrowing is what makes the shift's result a byte. An
  i8 `mul` by a constant becomes the back end's own doubling-and-add
  chain when the back end's `mul8` (a `--next` switch) is off; with it
  on, nothing changes. `1 << n` reads `__zxc_bit8` (8 bytes, runtime
  module `bits`) when only its low byte is used (a truncation, `and`
  with a value whose high byte is zero, `or`/`xor`/`and` chains of
  those) or the count is below 8 (a mask, `% 8`, a byte shifted right
  by 5 or more); otherwise a compare gives 0 for counts of 8 or more
  (the IR's rule: a shift by the width or more is 0). The global is
  `external` (no storage from the back end) but carries the table's
  bytes, so the IR interpreter, which the fuzzers compare against,
  reads what the machine reads.
* **BASIC dialect: records to `PTR` parameters.** A record (a variable,
  an array element, a record field) passed for a `T PTR` parameter, a
  BASIC routine's or a contract's `ptr`, passes its address: records
  are always by reference in this dialect, so the only reading of the
  argument is its address. `@rec` stays valid (zxbc's spelling). A
  record of another TYPE is an error; BYREF parameters are unchanged.
* **BASIC dialect: PRINT-item keywords as names.** AT, TAB, INK,
  PAPER, BRIGHT, FLASH, INVERSE, OVER, BOLD and ITALIC are soft: the
  lexer keeps the word, and the parser takes the keyword as a name
  where no keyword can stand (a declaration, an expression, the target
  of `=`). Where both readings are possible the keyword wins, as in
  Sinclair BASIC (`PRINT INK 2; ...`, the colour statement `INK 2`),
  and the ambiguous spellings are errors that say what to write: a bare
  soft word as a PRINT item (write `(ink)`), and arrays, SUBs and
  FUNCTIONs named by one (`ink(3)` at the start of a statement or a
  PRINT item would read as the keyword with a value).
* **`;@ pages none`** (a contract attribute, zxc-contract): the routine
  neither pages $C000-$FFFF nor uses memory there, so banked code may
  call it and automatic placement may bank its callers. Without the
  mark, `zxc_contract::pages::high_use` reads the routine's code from
  the assembled image, conservatively: register provenance (argument,
  constant, read from memory), and "may use" for a fixed address at
  $C000 or above, an access through a pointer read from memory, `OUT`
  to a paging port (A15 and A1 low) unless the value is known, ROM
  calls, computed jumps, self-modified sites, deep call chains, and a
  pointer result read from memory (the caller would use it in the
  bank). The Kit's paging routines (`page_c000`, `db_*`, `bk_load`,
  `bank_set`, `page_out`) always page. Automatic placement needs an
  image to read: it builds once with every hand-written routine but the
  paging ones taken as safe (the layout only), then places by the
  verdicts.
* **Callbacks and returned pointers.** C that hand-written code names,
  or whose address is taken, and that loads or stores through a
  pointer it is given (a parameter) or a constant at $C000 or above,
  stays in main memory under automatic placement and is a warning when
  banked by hand. A banked function that returns a pointer into its
  bank's data (or read from it) to a caller outside the bank is a
  warning. Both are warnings, not errors, because the pointer may in
  fact never be at $C000 (a callback given only main-memory buffers).
* **The unwinder steps over far returns.** A banked function returns
  through `__zxc_rets` (one 8-byte entry a bank), which the trampoline
  put above the caller's return address; `zxc_debug::DebugInfo::unwind`
  recognises a return address inside it (`FAR_RETURNS`) and takes the
  next stack word. Parameter homes already count the 2 bytes
  (`far_bias`). Debug-info pages for banked code remain to do.
* **Contention hint, not a placement rule.** The bank map lists hot
  banked code (called in a loop or through a pointer, and its callees;
  static, no profile) in banks the 128K/+2 contend (1, 3) and the room
  in 4 and 6. `banks = "auto"` keeps its order (1, 3, 4, 6): the +2A
  and +3 contend 4-7 instead, so the better bank depends on the
  machine, which placement does not know yet.
* **ROM routines get declarations, not exemptions.** The runtime's ROM
  calls (SA-ALL, RST 8, RST 16, CHAN-OPEN, LINE-ADDR, LIST-ALL, COPY)
  are `__zxc_rom_*` symbols with contracts in their modules, as
  `bsys.asm` did, so `contracts_hold` checks the runtime's own code
  around them.

### M12a decisions (the runtime by routine, unreferenced functions left out, 2026-12-08)

Results and checks in PROGRESS.md "M12a".

* **The runtime is linked by routine, with the Kit's strip planner.**
  Which modules a program needs is still `zxc_rt::closure_for`; of those
  modules the driver keeps only the routines the program reaches
  (`strip.rs`, the planner `[kit] strip` uses, in one plan with the
  project's asm). A routine runs from its `;@` contract to the next
  contract, so helpers and tables without a contract go with the routine
  before them. A routine stays when anything kept names any of its
  labels: compiled code, data, banking stubs, the project's asm, the
  entry point, other kept runtime routines (calls, jumps into another
  routine's tail, `dw` tables, EQU expressions; local `.x` labels
  resolved per routine). A routine whose last instruction is not an
  unconditional `jp`/`jr`/`ret` falls into the next, which then stays
  (`__zxc_start` into `__zxc_exit`). No module had to be kept whole: the
  planner models what the study assumed away.
* **Three runtime rules on top of the Kit's.** Labelled lines before a
  module's first contract (data such as `__zxc_l`, EQUs) are units of
  their own; the runtime's `;@` lines are declarations, never
  references (`requires operands in __zxc_l` names no use); conditional
  assembly (`IF __ZXC_CHECKS`, `IFDEF __ZXC_STYLE`) does not pin a
  routine: the directives always stay, the lines between them go with
  their routine, both branches' names count as references, and an
  instruction inside a conditional is taken to fall through. Unbalanced
  directives in a module would pin their routines (none are).
* **What is left out shows.** Left-out lines stay in the listing as `;
  (unused) ...` (as `[kit] strip`); a module of which nothing is reached
  is not emitted at all (`; runtime: scratch (nothing used)`), so it is
  no file in the `.fdbg`; zeroed variables (`zxc_rt::BSS`) are placed
  only when kept code names them, and the heap region only when the heap
  routines are reached.
* **Every profile and runtime**: rom, kit, C and BASIC, debug and
  release; switch `rt-strip` (`--fno-rt-strip`, `ZXC_OFF=rt-strip`).
  With it off the output is byte-identical to before (checked on every
  game and the scoreboard). The runtime's sources are unchanged, so its
  contracts and `contracts_hold` are too; the debugger's runtime
  functions are the routines that were assembled, skipped when stepping
  as before.
* **Unreferenced compiled functions (`dead-fns`, `deadfns.rs`): release
  builds only, after optimisation, before the back end.** A function
  stays when it is `main`, an interrupt handler, `static` (the inliner
  already removes those it made dead), `used`, named by any hand-written
  assembler of the build (the project's asm, the Kit's modules and
  generated files, BASIC's `cold.asm`, inline ASM), in a fixed bank plan,
  has inline assembler that defines a global label (BASIC libraries
  enter one SUB's ASM from another's: `fastplot.bas`), or is reached from
  one that stays by a call, its address taken, or its address in a
  global's initial value (callbacks, handler tables, the Kit's hooks).
  Banking stubs and M11's outlining stubs are made later from what
  stays. 27 corpus functions, 1,405 B: non-`static` functions inlined
  everywhere or never called.
* **Keeping one**: C `__attribute__((used))` or `__used` (GCC's meaning),
  BASIC `#pragma zxc_used` before the SUB or FUNCTION.
* **Debug builds keep every function**, so the debugger can show and
  call them (debug builds do not inline, so this only keeps the ones
  never called). **Tools that call functions by name keep them too**:
  zx-unit builds with `zxc::project::build_project_for_calls` (`dead-fns`
  off, the rest as the project's own build), so `function = "wide"` and
  Kit 8's `call = "_cw_init"` (Cogwhistle) work in release projects; so
  do the AI's inspection tools (`compile`, `routines`, `call_routine`,
  `assemble`). The studio's build, the games, the AI's `build` and
  `run_build`, and so every tape, do drop them.
* **Unreferenced globals are not dropped.** Zeroed data costs no tape
  bytes, initialised C data is rare in what is unreferenced, and tools
  read globals by name (zx-unit's expectations and `symbols`, the
  debugger's watches, the games' state checks read every C global): the
  same exception as for functions would be needed for little gain.
* **`-Os` now costs runtime.** With whole modules both profiles linked
  the same runtime; linked by routine, `-Os`'s helper calls (shifts and
  multiplies release inlines) bring in routines release does not. On
  the scoreboard `-Os` is 138 B smaller in C and 366 B larger in
  runtime. A size decision that calls a helper should count the
  helper's bytes once per program (M12b).

### M12b step 1 decisions (cheaper calls, 2026-12-08)

Results and checks in PROGRESS.md "M12b step 1". Both are in `--next`
(on by default in release builds), each with its switch: `call-save`
and `stack-args` (`--fno-NAME`; `ZXC_NEXT_EXTRA=no-call-save` or
`no-stack-args` takes one out of a build for measurements).

* **`call-save`: a value is pushed across a call instead of written to
  its home and read back** (study item 3, as SDCC does). At a call, a
  dirty value in a register pair the callee changes (its IPRA set) is
  pushed before the call's other code and popped after the call (after
  the caller's pops of the stack arguments) into a pair the call leaves
  free (in the callee's set, none of its outputs; the pair itself
  first). It stays dirty: no home store is ever made for it unless the
  cache later needs one. Words in HL/DE/BC, bytes in any half (a byte
  in A goes as `push af` and comes back in a pair's high half, the call's
  byte result having A); one push may carry two bytes.
* **A register the callee keeps comes first.** With IPRA a callee's
  set is often smaller than the ABI's: a value worth keeping is moved to
  a spare register outside the callee's set and its inputs (`ld b,h / ld
  c,l`, 2 bytes and 8 T), and only pushed when there is none; an
  argument also stays where it is, so it is still in place for the call.
  A value already whole in a register the callee keeps is not written
  back (`spill_regs`). Before, the cache wrote such values home even
  though the callee left them alone (its `rescue` only runs when a
  register is overwritten, not at a call).
* **Runtime helpers too.** The 16-bit multiply, divide and remainder
  helpers (`helper16`) save the same way; their operands that die at the
  helper are no longer written home first (they were pinned as operands
  while the call's registers were written back: 8 bytes and 40 T for two
  words), kept alive by count until loaded, as a call's arguments are.
* **Only where it pays.** The value must be used again within six IR
  instructions of the call with no call or inline asm in between, or
  leave the block in a register (its boundary location). A value needed
  only after a further call, or leaving the block in memory, keeps the
  home store: pushed, it would be written back later anyway (push, pop
  and the store cost more than the store and the reload). Not across
  calls that save IX/IY, have output pointers, are indirect, Boriel
  conventions, or paste inline asm.
* **What the cache sees meanwhile.** The pushed values are not written
  back by `spill_regs` or the "argument still needed" pass; while the
  arguments are set up a pushed value that is not an argument may lose
  its register without a write-back (it is on the stack), while one that
  is an argument is written back as before if its register is needed
  (it may still be loaded from its home). SP moves are tracked as for
  any push, so the CFA stays right; during the call the variable is
  "optimised out" (in neither its register nor its home), which is
  honest. Debug builds are unchanged (stage 2 only). **Not in IX
  frames** (recursion, interrupt code, callbacks through assembler):
  there the debugger reads each caller's variables from its frame slots
  while a call runs (`debug.rs` `unwinding_and_parameters` asserts `n`
  in every `fact` frame), which a push or a register the callee keeps
  would hide (`Gen::call_save`). This costs Saltglass, all of whose
  functions have IX frames, 197 of the 227 bytes `call-save` saved it.
  Tried and not kept: saving temporaries in IX frames and leaving only
  the values a variable shows at home (Saltglass 8,289 B against 8,371):
  it passed the debugger's tests, but Skerry's attract soak then had one
  update 900 T over its budget (`skerry_attract_flies_at_its_rate`),
  not looked into within the time box. A stack location for a pushed
  variable (`Location::Frame(Sp, ..)` from the call on) would allow all
  of it.
* **`stack-args`: the static frame's copy of stack parameters keeps the
  register arguments with `exx`** instead of `push af/bc/de/hl` ...
  `pop` (study item 5, the cheap half): `exx / ld hl,n / add hl,sp / ld
  de,__f_name+o / ld bc,k / ldir / exx`, 6 bytes and 76 T less. The
  shadow pairs are free at a function's entry: the default ABI says
  every call clobbers them, IPRA's sets count `exx` as writing them, the
  Kit's ISR saves them, the ROM's IM 1 handler does not use them and the
  start-up saves HL' for BASIC. LDIR keeps A (an 8-bit first argument)
  and changes only flags, which are not live at the entry. Interrupt
  handlers (IX frames anyway) are left alone.
* **Callers storing into the callee's static slots (the other half of
  item 5) is not built.** It only pays if the callee drops its stack
  entry, and functions are called by name with the stack ABI from
  outside the compiler: zx-unit's tests, the debugger, ferrite-ai's
  `call_routine`, hand-written asm. Keeping both entries costs the
  callers a byte per stack word (`ld (nn),hl` against `push`/`pop`) for
  T-states only. Doing it for `static` functions no tool can name, with
  a second entry, is left for later (PROGRESS.md "M12b step 1", left).

### Register allocation round 1 decisions (2026-12-08)

The diagnosis and numbers are in PROGRESS.md "Register allocation,
round 1". Decisions:

* **The cheap in-block fixes first, the search later.** The blit twin's
  row lost half its time inside the row (a pair wasted on `s + 1`, the
  spill it forced, loads through A) and half to loop-carried values in
  homes. Fixing the first half let the existing search (`ra::choose`)
  take the boundary registers by itself, so the global allocator was not
  touched this round. Game code (Glimmerwood 2) loses mostly to loop
  counters and invariants in homes: that is the next round's work.
* **`ptr-chain` in the IR, not in the back end**: rewriting `p + K2` as
  `(p + K1) + d` keeps the IR in SSA with exact liveness, so coalescing,
  the search and the debugger see the shorter life of `p` directly. Loop
  walking pointers (`loop-iy`'s candidates) are skipped: chained
  addresses would hide every field from IY.
* **`fold-load` defers a load to its one use** rather than adding a
  pattern to the selector: the load emits nothing, its pointer's use is
  counted at the ALU instruction (so the pointer stays live), and any
  other path that meets the byte loads it there (`materialise`). Rules
  that came from failures: nothing but loads between the load and its
  use (Saltglass: a pointer held in HL across address arithmetic was
  spilled), never across the definition of a value sharing the pointer's
  coalescing class (a generated program: `p + 2` passed back as the next
  `p` overwrote `p`'s home while the deferred load still needed it), the
  caller's register locks kept around the deferred load, and HL used
  only when the pointer is in HL or DE or HL is free.
* **`lazy-phi`**: the lazy bytes of M9 excluded block parameters because
  extending their life could overlap another member of the class; the
  same check as `fold-load`'s (no class value defined between) makes them
  safe.
* **Debugger**: a folded byte is never bound to a variable (planned so).
  A pointer stepped in place by `ptr-chain` loses its register location
  until its next binding, documented (−0.1 point of locations known on
  the benchmark).
* **No new peephole forms**: all three are selection and IR changes, so
  no superoptimiser proof; correctness comes from tests/ra1.rs (exact
  code, and 300 generated programs by default, 3,000 run, against the IR
  interpreter) and `fuzz_10000`.

### Register allocation round 2 decisions (2026-12-08)

The measurements and checks are in PROGRESS.md "Register allocation,
round 2". Round 1's "next rounds" items 1, 7 and 3 were built (item 2,
hoisting, was not reached). Four switches, grouped as `ra2`, all four
`--next` defaults (`--fno-NAME`; `ZXC_NEXT_EXTRA=no-NAME` or `no-ra2`
takes them out, `NAME` or `ra2` puts them in a release build without
`--next`). Each became a default only with Glimmerwood 2 smaller and
faster, Saltglass and the benchmark not worse, and every gate passed:

* **Item 1 split in two: no free register, and rare calls.** The blit
  twin's row loop has no register free across its body (HL the screen
  address, BC `hi` and `lo`, DE the sprite pointer), so its counter cannot
  have one without the asm's `push hl ... pop hl` restructuring, which
  the register cache cannot express. What it can do cheaply is step the
  counter where it is: **`mem-ctr`** (isel.rs `mem_step`) decrements a
  DJNZ counter that the search left in its home in place, at its latch:
  `ld hl,home / dec (hl)` when HL holds nothing still needed (21 T and 4
  bytes against `ld a,(home) / dec a / ld (home),a`, 30 T and 7 bytes; HL
  is usually free at a latch, the body's address having died), or `dec
  (ix+d)` in an IX frame (23 T and 3 bytes against 42 T and 6, no register
  at all). The latch's test reads the decrement's Z flag (M10a's
  `zf`), and the edge back finds the new count in its home, so nothing
  else changes. Only the DJNZ counters (`djnz_ctr`, the counter's last use
  is its decrement), so A is never needed there. Taking HL is noted as a
  clobber for the search's next attempt like any other write; in the
  Kit's demo-c that moves a counter from H (`dec h`) to memory (+7 B, run
  once). Not noting it fixed demo-c but made Glimmerwood 2 8 B bigger
  (`flare_ring`) and moved a write in its attract mode across the beam,
  changing a golden picture (the screen memory the same, see PROGRESS.md
  "Gates"), so it was left as it is.
* **Rare calls inside loops weigh less: `cold-calls`.** The diagnosis
  found Glimmerwood 2's counters in homes because blocks that call (a
  collision, a lantern lit) weigh as much as the loop's hot path in
  `ra::choose`'s penalties and in the estimate, so a register the call
  clobbers looked as dear as a home. `ra::cold_calls` gives such blocks
  (inside a loop, containing a call, not dominating every latch) an
  eighth of their weight, in every use of `bw`: M10a's `loop-freq` idea
  narrowed to calls (blocks without calls keep their loop's weight). Built
  for every loop first, it made `step` 2.4 % faster but Glimmerwood 2 49
  bytes bigger and Saltglass's median 0.03 % slower, for three reasons,
  each answered:
  * the saves in the rare blocks were stores: a value needed after a run
    of calls is stored once by `call-save`'s rule (a push per call costs
    more T than one store and one reload), and a byte saved through A
    while A holds an argument is `push af / ld a,r / ld (nn),a / pop af`.
    In a cold block the T-states hardly matter and the bytes do, so
    `worth_saving` lets a value be pushed across each call of the run (2
    bytes a call): Glimmerwood 2's bank 1 went from +36 to −16 bytes;
  * in IX frames (all of Saltglass) `call-save` does not push at all, so
    every save was a store: `cold-calls` is off there;
  * in loops whose calls are their work (`hud_digits`: three digits, each
    printed when it changed; `flare_ring`) a call block is not rare, and
    the estimate then preferred worse code on the real path. Only the
    loops that walk a table through IY (`loop-iy`'s, the game-object
    loops, where a call is an event) are weighed so.
  So restricted, it is smaller and faster on Glimmerwood 2 and changes
  nothing in Saltglass or the benchmark (ROM runtime: no IY loops), so it
  is a default with the other three. tests/ra2.rs's generator has such a
  loop in every program (a table walked through IY with rare calls; IY
  used in 2,968 of 3,000).
  Tried and dropped: the cold weights in the estimate only (step −0.8 %,
  +11 B), and for the counters' penalties only (the same code), divisors
  4 and 2 (as big). Next: a frequency check where there is one (the PGO
  profile), and other table loops (pointers in pairs).
* **Item 7, `chain-walk`, in the selector, not in `ptr-chain`.** Round 1
  measured that not chaining word accesses loses more elsewhere (Swarm
  30 B). The back end instead knows that a word store through HL leaves
  HL at `p + 1`: when the next instruction that emits code is `p + c` (1
  <= c <= 4) and is `p`'s last use, the store does not rescue `p` into
  another pair (`walk_skip`), and `p + c` is `inc hl` from the walked HL
  (`walk`/`walk_in`, valid for that one instruction; constants and
  addresses in between emit nothing). Low Orbit's `on_actor` loses the 12
  bytes round 1 added.
* **Item 3, `jump-thread`, after branch relaxation and never larger**
  (peep.rs `thread_jumps`). Threaded before relaxation it moved targets
  out of `jr` reach (GW2 +28 B), so it runs after: a `jr` is retargeted
  only to a label in its reach, a `jp` stays a `jp`, and relaxation runs
  again (it can only shorten). Positions do not move, so one pass is
  exact. The jump that was skipped stays (code may fall into it): the
  line table keeps every statement's address, but a breakpoint on a
  statement that is only a jump (`continue;`, the end of an `if`) is not
  hit on the paths that now skip it, as with any optimised code. No
  superoptimiser proof applies (it compares straight-line code); the
  generated programs of tests/ra2.rs (switches, `continue`, `break`,
  nested ifs) and `fuzz_10000` check it.
* **No new straight-line peephole forms.** `mem-ctr` and `chain-walk` are
  instruction selection (`dec (hl)` and `inc hl` chosen by the selector,
  the cache told what they leave), and `jump-thread` changes only jump
  targets, so the superoptimiser has nothing to prove; correctness comes
  from tests/ra2.rs (exact code and 300 generated programs, 3,000 run once,
  against the IR interpreter) and `fuzz_10000`. The `worth_saving` change
  (a push per call in a cold block) is the same `call-save` mechanism
  over more calls.
* **The debugger.** `mem-ctr` leaves the counter in its home (a DJNZ
  counter is a reversed copy with no variable bound in release builds);
  `chain-walk` ends the location of a variable bound to `p` at the store
  (as `ptr-chain` does); `cold-calls` puts counters in registers, which
  the debugger follows as any register location (and `peep::djnz` already
  leaves a `dec b` alone where a variable is shown in B). Measured: the
  debug-quality figure (release builds: 91.1 % of 762 statements with a
  breakpoint, 80.0 % of 6,687 variable-statement locations known) is the
  same with and without round 2.

## References (public documentation consulted)

* Boriel ZX BASIC documentation, <https://zxbasic.readthedocs.io/en/latest/>:
  types, syntax, reserved identifiers, DIM, operators, FUNCTION, ByRef,
  FASTCALL, STDCALL, ASM, TYPE, CAST, zxb command line, 128K paging, debug
  file format. Repository README (licences) at
  <https://github.com/boriel-basic/zxbasic>; PyPI release list.
* SDCC Compiler User Guide (4.3.3 Z80 calling conventions, 3.5.12
  `__preserves_regs`), <https://sdcc.sourceforge.net/doc/sdccman.pdf>.
* z88dk calling conventions (`__z88dk_fastcall`, `__z88dk_callee`,
  `__smallc`), z88dk wiki.
* P. K. Krause, "Optimal Register Allocation in Polynomial Time" (CC 2013)
  and "Bytewise Register Allocation" (SCOPES 2015).
