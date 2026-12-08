# zxc-ir

The compilers' intermediate representation (DESIGN.md section 2): a typed
SSA IR with block parameters instead of phi nodes.

* Types `i1 i8 i16 i32 f40 ptr`; signedness lives on the operations
  (`sdiv`/`udiv`, `slt`/`ult`, `sext`/`zext`, `ashr`/`lshr`).
* Defined semantics for everything C leaves undefined (the backend and the
  runtime implement exactly these): wrapping arithmetic; division by zero
  gives all ones (`udiv`), the dividend (`urem`, `srem`), -1 or 1 by the
  dividend's sign (`sdiv`); `MIN / -1 = MIN`, `MIN % -1 = 0`; shift counts
  at least the width give 0 (`shl`, `lshr`) or the sign (`ashr`).
* Every instruction carries a source location and lexical scope;
  `dbg.declare` (variable in a frame slot), `dbg.value` (variable is this
  value from here) and `stmt` (statement start) keep debug info exact.
* Text form (`print`, `parse`, round-trips), verifier (types, dominance,
  branch arguments), interpreter (`interp`: memory, calls, externs hook,
  port I/O, statement trace), and passes: `mem2reg`, `simplify` (folding,
  dead code, CFG cleanup, block parameter pruning), `debugify` (attach
  synthetic debug info and check that passes keep it), `callgraph`
  (recursion, address-taken functions, SCCs).

```text
func @add(i16, i16) -> i16 sym "_add" @0:1:1 {
b0(%0: i16, %1: i16):
  %2 = add i16 %0, %1 @0:2:12
  ret %2 @0:2:5
}
```

Depends on `zxc-debug` (debug types are shared); `#![forbid(unsafe_code)]`.

## Tests

`cargo test -p zxc-ir`: text round trips, verifier, interpreter semantics,
each pass checked by running programs through the interpreter before and
after, and debugify through the whole pipeline.
