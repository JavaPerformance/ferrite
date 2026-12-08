# zxc-z80

The Z80 backend of the Ferrite compilers (DESIGN.md section 4, stage 1):
zxc IR in, z80-asm source lines out, each line carrying its source
location, statement/prologue/epilogue flags, CFA rule and debug events.

* Instruction selection straight from SSA with a register cache: 8-bit
  values in A, 16-bit in HL/DE/BC pairs, 32-bit in memory (word-wise
  through HL/DE, byte-wise through A); values are written to their frame
  home only when they must survive (a clobber, a block end, a debugger
  view). Compare-and-branch fusion through the flags, constant folding into
  instructions (`inc`, shifts, shift-add multiplication, masks),
  `jp`→`jr` relaxation.
* Frames (`frame`): static frames overlaid along the call graph (a
  compile-time stack: frames of functions that can be active together
  never share bytes); IX frames on the stack for recursive functions and
  for everything an interrupt handler reaches.
* Calls: the default ABI or the callee's `;@` contract (only the registers
  it changes are given up; IX/IY saved when a contract clobbers them);
  arguments 4+ on the stack (caller pops); indirect calls through a pushed
  return address.
* Parallel copies for block arguments (ordered, cycles through a
  temporary); variable locations across blocks by a small dataflow.
* `minst`: the instruction model with the exact size and T-states of every
  form used (`MInst::cost`), checked against z80-asm and the Z80 core.

`compile(&Module, &Options) -> Output { code, data, bss, funcs, runtime }`.
The driver (`zxc`) adds the runtime, assembles, and turns the records into
`.fdbg`.

## Tests

* `tests/ops.rs`: every binary operation and comparison at 8, 16 and 32
  bits, with variable and constant operands (left and right), through a
  value and through a branch, run on the Z80 core against the IR's
  reference semantics, in static and IX frames (~70 000 checks).
* `tests/shape.rs`: the code for small functions (regression guard).
* End to end (C corpus, random programs, debug info) and the cost model
  check (`cost_table.rs`: sizes from z80-asm and T-states from the Z80 core
  for every instruction form emitted): `crates/zxc/tests`.
