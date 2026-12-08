# z80-jit: an LLVM recompiler for the Z80

`z80_jit::LlvmEngine` is a `z80::fast::Engine` for Ferrite's turbo / warp
modes. It runs hot Z80 code (games, demos, the Spectrum ROM's BASIC
interpreter and floating point calculator) as native code generated with
LLVM 22 (inkwell 0.11), and it is **observationally identical** to the
reference engine `z80::fast::Interpreter`: same registers (F's X/Y bits, WZ,
Q, R with bit 7, IFF1/IFF2, IM, `halted`, `ei_pending`, `ld_a_ir`), same
memory, same T-state count, the same I/O calls with the same `t` in the same
order, and the same exits (`Time`, `Halt`, `Ei`, `Stop`), **including where
`run` stops for `until`** (no overshoot at all).

```rust
machine.set_engine(Box::new(z80_jit::LlvmEngine::new()));
machine.set_cpu_speed(256);
```

Needs LLVM 22 (`/usr/lib/llvm/22`, see `.cargo/config.toml`).

## Design

### Tiering

1. **Interpreter first.** Cold code runs through `Z80::step` (the
   cycle-exact reference core) on an adapter bus that reads and writes
   memory through the `MemoryMap` pointers and checks every store against
   the code map (below). It runs a block at a time (until a control
   transfer, a compiled block, a stop point, `until`, HALT, EI, or a memory
   map change). Every block start the dispatcher reaches counts up.
2. **Hot block → region.** When a block start has been reached
   `hot_threshold` (24) times, the region former takes it as the *root* and
   follows static control flow (fall-through, jump/branch targets, call
   targets, call return points, RST) into blocks that have been reached at
   least twice, up to 192 blocks / 1000 instructions. The region is one LLVM
   function.
3. **Background compilation.** Regions are compiled on background threads
   (half the cores, at most 4) while the interpreter keeps running. A thread
   takes what is waiting (up to 4 regions / 400 instructions) and compiles it
   as one module, to amortise LLVM's fixed cost per module (~3-5 ms) without
   making the hot loop wait behind a huge batch. While a region is queued,
   all of its blocks are marked pending so they do not request overlapping
   regions. Every batch has its own LLVM context, so a finished batch shares
   nothing and is moved to the engine's thread, where it lives as long as
   one of its regions is alive. `Options { background: false }` compiles
   synchronously (deterministic; used by most tests).

### Blocks

A block is a straight run of instructions in one 16 KB slot, ending after a
jump/call/ret/rst/djnz/jr/`JP (HL)`/RETN/RETI, HALT, EI, or a repeating block
instruction (LDIR, CPDR, INIR, OTDR...), before a stop point, before an
instruction that cannot be compiled, or after 64 instructions. One
instruction is what one `Z80::step` executes: a whole DD/FD prefix chain
plus the instruction it modifies. Blocks are keyed by
**(slot, memory id, offset)** (`MemoryMap::id`), so code in a paged bank is
found again when the bank comes back, and the same address in different
banks is different code.

OUT instructions do not end a block: the trampoline returns whether the
memory map changed, and if so the function leaves right after that
instruction.

### Generated code

`translate.rs` mirrors `z80::exec` instruction by instruction: every fetch,
read, write, internal and I/O cycle adds the same T-states in the same
order, I/O gets the same `t` (`Interpreter` passes the T-state of the last
cycle of the I/O access), and F, Q, WZ, R are computed bit for bit (X/Y,
the SCF/CCF Q rule, MEMPTR everywhere, the 2018 rules for interrupted block
instructions, `OUT (C),0`, DD CB register copies, ...).

* **State.** A function is `void region(State* noalias)`. `State` (in
  `state.rs`, `repr(C)`) holds the registers, `t`, `until`, the memory map
  (read/write pointer and code map per slot, memory ids) and a pointer to the
  I/O context. The hot registers (A F B C D E H L IX IY SP and T) are loaded
  into allocas on entry and stored back on exit; SROA makes them SSA values,
  so flags that are overwritten before they are read disappear (`bdce`
  drops unused flag *bits*, e.g. everything but C of an ADD followed by
  INC). Rarely used state (alternate registers, WZ, Q, the R counter, I, IM,
  IFFs, the EI / LD A,I latches) is read and written in `State` directly;
  `noalias` lets GVN/DSE forward and drop those accesses within a block.
  Keeping them out of the phis at every join made code generation ~25%
  cheaper. Flags are computed arithmetically (no table loads, `ctpop` for
  parity) so LLVM can reason about every bit.
* **Memory.** A read is `read[addr >> 14][addr & 0x3FFF]`. A store writes
  through `write[slot]` and then reads the code map byte for the target; the
  result is OR-ed into a flag and the address recorded, branch free. After a
  storing instruction a single branch leaves the function if the flag is
  set.
* **Control flow inside a region** is direct: a static target in the region
  is a `br` to that block's *landing*. A landing checks `t + prefix_t <
  until`, where `prefix_t` is the static T-state count of all of the
  block's instructions but the last: if it holds, the interpreter would run
  every instruction of the block, so the compiled block runs whole;
  otherwise the function leaves and the dispatcher interprets the block,
  stopping exactly where `Interpreter` would. Coming from another slot, or
  through a dynamic jump, the landing also checks that the slot still holds
  the memory id the block was compiled from. Dynamic targets (RET, RET cc,
  `JP (HL)`, RETN, volatile jump targets) go through a `switch` over the
  region's block addresses, so call/return pairs and table jumps inside the
  region stay in native code. Stop points are never entered from inside.
* **Repeating block instructions** are loops inside the function, one
  iteration per `step` with `t < until` checked before each further
  iteration, leaving after an iteration that stored into code or changed
  the memory map (OTIR). A prefixed repeat, or one at a stop point, leaves
  after each iteration instead.
* **Between regions** control returns to the dispatcher (`Inner::run`),
  which looks up the next block and calls its region. That costs a few tens
  of ns, which is why regions are as large as they are.
* **I/O** calls `extern "C"` trampolines (`jit_in`, `jit_out` in
  `state.rs`) with the T-state, which call the `dyn FastBus`.
* **Pipeline.** `sroa, early-cse, instcombine, simplifycfg, gvn, dse, bdce,
  instcombine, simplifycfg` and MCJIT at `CodeGenOptLevel::Default`. That
  pipeline is ~4x cheaper than `default<O2>` and its code is faster
  (ZEXDOC 12.8 vs 10.6 G emulated T-states/s at the time of the
  comparison). `OptimizationLevel::None` codegen is 8x cheaper but its code
  is slower than the interpreter.

### Self-modifying code, invalidation

* **Code map.** For every memory id, one byte per byte of memory: non-zero
  where a live region depends on that byte. Every store (compiled or
  interpreted) checks it. A store into compiled code invalidates exactly the
  regions whose blocks contain that byte (per-256-byte-page lists of
  regions), the code map pages are rebuilt from the remaining regions, and a
  running function leaves after the storing instruction (so the rest of the
  modified block never runs). Data stores next to code cost nothing.
* **Volatile bytes.** Each byte counts how often it was modified while
  compiled. Operand bytes (n, nn, d, e) modified once are compiled as
  run-time loads (immediates, displacements; jump targets become dynamic
  jumps) and are not part of the code map, so the classic `LD (patch+1),A
  ... patch: LD B,0` stays compiled. An opcode byte modified three times is
  left to the interpreter (the rest of the code around it stays compiled).
* **Verification instead of throwing code away.** `invalidate()` only bumps
  a generation counter; every region is compared with memory before it next
  runs (its compiled bytes against the current memory, ROM included). A
  `POKE` or `m.poke(23692, ..)` every frame therefore costs a memcmp, not a
  recompile. RAM regions are also verified once per `run` call, because the
  machine executes instructions itself between calls (it accepts interrupts,
  pushing onto the stack, and steps the instruction after EI and at stop
  points), which write memory behind the engine's back. This is skipped when
  `run` resumes exactly where the previous one returned (same `t` and an
  identical CPU state: any instruction or interrupt advances T and R), e.g.
  when a harness calls `run` again after an `Ei` exit.
* **Memory map changes.** `output()` returning true makes the running
  function leave after the instruction; the dispatcher refetches the map.
  Which memory a slot *writes* (for the code map) is found by matching
  write pointers with the read pointers of known memory ids, so ROM writes
  into the scratch page never invalidate anything. Regions compiled from a
  bank that is paged out are kept and used again when it comes back.
* **Stop points.** Adding a stop point kills the regions that cover it and
  discards background results compiled before; removing one changes nothing
  (compiled code just returns to the dispatcher there).
* **Freeing code.** A batch's machine code is dropped when all its regions
  are dead, at a point where none of it can be running. If self-modifying
  code churns through more than 4096 regions and dead ones dominate,
  everything is flushed.

### unsafe and Send

`unsafe` is confined to: the raw memory map pointers (valid for the
duration of `run` per the `FastBus` contract, refetched when the map
changes), the per-slot entry and code map pointers (into boxes the engine
owns and never frees while alive), calling the compiled functions
(`void(State*)`, verified before use), the I/O context pointer to the bus on
`run`'s stack, and the per-batch LLVM context (created with `Box::into_raw`,
freed after the batch's module and execution engine). Each site has a
`SAFETY` comment. `LlvmEngine` implements `Send` manually: it owns
everything LLVM it uses exclusively, LLVM objects are not tied to the
creating thread (they only must not be used concurrently), and `Engine`
methods take `&mut self`; the compiler threads share only channels with it.

## Coverage

Every opcode is compiled: all of the unprefixed, CB, ED (including the
undefined 8 T NOPs, the NEG/RETN/IM mirrors, `IN F,(C)`, `OUT (C),0`), DD/FD
(IXH/IXL forms, prefixes acting as NOPs, `DD ED`), and DD CB / FD CB tables
(all BIT encodings, the undocumented register copies); LDIR/LDDR/CPIR/CPDR/
INIR/INDR/OTIR/OTDR as loops; IN/OUT through the bus; HALT and EI end the
function with the right state; LD A,I / LD A,R set the latch; LD R,A keeps
R's bit 7 rules.

Left to the interpreter (always correct, just slower):

* instructions that straddle a 16 KB slot boundary (including 0xFFFF →
  0x0000),
* DD/FD chains of more than 4 prefixes,
* instructions whose opcode bytes keep being modified (3 times),
* NMI acceptance (the dispatcher steps it; interrupts are the machine's
  business anyway),
* code until it is hot, and while its region is being compiled.

## Tests

All from `/root/thingy/ferrite`, with
`export CARGO_TARGET_DIR=/root/thingy/ferrite/target/agent-jit`.

```sh
cargo test -p z80-jit                                                    # ~1 min: fuzz (3000), invalidation, smoke, decoder
FUZZ_CASES=20000 cargo test -p z80-jit --release --test fuzz -- --nocapture
FUZZ_BACKGROUND=1 cargo test -p z80-jit --release --test fuzz -- --nocapture
cargo test -p z80-jit --release --test zex -- --ignored --nocapture     # ZEXDOC + ZEXALL, both engines
cargo test -p z80-jit --release --test machine -- --ignored --nocapture # z80test x6 + BASIC benchmark
```

| Test | File | Result |
|---|---|---|
| Differential fuzzing: random valid instruction sequences (every opcode and prefix form), random registers/flags/memory/inputs, code that loops and stores into itself (registers often point into it), paging through `output()` (slots 0, 2, 3; ROM in slot 0 with a write sink), stop points set and moved mid-run, NMIs, HALT resumes, interrupt-style pushes into the code and instructions stepped outside the engine without `invalidate()`, POKEs with `invalidate()`. After every `run`: exit, `t`, the whole `Z80` (WZ, Q, R, IFFs, IM, latches), all memory banks, the memory map and the complete I/O log with `t`. Thresholds 1, 2, 3, 5, 24; engines reused across cases. | `tests/fuzz.rs` | With the final code: **20,000 cases** in release (synchronous compiles; 1.03 M regions compiled, 641 K invalidated, 1.76 M verifications), 1,000 with background compilation, 3,000 in the debug `cargo test` (LLVM IR verifier on): **0 differences** (plus ~15,000 cases during development) |
| Invalidation paths: `invalidate()` after a POKE / without changes, stores into the running block (operand and opcode), into another compiled block, data next to code, writes into ROM, paging between two banks with different code at the same address (no recompiles), LDIR over its own opcode, CPU writes outside the engine, stop points on compiled code | `tests/invalidation.rs` | 11 / 11 |
| ZEXDOC, ZEXALL entirely under `LlvmEngine` (stop points for the BDOS) | `tests/zex.rs` | **67 / 67 OK each** |
| Patrik Rak's z80test 1.2a (full, doc, flags, docflags, ccf, memptr) through the 48K machine at speed 64 | `tests/machine.rs` | **all tests passed**, all six, both engines; identical frame counts |
| BASIC benchmark (bench.tap, 3000 × SQR/SIN) at speeds 64, 256, 1024 | `tests/machine.rs` | DONE; identical frame counts with both engines |
| Decoder lengths vs the z80 disassembler, quick terminator check vs decoder (all 2-byte combinations, all prefixes) | `src/decode.rs` | pass |

## Performance

Release build, this host (32 threads), `Interpreter` is the reference
engine on the same `FastBus` (it calls the bus through `dyn FastBus` for
every access, which is why it is slower here than the core's 2480 MHz on a
flat bus).

| Workload | Interpreter | LlvmEngine | |
|---|---|---|---|
| ZEXALL (46.7 G T-states) | 25.1 s, 1864 MHz | **2.86 s, 16,369 MHz** | **8.8x** |
| ZEXDOC | 25.3 s, 1849 MHz | **2.81 s, 16,626 MHz** | **9.0x** |
| z80test full (406 frames at speed 64) | 1.08 s | 0.36 s | 3.0x |
| z80test doc (407 frames) | 1.06 s | 0.40 s | 2.7x |
| z80test flags / docflags (277 frames) | 0.69 / 0.70 s | 0.36 / 0.36 s | 1.9x |
| z80test memptr (278 frames) / ccf (287 frames) | 0.70 / 0.73 s | 0.30 / 0.38 s | 2.3x / 1.9x |
| BASIC benchmark, speed 64 (375 frames to DONE) | 1.07 s | 0.36 s cold, 0.19 s warm | 3.0x cold, 5.6x warm |
| BASIC benchmark, speed 256 (95 frames) | 1.09 s | 0.34 s cold, 0.19 s warm | 3.2x cold, 5.7x warm |
| BASIC benchmark, speed 1024 (25 frames) | 1.14 s | 0.35 s cold, **0.20 s warm** | 3.3x cold, **5.7x warm** |

Frame counts are identical with both engines (the LLVM engine stops for
`until` exactly where the interpreter does).

Honest notes:

* **Short runs are dominated by compile latency.** z80test and the BASIC
  benchmark run for about a second; during the first ~0.1-0.2 s the hot
  code is still interpreted while it compiles (39-75 M instructions are
  interpreted in these runs). "Warm" is the same benchmark on a new machine
  with the same engine: the ROM's regions are verified against the new
  machine's ROM and reused, and the speedup is 5.6-5.7x. Long-running code
  (ZEX: ~9x) shows the steady state.
* The interpreted path is a little slower than `Interpreter` itself (block
  bookkeeping, state conversion). Before batching was bounded and duplicate
  requests suppressed, z80test was *slower* under the JIT than under the
  interpreter for exactly this reason.
* Test harnesses that patch the instruction under test (ZEX, z80test)
  interpret that instruction every time: ~40-48 M of ZEX's 5.8 G
  instructions.
* Code generation is the expensive part of compiling: ~0.3 ms of LLVM time
  per Z80 instruction (about 75% codegen, 25% optimisation), plus ~3-5 ms
  fixed per module.

### Compile latency

| | regions | Z80 instructions | LLVM CPU time | slowest batch |
|---|---|---|---|---|
| ZEXALL / ZEXDOC | 27 / 28 | 2,726 / 1,944 | 1.09 / 0.75 s | ~140 ms |
| BASIC benchmark (ROM) | 79-83 | 3,300-3,500 | 1.4-1.6 s | 190-240 ms |
| z80test (each) | 68-77 | 2,400-3,900 | 0.8-1.1 s | 70-140 ms |

A single small region (a few instructions) takes ~4-6 ms (opt ~1-2 ms,
codegen ~3-4 ms), a 60-instruction region ~15-30 ms. All of it runs on the
background threads; the emulation thread only installs the result.

## Known gaps

* Compile cost per instruction is high (LLVM's SelectionDAG and greedy
  register allocator on code with many exits); a hot loop runs interpreted
  for tens to hundreds of milliseconds first. A quicker first tier
  (copy-and-patch or `-O0` code for warm code, LLVM for hot) would close the
  gap for short runs.
* Regions overlap: a block can be compiled into several regions (each hot
  root pulls in its loop), which costs compile time but keeps loops in one
  function. Exits between regions go through the dispatcher; there is no
  direct region-to-region chaining.
* Assumes the 16 KB pages of the memory map are either identical or
  disjoint host memory (true for Ferrite's buses).
* Relies on the `Engine` contract that memory changed by anything but the
  CPU is followed by `invalidate()`; CPU activity outside the engine
  (interrupts, single steps) is detected by verification.

Issues found in the machine while testing (not in this crate, same with
`Interpreter`):

* In turbo mode `run_frame_fast` leaves `skip_bp` set after resuming from a
  breakpoint, so the next hit of the same breakpoint is not reported:
  capturing RST 0x10 output loses every second character. The z80test
  harness here works around it with `step_instruction()` after each
  breakpoint.
* At speed 1024 the auto-typed `LOAD ""` after inserting a tape gets key
  repeats (`LOAD LOAD LOAD """""`). The benchmark loads at speed 64 and
  switches speed when the program starts.
