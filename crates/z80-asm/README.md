# z80-asm

The Z80 assembler behind Ferrite's built-in editor. It assembles source text
straight into memory images (to poke into the emulated machine) or into a
`.tap` with a BASIC loader. The syntax is a common subset of Pasmo and
sjasmplus. It covers every documented and undocumented instruction and accepts
everything the `z80` crate's disassembler prints, so disassembly can be
assembled back.

No dependencies, `#![forbid(unsafe_code)]`.

```rust
let asm = z80_asm::assemble(source)?;          // Err: Vec<AsmError>, all of them
for (addr, bytes) in &asm.chunks { /* poke */ }
let tap = asm.to_tap("mygame");                // BASIC loader + CODE blocks
```

## Source lines

```
label:  ld a,(ix+5)   ; comment
label2  ret           ; label in column 1, no colon
.loop:  djnz .loop    ; local label
        ld a,1 : ret  ; several statements on a line
```

* **Labels** end with `:` (anywhere on the line), or start in column 1
  without a colon. A word in column 1 that is a mnemonic or directive
  (`org`, `nop`, `endif`, ...) is a statement, not a label. A label
  followed by `EQU`/`DEFL`/`=` may be indented.
* **Local labels** start with `.` and belong to the last global label:
  `.loop` after `main:` is the symbol `main.loop`, and other code can use
  that full name. Labels defined with `EQU`/`=`/`DEFL` do not start a new
  scope.
* **Case**: mnemonics, registers, conditions, directives and `HIGH`/`LOW`
  are case-insensitive. Labels are case-sensitive; an undefined `loop`
  error suggests `Loop` if that exists.
* Register names (`A`...`L`, `I`, `R`, `F`, `AF`, `AF'`, `BC`, `DE`, `HL`,
  `SP`, `IX`, `IY` and the index halves) are reserved. Condition names
  (`NZ Z NC C PO PE P M`) are conditions only where a condition is expected.
* **Comments** start with `;`. **Statements** are separated by `:`.

## Numbers, characters, strings

| Form | Example |
|---|---|
| decimal | `123`, `123d` |
| hexadecimal | `$FF`, `#FF`, `0xFF`, `0FFh` (must start with a digit; `FFh` is a name) |
| binary | `%1010`, `0b1010`, `1010b` |
| octal | `17q`, `17o` |
| character | `'A'`, `"A"` (a one-character string in an expression is its code) |
| current address | `$` (the address of the statement's first byte) |

Strings: `"..."` takes the escapes `\n \r \t \0 \a \b \e \f \v \\ \" \' \?
\xHH`. `'...'` is literal, with `''` for an apostrophe. `£` and `©` become
the Spectrum codes `$60` and `$7F`. Other non-ASCII characters are errors.

## Expressions

64-bit integer arithmetic. Precedence from high to low:

| Operators | |
|---|---|
| `-x` `+x` `~x` `!x` `HIGH x` `LOW x` | unary; `HIGH(x)`/`LOW(x)` also work |
| `*` `/` `%` | `/` and `%` truncate; division by zero is an error |
| `+` `-` | |
| `<<` `>>` | `>>` is arithmetic |
| `<` `<=` `>` `>=` | |
| `==` `=` `!=` `<>` | |
| `&` | |
| `^` | |
| `\|` | |
| `&&` | |
| `\|\|` | |

Comparisons and logical operators give 1 or 0. Values are range-checked
where they are used: bytes −128..255, words −32768..65535, index offsets
−128..127, relative jumps −128..127 from the next instruction (wrapping
round 64K like the CPU).

**Forward references** may appear anywhere, including `ORG`, `DS`, `IF` and
chains of `EQU`s. Each pass looks up a symbol in the current pass first, then
in the previous pass, and passes repeat until no symbol changes (usually two).
Errors come from the final pass only. If symbol values never settle, for
example `ORG` depending on code after it, the error says so.

## Directives

| Directive | Meaning |
|---|---|
| `ORG addr` | set the address |
| `name EQU expr` | constant (cannot be redefined) |
| `name = expr`, `name DEFL expr` | redefinable symbol |
| `DB`/`DEFB`/`BYTE` / `DM`/`DEFM` `item,...` | bytes. An item is an expression or a string (`"Hi"`, `"A"+128`) |
| `DZ item,...` | like `DB`, then a 0 |
| `DC item,...` | like `DB`, with bit 7 set on the last character of each string |
| `DW`/`DEFW`/`WORD` `expr,...` | little-endian words (a string gives one word per character) |
| `DS`/`DEFS`/`BLOCK` `count[,fill]` | `count` bytes of `fill` (default 0) |
| `ALIGN n[,fill]` | pad with `fill` (default 0) to a multiple of `n` |
| `INCBIN "file"[,offset[,length]]` | bytes from a file (`assemble_with`'s loader; `BINARY` is a synonym) |
| `IF expr` / `ELSE` / `ENDIF` | conditional assembly, nestable. Lines in false branches are not checked |
| `IFDEF name` / `IFNDEF name` | true if `name` is (not) defined *above* this line |
| `ASSERT expr` | error if `expr` is 0 |
| `REPT count[,var]` ... `ENDR` | assemble the lines between `count` times (0-65536; see below). `DUP`/`EDUP` and `ENDM` are synonyms |
| `ENT [expr]` | entry point: `expr`, or the current address |
| `END [expr]` | stop assembling; optional entry point |

**REPT** unrolls loops and builds tables:

```
        rept 16                 ; 16 x PUSH DE: a 32-byte fill
        push de
        endr
sqr_lo  equ $                   ; floor(n*n/4), n = 0..255, low bytes
        rept 256,n              ; n counts 0..255 (a redefinable symbol)
        db (n*n/4) & 255
        endr
```

* `REPT` and its `ENDR` stand alone on their lines (no label, no other
  statement). Blocks nest; `IF`/`ENDIF` inside a body must pair up
  inside it.
* The count is evaluated when the `REPT` is reached (forward references
  work as everywhere). A count of 0 skips the body without checking it.
* The optional counter is a `DEFL`-style symbol: 0 in the first
  repetition, then 1, 2, ... It cannot be a register name (`i`, `r`,
  `c`...). Other `DEFL`/`=` symbols carry over between repetitions
  (`x = x * 2`).
* A label in the body is defined once per repetition, so it is an error
  unless the count is 1: put labels before the block, or use `name equ $`
  for a table's start.
* The listing has a line for every repetition (the same line number, each
  with its own address and bytes).
* A pass stops repeating after 4,000,000 lines with an error, so a
  runaway count cannot hang the assembler.

Directives may also be written with a leading dot (`.org`, `.db`) when
indented. Overlapping `ORG` regions are allowed; later bytes overwrite
earlier ones.

## Instructions

All documented Z80 instructions, plus:

* index halves: `IXH IXL IYH IYL`, also spelled `HX LX HY LY` and
  `XH XL YH YL` (`LD IXH,B`, `ADD A,IYL`, `INC IXH`, `LD IXH,IXL`...)
* `SLL` (also `SL1`, `SLI`), CB 30-37
* DD/FD CB register copies: `RLC (IX+5),B` (also `RLC B,(IX+5)`),
  `RES 3,(IY+16),H`, `SET 7,(IX-3),A`
* `IN F,(C)` / `IN (C)` (ED 70), `OUT (C),0` (ED 71)
* `(IX)` = `(IX+0)`; displacements are any expression, `(IX+OFS*2-1)`
* `RST` takes `0-38h` (steps of 8) or `0-7`; `IM 0/1/2`
* `EX AF,AF'`, `EX DE,HL` (also `EX HL,DE`), `EX (SP),HL/IX/IY`
* conveniences: `JP HL`/`JP IX` for `JP (HL)`/`JP (IX)`, `ADD B` for
  `ADD A,B`, `SUB A,B` for `SUB B` (same for `AND XOR OR CP`),
  `PUSH AF,BC,IX` (several registers)

`LD A,(5)` is a memory operand. `LD A,(2)+1` is an immediate, because the
outer parentheses do not enclose the whole operand. Forms that do not exist,
such as `LD B,(1234)`, `LD IXH,H` or `JR PO,x`, are errors and never fall back
to another reading.

**Canonical encodings.** Where the CPU has several encodings of one
instruction, the assembler emits the documented one:

| Disassembled from | Assembles to |
|---|---|
| ED 4C/54/5C/64/6C/74/7C `NEG` | ED 44 |
| ED 55/5D/65/6D/75/7D `RETN` | ED 45 |
| ED 4E/66/6E `IM 0`, ED 76 `IM 1`, ED 7E `IM 2` | ED 46 / ED 56 / ED 5E |
| ED 63 `LD (nn),HL`, ED 6B `LD HL,(nn)` | 22 / 2A |
| DD/FD CB d 40-7F with a register field ≠ 6 (`BIT b,(IX+d)`) | the `(IX+d)` form (z = 6) |
| DD/FD before an opcode without HL (`DD 00` NOP, `DD 76` HALT, `DD EB` EX DE,HL...) | the unprefixed opcode |

A DD/FD-prefixed `JR`/`DJNZ` with displacement +127 jumps 128 bytes ahead,
which a 2-byte JR cannot reach, so its disassembly is a range error. Use `DB`
for exact byte sequences. The disassembler's `NOP*` (ED opcodes with no
function, and DD/FD followed by DD/FD/ED) has no mnemonic.

## API

```rust
pub fn assemble(source: &str) -> Result<Assembly, Vec<AsmError>>;
pub fn assemble_with(source: &str, include: &dyn Fn(&str) -> Option<Vec<u8>>)
    -> Result<Assembly, Vec<AsmError>>;

pub struct Assembly {
    pub chunks: Vec<(u16, Vec<u8>)>,   // contiguous output, in address order
    pub entry: Option<u16>,            // END addr / ENT
    pub symbols: Vec<(String, u16)>,   // sorted by name; locals as "global.local"
    pub listing: Vec<ListingLine>,     // one per source line
}
pub struct ListingLine { pub line: usize, pub address: u16, pub bytes: Vec<u8>, pub source: String }
pub struct AsmError { pub line: usize, pub column: usize, pub message: String }  // 1-based; Display "line:col: msg"

impl Assembly {
    pub fn to_tap(&self, name: &str) -> Vec<u8>;
    pub fn bytes_at(&self, addr: u16) -> Option<u8>;
    pub fn symbol(&self, name: &str) -> Option<u16>;
}
```

* `assemble` returns every error, sorted by line and column, not just the
  first. Columns count characters (a tab is one column). A bad line does not
  stop the others from being checked.
* The `include` callback is called once per distinct file name. `assemble`
  has no loader, so `INCBIN` fails with "cannot read file".
* A listing line's `address` is the address of the line's first byte, or the
  current address if the line produced no bytes.
* `to_tap(name)` writes a BASIC program that auto-runs at line 10:
  `CLEAR lowest-1` (only for code at `$5E00` or above, so a screen chunk does
  not move RAMTOP), one `LOAD ""CODE` per chunk, and `RANDOMIZE USR entry`.
  That is followed by a header and a data block per chunk. The entry is
  `END`/`ENT`, or else the first assembled byte. `name` is padded or cut to
  10 characters. Returning to BASIC with `RET` works on 48K and 128K, as
  long as the program keeps IY and HL'.

## Tests

`cargo test -p z80-asm`:

* `tests/roundtrip.rs`: every 1-4 byte opcode sequence (all prefixes; six
  operand/displacement patterns each, every DD/FD CB opcode with six
  displacements) goes through `z80::disassemble`, then the assembler, in
  upper and lower case. That is 5192 instructions and all 1786 opcodes:
  1136 byte-exact, 466 assembling to the canonical encoding above, and 184
  `NOP*` skipped.
* `tests/syntax.rs`: numbers, expressions, forward references, local labels,
  every directive, conditionals, `REPT` (nesting, counters, `IF` inside,
  forward counts, listing, errors, a runaway count), INCBIN, listing, .tap layout, error lines
  and columns, and a no-panic test on random input.
* `tests/machine.rs`: a program that prints through the ROM, writes the
  screen and attributes directly and sets the border is assembled and saved
  with `to_tap`. It is loaded with `zx::Machine::load_file` on a 48K and a
  128K, run until BASIC reports `0 OK`, and the screen, border and memory
  are checked.

## Not supported

Macros, `INCLUDE` of source files, `PHASE`/`DISP`,
structures, `DEFINE`, and 128K page/device directives (the output is one
flat 64K space). Also missing: sjasmplus "fake" instructions (`LD BC,DE`),
`[ ]` as memory brackets, keyword operators (`AND`, `MOD`, `SHL`...), the
ternary operator, and `*` comment lines. There are no warnings, so
overlapping output is silent.
