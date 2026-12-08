# zx-basic: Sinclair BASIC to native code

Compiles the BASIC program in a `zx::Machine` (or a text listing) to native
code with LLVM and runs it against the machine's screen, keyboard and
sound, so a program typed on the emulated Spectrum runs hundreds of
thousands of times faster while its output appears on the Spectrum's screen
exactly as the ROM would draw it.

```rust
let mut prog = zx_basic::compile_from_machine(&machine)?;   // PROG..VARS
machine.set_cpu_held(true);
loop {                                                       // once per frame
    match prog.run(&mut machine, Duration::from_millis(15)) {
        RunState::Finished(report) => break,                 // "0 OK, 40:1" is on screen
        RunState::Running | RunState::Waiting => {}
    }
    machine.run_frame();
}
zx_basic::return_to_editor(&mut machine);                    // ROM editor carries on
machine.set_cpu_held(false);
```

## API

| item | |
|---|---|
| `compile_from_machine(&Machine)` / `compile_from_machine_with(&Machine, Options)` | the tokenised program between PROG (23635) and VARS (23627) |
| `compile_listing(&str)` / `compile_listing_with` | a text listing (`10 PRINT AT 10,6;"HI"`), like `spectrum/tools/bas2tap.py` accepts; also `\a`..`\u` (UDGs), `\` + two of ` '.:` (block graphics), `\{n}` (any code), `£`, `©` |
| `compile_bytes(&[u8], Options)` | tokenised program bytes |
| `tokenize_listing(&str) -> Vec<u8>` | text to the bytes the ROM would hold: tokens, hidden 5-byte numbers computed by a port of the ROM's DEC-TO-FP, the 6 bytes reserved after DEF FN parameters |
| `Program::run(&mut Machine, Duration) -> RunState` | resumes where it stopped; `Running` (budget used), `Waiting` (PAUSE, BEEP, INPUT, an INKEY$ polling loop), `Finished(Report)` |
| `Report { code, message, line, statement }` | `code` '0'..'9','A'..'R'; `message` e.g. `"0 OK, 40:1"` |
| `CompileError { line, statement, message }` | e.g. `"LPRINT not supported natively", 20:1`; the frontend should then let the ROM run the program |
| `Options { exact_arithmetic }` | `false` (default): f64; `true`: the ROM's 5-byte arithmetic, bit-exact |
| `Program::set_throttle(Option<u32>)` | optional cap of work per frame for BASIC games written for the ROM's speed (`Some(n)`: about n loop iterations per frame, PRINT/PLOT counting extra; a few dozen is roughly the ROM's pace for simple loops) |
| `return_to_editor(&mut Machine)` | set the Z80 up to continue in the 48K ROM's MAIN-2 (editor) with a fresh GO SUB stack, as after a report |
| `romfp` (public module) | the ROM's floating point: arithmetic, functions, PRINT-FP, DEC-TO-FP |

**Frontend integration.** The natural hook is the ROM's RUN command routine
(0x1EA1): with a breakpoint there (the test harness does this), the memory
is exactly as the ROM is about to run the program; compile, hold the CPU,
call `run` once per frame before `run_frame`. Each call after the first
counts as one 50 Hz interrupt (FRAMES += 1 and the ROM's KEYBOARD routine:
KSTATE, LAST-K, the new-key flag, repeat delays). When it finishes, the
report is printed in the lower screen, the system variables are as the ROM
leaves them (ERR-NR, PPC, SUBPPC, OLDPPC/OSPCC for CONTINUE, TV-FLAG ...),
and the variables are written into the VARS area in the ROM's format, so
after `return_to_editor` the user can `PRINT` them or `CONTINUE` after a
STOP. A program that does not compile (CompileError) can simply be left to
the ROM. `Program` is `Send`.

## Language

Statements: LET, PRINT (AT, TAB, `; , '`, embedded INK/PAPER/FLASH/BRIGHT/
INVERSE/OVER, `#stream` for 0/1 (lower screen) and 2; `#3` output is
dropped), INPUT (prompts and print items, AT, LINE, numeric expressions
evaluated like the ROM's, several items, through the lower screen and the
ROM's keyboard decoding), CLS, BORDER, INK, PAPER, FLASH, BRIGHT, INVERSE,
OVER, PLOT, DRAW (lines and arcs), CIRCLE, IF ... THEN, FOR ... TO ... STEP /
NEXT, GO TO, GO SUB, RETURN (computed targets too), REM, STOP, RUN, CLEAR,
DIM (numeric and string arrays, any number of dimensions), READ / DATA (items
are expressions) / RESTORE, RANDOMIZE, DEF FN / FN (numeric and string,
string parameters, nesting), POKE, OUT (border), BEEP, PAUSE.

Functions: SIN COS TAN ASN ACS ATN LN EXP SQR INT ABS SGN RND PI VAL VAL$
STR$ CHR$ CODE LEN INKEY$ PEEK IN POINT ATTR SCREEN$ USR "a" BIN, slicing
(`a$(2 TO 5)`, `a$(3)`, `a$( TO n)`, `(x$+y$)(2)`, string-array elements and
slices `b$(2,3 TO 4)`), string comparison, `^`, AND/OR/NOT with Sinclair
semantics (`x AND y` = x if y<>0 else 0, `x OR y` = 1 if y<>0 else x,
`a$ AND n`), the ROM's priorities (functions bind tighter than `^`, unary
minus 9, NOT 4, AND 3, OR 2).

Compile errors ("not supported natively"): LIST, LLIST, LPRINT, NEW, SAVE,
LOAD, VERIFY, MERGE, COPY, OPEN #, CLOSE #, CAT, FORMAT, MOVE, ERASE,
CONTINUE inside a program, USR with a machine-code address, `INKEY$ #`, and
syntax errors.

Semantics follow the ROM, including: FOR with an empty range skips to the
statement after the first matching NEXT in the program text (the ROM's
LOOK-PROG search, statement numbering with THEN as a separator, "I FOR
without NEXT"), the looping point being the statement after FOR "whether it
exists or not"; NEXT for an unknown variable is "2", for a non-FOR one "1";
LET evaluates the destination's subscripts before the value; strings are
assigned Procrustean into slices, array elements and 1-D arrays; DIM
replaces an existing array (or simple string); GO TO past the last line ends
with "0 OK" at the GO TO; line numbers above 61439 are "B"; FIND-INT rounding
(`floor(x+0.5)`, negatives "B"), AT and PLOT taking the magnitude of
negative arguments, POKE/OUT two's complementing negative values, CLEAR's
RAMTOP checks, BEEP's range checks, PAUSE 0 and the new-key flag, BREAK
(CAPS SHIFT + SPACE, "L BREAK into program"), STOP in INPUT ("H"), cursor
down in INPUT ("H"), RND = the ROM's seed sequence, RANDOMIZE 0 using FRAMES.
Error reports have the ROM's codes, messages (read from the ROM's table) and
line:statement.

## Architecture

* **tokens.rs** - token table, listing tokeniser (keywords at word
  boundaries, hidden numbers via `romfp::dec_to_fp`, DEF FN slots).
* **parse.rs** - tokenised lines to an AST with the ROM's rules: NEXT-CHAR's
  skipping of spaces and control codes, hidden numbers read like
  S-DECIMAL does at run time, SCANNING's priorities, type checking,
  statement numbering, static DEF FN lookup (first DEF FN at a statement
  start, as LOOK-PROG finds it), the FOR -> NEXT search, DATA items as
  expressions.
* **codegen.rs** - the whole program becomes one LLVM function
  `basic_main(rt, vars)`. Every statement is a basic block; entry is a
  `switch` on `rt.resume`. Back-edges (GO TO, NEXT, RETURN, computed jumps)
  decrement a work budget in the runtime header; at zero `rt_check` looks at
  the clock, the BREAK key and input polling, and the function may store the
  target's id and return (Running/Waiting); the next call continues there.
  PAUSE, BEEP and INPUT are wait points that return and poll once per frame.
  Numeric variables (and each FOR variable's limit, step and looping
  statement) are f64 slots behind a `noalias` pointer, so runtime calls do
  not force them to be reloaded and constant FOR parameters fold away
  (loop variables still live in L1 memory, not registers, because of the
  many exits a loop body has); numeric array elements are addressed inline from a
  descriptor (with the ROM's subscript checks); arithmetic is inline f64 with
  the ROM's range rule (|x| > 1.7014118e38 or x/0 is "6 Number too big"),
  SIN/COS/SQR/INT/ABS are LLVM intrinsics, the rest runtime calls. DEF FNs are
  separate functions (numeric parameters as arguments). Strings use a runtime
  string stack. Errors set `rt.err`; generated code branches to a
  per-statement report block. Optimised with LLVM's O2 pipeline, JIT-compiled
  with MCJIT (very long programs use the backend's fast register allocator).
* **rt.rs, ffi.rs** - the runtime and its `extern "C"` entry points. It works
  on a 64K memory image (RAM read from the machine at the start, written
  back by dirty 256-byte pages after each `run`, the screen through
  `screen_mut`), so system variables live where the ROM keeps them and PEEK/
  POKE of them work. Also: string and array variables, DATA pointer, GO SUB
  stack, the KEYBOARD/KEY-SCAN/K-TEST/K-DECODE ports, INKEY$, reports
  (MAIN-4's printing), RUN/CLEAR, writing the variables back to VARS.
* **screen.rs** - PRINT-OUT, PO-ANY, PR-ALL, PO-ATTR, PO-SCR (upper and
  lower screen), CL-SET, CL-SCROLL, CL-LINE, CLS, CLS-LOWER, TEMPS, CO-TEMP
  (colour items), PO-TOKENS/PO-MSG, channel opening, ported routine by
  routine.
* **gfx.rs** - PLOT-SUB, DRAW-LINE (the ROM's Bresenham variant), DRAW with an
  angle and CIRCLE: their Z80 glue is ported and their calculator code
  (CD-PRMS1, the arc loop, ...) is executed from the ROM image by
  `romfp::Calc`, so every arc segment is computed with the ROM's arithmetic.
  POINT, ATTR, SCREEN$.
* **romfp** (now the crate `crates/zx-romfp`, re-exported here as
  `zx_basic::romfp`, so the compilers can use it without LLVM) - the ROM's
  5-byte floating point: addition, multiplication
  (with its integer short cuts), division (with the 34th-bit bug), truncate,
  normalisation, ported at register level; the calculator interpreter runs
  the ROM's own literal sequences (SIN, COS, TAN, ASN, ACS, ATN, LN, EXP,
  SQR, `**`, INT, the series generator) out of the ROM image; PRINT-FP,
  DEC-TO-FP, E-TO-FP, FP-TO-BC. Tested bit for bit against the real ROM
  routines run on the Z80 core.
* **eval.rs** - an expression interpreter over the runtime for what is only
  known at run time: VAL, VAL$, DATA items, typed INPUT values.
* **input.rs** - INPUT's editor: the ROM's key codes (L/C/E/G modes, CAPS
  LOCK, E-mode colour codes, DELETE, cursor left/right, EDIT, STOP, ENTER),
  the prompt and echo through the K channel, the flashing cursor and error
  marker (OUT-FLASH), INPUT's end handling (S-POSN adjustment, CLS-LOWER).

## Exactness

What the tests check byte for byte against the ROM (screen memory, border,
report): PRINT formatting of numbers (the exact PRINT-FP port), positions,
TAB/AT/commas, colours (ATTR-T/MASK-T/P-FLAG, PAPER/INK 9, 8), OVER/INVERSE,
tokens and control codes in strings, UDGs (UDG and CHARS read from memory),
scrolling, the lower screen growing, PLOT/DRAW/arcs/CIRCLE in all octants
and sizes with OVER 1, POINT/ATTR/SCREEN$, the INPUT display while typing,
RND sequences, error reports.

Where results can differ, and why:

* **Arithmetic (default mode)** is f64, the ROM's is 40-bit (32-bit mantissa,
  truncating division, rounding on operand alignment). Integers (below 2^32)
  behave exactly; literals keep the ROM's own 5-byte values; numbers are
  rounded to 40 bits before printing. Differences show in low bits, e.g.
  `10^2=100` (the ROM computes EXP(2*LN 10) = 99.999999...), `SIN PI` (ROM 0,
  f64 1.2E-10), summing 0.001 a thousand times (ROM 0.99999998, f64 1),
  `INT (1/3*3)`. To keep loop counts identical, NEXT adds and compares with
  the ROM's arithmetic whenever the value or step is not an integer.
  `Options { exact_arithmetic: true }` uses the ROM's arithmetic for
  everything (integers still on the fast path, since both agree there):
  bit-exact results, 10-100x slower than f64 for non-integer work.
* **Speed and time**: FRAMES advances once per `run` call; a program polling
  INKEY$/IN/the keyboard or FRAMES system variables more than 64 times in a
  frame yields until the next frame (inputs only change between frames).
  Programs that rely on BASIC's slowness for timing run far too fast unless
  throttled. PAUSE counts frames exactly like the ROM. BEEP queues the tone
  and waits while more than one frame of sound is queued (the ROM blocks for
  the whole tone).
* **"scroll?"** is never asked: the display scrolls as if a key had been
  pressed (SCR-CT is reset like the ROM does after the prompt).
* **Memory**: "4 Out of memory" uses an estimate (free memory between the
  workspace and RAMTOP at RUN against the bytes the ROM would use for the
  variables and the GO SUB stack), not the real calculator stack/workspace.
* **IN** reads the keyboard half-rows (EAR low); other ports give 255
  (Kempston etc. are not visible through the machine API). **OUT** sets the
  border only. `PRINT #3` output is dropped.
* **INPUT**: a rejected entry gets the rasp and the flashing `?` where the
  syntax check stopped, as in the ROM (the position can differ by a
  character for some errors); EDIT clears the line, cursor up is ignored.
* The ROM's undefined behaviour is not reproduced (e.g. CLS-LOWER with
  DF-SZ 0 trashing memory).
* After the program, the GO SUB stack and DATADD are not reflected in the
  ROM's state; `return_to_editor` assumes the 48K BASIC ROM is paged.

## Tests

`cargo test -p zx-basic` (from `ferrite/`). Each program is tokenised,
loaded into a 48K machine as LOAD leaves it, `RUN` is typed; the reference
run continues on the emulated ROM (with "scroll?" answered like the native
side), the native run starts from the identical state at the ROM's RUN
routine. Final screen (6912 bytes), border and report must be identical.

* `basic.rs` (19): PRINT of numbers of all magnitudes, positions, colours,
  scrolling, strings and slicing, arrays, FOR/NEXT edge cases, GO SUB
  nesting, computed GO TO/GO SUB, DATA/READ/RESTORE, DEF FN, RND, logic,
  19 error reports, PLOT/DRAW/CIRCLE, lines in all octants and 12 circle
  radii, SCREEN$/ATTR, PEEK/POKE/UDGs.
* `programs.rs` (22): PRINT corners (wrapping, TAB > 31, negative AT, control
  codes, tokens, block graphics), lower screen, OVER/INVERSE/PAPER 9,
  CLEAR/RUN, jumps, 30 more error reports, string arrays, type-in style
  programs (bouncing ball with BEEP, sine plot, sieve, maze, text adventure,
  colour bars, UDG definition), a program typed on the ROM's own editor,
  hand-back to the ROM editor (PRINT of the variables, CONTINUE), compile
  errors, a 400-line program, VAL/VAL$ with variables, the lower screen
  growing, a custom character set via CHARS (PRINT and SCREEN$).
* `io.rs` (12): INKEY$ with key presses, INPUT with typing (strings,
  numbers, expressions, LINE, several items, array element, DELETE, an
  undefined variable), the INPUT display frame by frame (also a rejected
  entry with its `?` marker), INPUT AT and long prompts, PAUSE/FRAMES, BEEP
  waiting and range errors, BREAK, throttle, exact-mode programs that differ
  in f64.
* `romfp.rs` (4, testing the `zx-romfp` crate): all arithmetic and comparison literals, 16 functions,
  PRINT-FP and DEC-TO-FP against the ROM routines run on the Z80 core (a
  separate 60000-sample run had no mismatch either).
* `fuzz.rs` (1): random token soup and mutated programs compile or are
  rejected and run without crashing (also run with 3000 cases).
* `bench.rs`: the benchmarks below (`--ignored`).

All 58 pass.

## Benchmarks

`cargo test -p zx-basic --release --test bench -- --ignored --nocapture`:
ROM = emulated 48K at normal speed, seconds of emulated time from RUN to the
report; native = wall time of `run` (compile time separate); all outputs
identical to the ROM's in both modes.

| program | ROM | native (f64) | speedup | compile | exact mode | speedup |
|---|---:|---:|---:|---:|---:|---:|
| nested loops (40000 NEXTs) | 190.0 s | 0.199 ms | 950 000 x | 14 ms | 0.195 ms | 970 000 x |
| arithmetic (+ - * / INT) | 64.7 s | 0.045 ms | 1 400 000 x | 10 ms | 0.585 ms | 110 000 x |
| SIN/COS/SQR | 212.9 s | 0.043 ms | 4 900 000 x | 10 ms | 4.76 ms | 45 000 x |
| prime sieve (3000) | 82.5 s | 0.103 ms | 800 000 x | 17 ms | 0.104 ms | 800 000 x |
| Mandelbrot with PLOT | 1292.2 s | 0.202 ms | 6 400 000 x | 18 ms | 13.6 ms | 95 000 x |
| strings (concat, slices) | 11.8 s | 0.079 ms | 150 000 x | 14 ms | 0.099 ms | 120 000 x |
| PRINT with scrolling | 25.7 s | 0.212 ms | 120 000 x | 9 ms | 0.213 ms | 120 000 x |

Compile time grows about linearly: 50 lines 65 ms, 400 lines 1.1 s, 800
lines 0.6 s (fast register allocator above 15000 instructions; measure with
`cargo run -p zx-basic --example compiletime -- 400`). Debugging:
`ZX_BASIC_DUMP_IR=1`, `ZX_BASIC_TIME=1`, `ZX_BASIC_PASSES=...`,
`ZX_BASIC_CG=0..3`.

## Known gaps

* Machine code (USR n), files, the printer, streams other than 0-3, INKEY$#.
* CONTINUE inside a program; entering a program other than by RUN (GO TO n
  from the editor keeps no existing ROM variables).
* 128K BASIC (PLAY etc.); 128K machines work in 48 BASIC.
* Some INPUT editing keys (see above).
* Faithful "scroll?" prompting; exact free-memory accounting.
