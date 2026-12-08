# zxc-debug

Ferrite's debug information: the `.fdbg` file every build writes next to
its image (DESIGN.md section 7), for compiled C, BASIC and hand-written
assembler alike.

* Model: source files (with hashes), a line table (address ranges to
  file/line/column with statement, prologue-end and epilogue flags),
  lexical scopes, functions (entry, ranges, frame kind, `;@` contract,
  parameters), variables with location lists (static address, IX/SP frame
  offset, registers, constant, optimised out), types (integers, chars,
  bools, pointers, arrays, structs/unions, enums, typedefs, 16.16 fixed,
  ROM floats, BASIC strings), unwind rows (where the return address and the
  caller's IX are), call sites, symbols, and image chunks (to tell whether
  the debug info matches what is in memory).
* Queries: `line_at`, `breakpoints(path, line)`, `statement_starts`,
  `function_at`, `scopes_at`, `visible_variables`, `variable_at`,
  `location`, `read_variable`, `format_value` (ROM floats through
  `zx-romfp`), `unwind` (exact with unwind rows, a call-site heuristic
  without).
* Format: JSON (`"format": "ferrite-debug"`, version 1), written and read
  by a small built-in JSON module (no dependencies). Addresses are
  `page << 16 | addr` integers (page 0 for the flat 64K).

```rust
let d = zxc_debug::DebugInfo::from_json(&std::fs::read_to_string("game.fdbg")?)?;
let bps = d.breakpoints("main.c", 42);
let frames = d.unwind(&regs, &|a| mem[a as usize]);
```

Depends on `zx-romfp` only; `#![forbid(unsafe_code)]`.

## Tests

`cargo test -p zxc-debug`: model round trip through JSON, queries, value
formatting. End-to-end checks (stepping compiled programs, variables at
breakpoints, unwinding recursive IX frames) live in `crates/zxc/tests/debug.rs`.
