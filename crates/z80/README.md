# z80: cycle-exact Zilog Z80 core for Ferrite

A Zilog Z80 (NMOS, as in the ZX Spectrum) in safe Rust (`#![forbid(unsafe_code)]`,
edition 2024), with no dependencies and no allocation. It emulates every
documented and undocumented instruction, all flags including X/Y, MEMPTR,
the Q latch, the 2018 findings on interrupted block instructions, and the
exact bus-cycle sequence of every instruction, interrupt and HALT cycle.

The instruction logic is a port of the verified C core in
`/root/thingy/spectrum/core/z80.c`. The timing plumbing is new: here the
**bus owns the clock**.

## Design

- **`Z80`** (in `src/lib.rs`) holds the register file and internal state. All
  fields are public, for snapshots and debuggers: `q`, `wz`, `ei_pending`,
  `nmi_pending`, `ld_a_ir` and `halted` included.
- **`Z80::step(&mut self, bus: &mut impl Bus)`** runs one complete instruction,
  including every DD/FD/CB/ED prefix. It can also accept one NMI or maskable
  interrupt, or perform one HALT cycle. It is generic, so it is monomorphised
  for the machine's bus and the bus calls inline into straight-line code.
  Mark the `Bus` methods `#[inline]`.
- **Dispatch** (`src/exec.rs`): one `match` over the 256 opcodes,
  monomorphised three times through a const parameter: HL, IX and IY. The
  prefix changes HL into IX/IY, H/L into IXH/IXL (IYH/IYL) and `(HL)` into
  `(IX+d)`, exactly as the chip does. Opcodes the prefix does not affect run
  unchanged. CB, ED and DD CB / FD CB have their own dispatchers. Register
  and condition operands are const generic parameters, so every arm compiles
  to direct field accesses.
- **Flag tables** (`src/tables.rs`): SZ53, SZ53P, INC and DEC, 256 bytes each,
  evaluated at compile time by `const fn`.
- **Disassembler** (`src/disasm.rs`): `disassemble(peek, addr) -> (String, u16)`.

## Timing contract

The CPU never counts T-states. Each `Bus` method is one machine cycle, or a
run of internal T-states. The bus advances its own clock by the nominal
length plus any wait states it inserts (contention). The CPU calls the
methods at T1 of each cycle, in hardware order, with the address that is on
the bus:

| Method | Cycle | T |
|---|---|---|
| `fetch(addr, ir)` | M1. `ir` = I<<8\|R is the refresh address, with R *before* its increment. Used for every opcode byte, including prefixes and the byte after CB/ED/DD/FD. It is also used for each NOP cycle while halted and for the NMI acknowledge (opcode discarded). It is **not** used for the d and op bytes of DD CB d op, which are plain reads. | 4 |
| `read(addr)` / `write(addr, v)` | memory read / write | 3 |
| `internal(addr, n)` | n T-states without MREQ, `addr` on the bus (48K: each one is contended separately) | n |
| `input(port)` / `output(port, v)` | I/O cycle; the machine applies its I/O contention pattern | 4 |
| `int_ack()` | INT acknowledge M1 with two automatic wait states, plus the following T-state. Returns the data-bus byte. Never contended. | 7 |
| `int_line()` | level of /INT; no time passes | 0 |

In the table below, `IR` passed to `internal` is the IR register *after* the
R increment of the preceding M1. This is the FUSE convention, and only the
high byte (I) matters for contention. `(w)` marks a write, `xN` N internal
T-states, and brackets the taken/repeating part.

| Instruction | Cycles |
|---|---|
| NOP, LD r,r', ALU r, INC r, EX, EXX, DI, EI, rotates on A, DAA, CPL, SCF, CCF, JP (HL), HALT | pc:4 |
| LD r,n / ALU n | pc:4 pc+1:3 |
| LD r,(HL) / ALU (HL) / LD (HL),r / LD A,(BC) / LD (DE),A ... | pc:4 hl:3 |
| LD (HL),n | pc:4 pc+1:3 hl:3(w) |
| INC/DEC (HL) | pc:4 hl:3 hl:x1 hl:3(w) |
| INC/DEC rr, LD SP,HL | pc:4 IR:x2 |
| ADD HL,rr | pc:4 IR:x7 |
| LD rr,nn / JP nn / JP cc,nn | pc:4 pc+1:3 pc+2:3 |
| LD HL,(nn) / LD (nn),HL | pc:4 pc+1:3 pc+2:3 nn:3 nn+1:3 |
| LD A,(nn) / LD (nn),A | pc:4 pc+1:3 pc+2:3 nn:3 |
| PUSH rr, RST n | pc:4 IR:x1 sp-1:3(w) sp-2:3(w) |
| POP rr, RET | pc:4 sp:3 sp+1:3 |
| RET cc | pc:4 IR:x1 [sp:3 sp+1:3] |
| CALL nn / CALL cc,nn | pc:4 pc+1:3 pc+2:3 [pc+2:x1 sp-1:3(w) sp-2:3(w)] |
| JR e / JR cc,e | pc:4 pc+1:3 [pc+1:x5] (the displacement is always read) |
| DJNZ e | pc:4 IR:x1 pc+1:3 [pc+1:x5] |
| EX (SP),HL | pc:4 sp:3 sp+1:3 sp+1:x1 sp+1:3(w) sp:3(w) sp:x2 |
| IN A,(n) / OUT (n),A | pc:4 pc+1:3 io:4 |
| CB op r | pc:4 pc+1:4 |
| CB op (HL) | pc:4 pc+1:4 hl:3 hl:x1 hl:3(w) (BIT: no write, 12 T) |
| ED IN r,(C) / OUT (C),r | pc:4 pc+1:4 io:4 |
| ED ADC/SBC HL,rr | pc:4 pc+1:4 IR:x7 |
| ED LD (nn),rr / LD rr,(nn) | pc:4 pc+1:4 pc+2:3 pc+3:3 nn:3 nn+1:3 |
| LD A,I / LD A,R / LD I,A / LD R,A | pc:4 pc+1:4 IR:x1 (for LD I,A / LD R,A, IR before the write) |
| RETN / RETI | pc:4 pc+1:4 sp:3 sp+1:3 |
| RRD / RLD | pc:4 pc+1:4 hl:3 hl:x4 hl:3(w) |
| LDI/LDD [LDIR/LDDR] | pc:4 pc+1:4 hl:3 de:3(w) de:x2 [de:x5] |
| CPI/CPD [CPIR/CPDR] | pc:4 pc+1:4 hl:3 hl:x5 [hl:x5] |
| INI/IND [INIR/INDR] | pc:4 pc+1:4 IR:x1 io:4 hl:3(w) [hl:x5] |
| OUTI/OUTD [OTIR/OTDR] | pc:4 pc+1:4 IR:x1 hl:3 io:4 [bc:x5] (port and bc after B-1) |
| DD/FD op (IX+d) | pc:4 pc+1:4 pc+2:3 pc+2:x5 ix+d:3 |
| DD/FD INC/DEC (IX+d) | pc:4 pc+1:4 pc+2:3 pc+2:x5 ix+d:3 ix+d:x1 ix+d:3(w) |
| DD/FD LD (IX+d),n | pc:4 pc+1:4 pc+2:3 pc+3:3 pc+3:x2 ix+d:3(w) |
| DD/FD CB d op | pc:4 pc+1:4 pc+2:3 pc+3:3 pc+3:x2 ix+d:3 ix+d:x1 [ix+d:3(w)] (BIT: 20 T) |
| other DD/FD forms | pc:4, then the unprefixed pattern (ADD IX,rr 15, PUSH IX 15, EX (SP),IX 23, DD 00 8 ...) |
| INT, IM 1 / IM 0 with RST n | int_ack:7 sp-1:3(w) sp-2:3(w) = 13 |
| INT, IM 2 | int_ack:7 sp-1:3(w) sp-2:3(w) vec:3 vec+1:3 = 19 |
| NMI | pc:4 (M1, opcode discarded) IR:x1 sp-1:3(w) sp-2:3(w) = 11 |
| HALT cycle | pc:4 (M1 at the byte after HALT, PC not incremented) |

## Interrupts, HALT, prefixes

- **Sampling.** At each step boundary a latched NMI (`Z80::nmi()`) is
  accepted first. Otherwise, if IFF1 is set and the previous instruction was
  not EI, `int_line()` is called (only then). If it returns true, the
  interrupt is accepted. The bus clock at that call is the end of the
  previous instruction. INT is level-triggered.
- **EI** sets `ei_pending`: INT is not accepted at the next boundary.
  `DD FB` behaves the same. NMI is accepted right after EI.
- **Prefix chains.** `step` runs the whole chain (`DD FD DD 21 nn nn` is one
  step, the last prefix wins), so neither INT nor NMI can be accepted inside
  it. A prefix followed by ED is ignored. The prefix resets Q, so `DD 37`
  behaves as SCF after a non-flag instruction. If an address space made
  entirely of prefixes yields 65536 in a row, `step` returns with
  `ei_pending` set rather than hang the machine. That cannot happen with any
  real memory map.
- **IM 1**: RST 38h, 13 T. **IM 2**: the vector is I<<8 | data byte, used as
  it is (bit 0 is not forced), 19 T. **IM 0**: an RST n on the data bus
  (0xFF on the Spectrum) is executed exactly (13 T). Any other byte is
  executed as an opcode after the 7 T acknowledge (see Known deviations).
- **NMI**: 11 T as tabled, jumps to 0x0066, IFF1 = 0, IFF2 kept. RETN, RETI
  and all their ED mirrors copy IFF2 to IFF1.
- **Acceptance** of either interrupt increments R, clears `halted`, sets
  MEMPTR to the new PC and sets Q = 0.
- **LD A,I / LD A,R** set P/V from IFF2. If an INT is accepted right after
  one of them, P/V reads 0 (the NMOS bug; field `ld_a_ir`). NMI does not
  clear IFF2, so it leaves P/V alone.
- **HALT** advances PC past the opcode like any instruction and sets
  `halted`. Each later step is one 4 T NOP M1 cycle (`fetch` at PC, the byte
  after HALT; R increments; PC stays). INT or NMI then pushes that PC. This
  is the chip's behaviour, and what SingleStepTests expects. FUSE instead
  keeps PC on the HALT opcode and adds 1 when the interrupt arrives.
  Snapshot loaders that convert from that convention add 1 to PC when they
  set `halted`.

## Undocumented behaviour

- All undocumented opcodes: IXH/IXL/IYH/IYL forms, SLL, DD CB / FD CB
  register copies (`RLC (IX+d),B` ...), BIT n,(IX+d) in all 8 encodings,
  `IN F,(C)` (ED 70), `OUT (C),0` (ED 71, NMOS), the ED mirrors of NEG,
  RETN and IM (ED 4E/6E = IM 0), and 8 T ED NOPs for every undefined ED xx.
- **X/Y flags** everywhere. CP takes them from the operand. BIT n,(HL)
  takes them from MEMPTR high, and BIT n,(IX+d) from the high byte of the
  address.
- **MEMPTR (WZ)** for every instruction, as in the MEMPTR documentation and
  SingleStepTests.
- **Q** (field `q`): F if the instruction modified the flags, else 0. SCF and
  CCF set X/Y = ((Q ^ F) | A) & 0x28, the NMOS Zilog behaviour. POP AF and
  EX AF,AF' do not count as flag modifications. A DD/FD prefix resets Q.
- **Interrupted block instructions** (D. Banks / P. Rak, 2018). When LDIR,
  LDDR, CPIR, CPDR, INIR, INDR, OTIR or OTDR repeats (PC -= 2):
  - X/Y are bits 13 and 11 of PC, i.e. of the address of the repeated
    instruction (its ED byte). The alternative "high byte of PC+1" differs
    when that address ends in FF. SingleStepTests agrees with PC in every
    such case, which is also MAME's implementation.
  - MEMPTR = PC + 1 for all eight, the I/O forms included.
  - For INIR/INDR/OTIR/OTDR, H and P/V are also changed, where B is the
    decremented count and v the byte transferred:
    if C: H = 0, then if v bit 7 is set,
    P ^= parity((B-1)&7) odd and H = (B&0xF)==0; otherwise
    P ^= parity((B+1)&7) odd and H = (B&0xF)==0xF;
    if not C: P ^= parity(B&7) odd.
  - The final iteration keeps the classic flags (X/Y from A+n or A-n-H,
    and so on).
- **R**: bits 0-6 count M1 cycles (prefixes count; DD CB d op counts 2).
  Bit 7 changes only through LD R,A.

## Tests

All under `tests/`. Run from `/root/thingy/ferrite`:

```sh
cargo test -p z80 -- --nocapture                                     # everything fast (~2 s)
cargo test -p z80 --release --test zex -- --ignored --nocapture      # ZEXDOC + ZEXALL (~20 s)
SST_FILTER="ed b" cargo test -p z80 --test sst -- --nocapture        # a subset of SST files
```

| Suite | File | Result |
|---|---|---|
| FUSE 1.8.0 suite, 1356 tests: registers, memory, T-states **and** the complete bus-event log | `fuse.rs` | **1345 identical** in both state and events; **11 known, documented differences** (below), each checked in its exact expected form; **0 failures** |
| SingleStepTests v1: 1604 files × 1000 tests | `sst.rs` | **1,604,000 / 1,604,000** in each category: registers (incl. R, I, IFFs, IM), memory, Q, MEMPTR, EI / LD A,I-R latches, T-state count, per-T-state bus, I/O ports |
| ZEXDOC | `zex.rs` (ignored) | **67 / 67 OK** |
| ZEXALL | `zex.rs` (ignored) | **67 / 67 OK** |
| Interrupts, NMI, HALT, EI delay, IM 0/1/2, LD A,I/R bug, prefix chains, R, Q, interrupted LDIR | `interrupts.rs` | 20 / 20 (ported from the C core's 58 checks, plus more) |
| Disassembler | `src/disasm.rs` unit tests | 8 / 8, including an exhaustive check that every 2-byte prefix combination decodes to 1-4 bytes |

### FUSE: known differences

The harness accepts each of these only in its exact form and pins their
number:

1. **`10`, `20_2`, `28_1`, `30_2`, `38_1`** (DJNZ / JR cc not taken), events
   only. The Z80 reads the displacement byte in a normal 3 T memory cycle and
   ignores it. The core calls `read()` for it (SingleStepTests' cycle lists
   show this read). FUSE contends the cycle but logs no `MR`. The logs must
   be identical after removing exactly that one `MR`.
2. **`76`** (HALT): PC is 0001 where FUSE expects 0000. This is the HALT
   convention described above.
3. **`edb2_1`, `edb3_1`, `edb9_2`, `edba_1`, `edbb_1`**: the last step was a
   repeating INIR/OTIR/CPDR/INDR/OTDR. FUSE 1.8 predates the 2018 rule. The
   harness computes the corrected expectation from FUSE's own expected F/B/PC
   (X/Y from PC; H and P/V for the I/O forms; MEMPTR = PC + 1 for the I/O
   forms) and requires an exact match. The other repeating-block tests
   happen to give the same X/Y under both rules and pass unchanged.

Bus events: 1351 identical, 5 known (item 1). State: 1350 identical, 6 equal
after the corrections in items 2 and 3.

### SingleStepTests: what is compared

The data (1.4 GB JSON) lives outside the source tree, in
`/root/thingy/third_party/sst-z80/` (commit ebe1875d, see `SOURCE.txt`
there), or in `$SST_Z80_DIR`. The test prints `SKIPPED` and passes when the
data is absent. A 150-line JSON reader is part of the test, so the crate has
no dev-dependencies either. The files run in parallel, about 1.2 s on 32
threads in the dev profile.

The test bus rebuilds SST's per-T-state trace from the `Bus` calls (M1:
`pc ----`, `pc r-m-`, `IR+op ----`, `IR ----`; read: `a ----`, `a r-m-`,
`a+data ----`; write: `a ----`, `a+data -wm-`, `a ----`; I/O: `p ----`,
`p ----`, `p r--i`/`p+data -w-i`, ...; internal: `addr ----` per T-state).
It then compares the T-state count and the address, data and pins of every
T-state, including the refresh address in the M1 cycles, which checks the
`ir` argument of `fetch`. It also compares the port list.

The one tolerance: on internal T-states with IR on the bus, the core reports
IR *after* the M1's R increment, which is the FUSE event convention. SST
shows the refresh address still latched on the pins, with R *before* it.
Either is accepted there. They differ only in R's low 7 bits, which
contention ignores.

Not covered by SST, and covered by `interrupts.rs` instead: interrupt and
NMI acceptance, HALT continuation (SST has no `halted` state and runs one
instruction), and `int_line` sampling. Not represented in SST at all: wait
states and contention (their bus has none), and the true 2-T-state MREQ/RD
pulse widths (SST uses its "simplified memory access" format). Those belong
to the machine's `Bus`.

### ZEXDOC / ZEXALL

The test uses a flat 64K RAM bus and a minimal CP/M BDOS (functions 2 and 9
at 0x0005, trapped in the step loop on `cpu.pc`). Each exerciser executes
5,764,169,474 instructions and 46,734,975,782 T-states.

## Performance

Measured with ZEXALL in release mode (`lto = "fat"`, `codegen-units = 1`,
workspace profile), on a flat 64K RAM bus, on this host:
**~2480 emulated MHz** (46.7 G T-states in 18.8 s), about **710x a 3.5 MHz
Spectrum**, for both ZEXDOC and ZEXALL, run concurrently. The dev profile
(opt-level 1 for workspace crates) is nearly as fast: ZEXDOC in 19.4 s,
~2400 emulated MHz. `step` never
allocates. Interrupt acceptance and the CB/ED/prefix dispatchers are kept
out of line, so the common path is one `match` plus the inlined bus calls.

## Known deviations and modelling choices

- **IM 0 with a non-RST byte** (never on an unmodified Spectrum). The byte is
  executed as the opcode of the 7 T acknowledge cycle. On the chip the
  acknowledge M1 is 6 T, and the extra T-state belongs to RST. So an opcode
  without an extra M1 T-state (NOP, INC A, ...) takes 1 T too many. Operand
  bytes, and the opcode after a CB/ED/DD/FD byte, are read from memory at PC.
  The chip would read them from the interrupting device with PC frozen.
- **INT acknowledge** is never contended, per the `Bus` contract (as in
  FUSE). The pushes and the IM 2 vector reads do go through the bus.
- **HALT PC** follows the chip and SingleStepTests, not FUSE (above).
- **MEMPTR after a repeating INIR/OTIR** is PC + 1, as SingleStepTests
  expects and the shared repeat mechanism implies. The 2006 MEMPTR document
  and FUSE keep BC ± 1 there. After the final iteration, BC ± 1 is used as
  everywhere.
- **NMOS behaviour throughout**: `OUT (C),0` outputs 0, the LD A,I/R P/V
  bug, and SCF/CCF via Q. A CMOS Z80 differs in all three.
- **Pathological prefix chains** are cut after 65536 prefixes, as described
  above.
