# zxc-contract

`;@` routine contracts (DESIGN.md section 3): one parser for the
compilers, the assembler tools, zx-unit and the AI tools, and a static
checker.

```asm
;@ mul8(A=a:u8, E=b:u8) -> HL=r:u16
;@   clobbers AF D E
;@   cost 180..260
mul8:   ...
```

* `parse_source` reads every `;@` block of an assembler file (contracts,
  `;@ var` and `;@ const` declarations, and the Kit's `module`, `config`,
  `reserve`, `struct`/`field`, `callback` and `patch` lines), `parse_one`
  the one-line form used in C (`__contract("...")`). Errors carry line
  numbers. Types include records, `T[N]` arrays and `fn<CALLBACK>`.
* `Contract`: inputs and outputs in registers (`A`, `HL`, `DEHL`, `BCDE`,
  `AEDCB`), on the stack, or as a flag (`-> C=found:bool`); `clobbers`,
  `cost` (terms joined by `+`, each exact, range or `~approx`, optionally
  `per item`; `Cost::holds`), `stack` (`N`, `N+`, `?`), `di`/`ei`, `pure`,
  `noreturn`, `requires`. `changed()`/`preserved()` register sets
  (`RegSet`: one bit per register byte, shadow set included).
* `default_abi`, `default_arg_locs`, `default_ret_loc`: the default calling
  convention (arguments A/HL, E/DE, C/BC, 32-bit in DEHL or BCDE, the rest
  on the stack; results in A/HL/DEHL; IX, IY, SP kept).
* `check` / `check_with`: follows a routine's code (disassembled from
  memory) and tracks which original value every register byte holds
  through loads, PUSH/POP, EX, EXX and calls to routines with contracts:
  copies back count as kept, `EX (SP),HL` on the return address, SP as a
  data pointer between a save and its restore, patched call sites
  (`CheckOptions::patches`, or any routine of a callback's shape:
  `shapes`), JP/JR into a contract as a tail call, interrupts per path.
  Reports registers changed but not declared, the stack depth (and
  whether it is open-ended), `di`/`ei`/`noreturn` mismatches, HALT with
  interrupts off, and what it cannot follow (computed jumps, other SP
  writes, ROM calls without a contract).
* `bind`: the binding generator. `generate` writes `kit.h`/`kit.bas`
  (`Style::kit()`, `kit_` prefix) or `asm.h`/`asm.bas` (`Style::asm()`)
  from parsed files: constants, callback typedefs, records laid out at
  their offsets (`records`), variables, prototypes with `__contract`.
  `c_prototype` gives one routine's prototype, `read_basic` reads the
  DECLAREs back. `eval`: the constant expressions of sizes and offsets.

Depends on `z80` (the disassembler); `#![forbid(unsafe_code)]`.

## Tests

`cargo test -p zxc-contract`: parsing (every clause, errors with lines),
register-set printing, the default ABI, the checker on small routines
(copies, the return address, SP as data, interrupts, tail calls, patches
and callback shapes), record layout and generated prototypes. The Kit's
contracts are checked in `crates/ferrite-games/tests/kit_contracts.rs`,
its bindings in `kit_c.rs`.
The runtime's contracts are checked against its assembled code in
`crates/zxc-rt/tests/routines.rs`.
