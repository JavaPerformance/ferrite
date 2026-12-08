# zx-romfp

The ZX Spectrum 48K ROM's 5-byte floating point, bit-exact: addition,
subtraction, multiplication, division (with the ROM's quirks), truncation,
the calculator interpreter that runs the ROM's own literal sequences (SIN,
COS, TAN, ASN, ACS, ATN, LN, EXP, SQR, `**`, INT) out of the ROM image,
PRINT-FP, DEC-TO-FP and FP-TO-BC/FP-TO-A, and `beep(duration, pitch)`:
the parameters the ROM's BEEP command hands to BEEPER (the loop count
and the timing constant, or `None` where the ROM stops with report B),
worked out with the ROM's own calculator code.

Split out of `zx-basic` unchanged (that crate re-exports it as
`zx_basic::romfp`), because it needs only the 48K ROM image (`roms/48.rom`,
embedded with `include_bytes!`), not LLVM. Users: zx-basic, and the Ferrite
compilers (`zxc-*`: constant folding of Float expressions, the debugger's
Float formatting, the oracle for the compilers' own Float routines, a
constant BEEP computed at compile time).

No dependencies, `#![forbid(unsafe_code)]`.

```rust
use zx_romfp::*;
let (pi, _) = dec_to_fp(b"3.14159265", false)?;      // as the ROM stores it
let x = mul(pi, small_int(2))?;
let text = print_fp(x);                              // the characters PRINT shows
```

## Tests

* `cargo test -p zx-romfp`: known values (small-integer form, arithmetic,
  PRINT-FP, DEC-TO-FP, BEEP's parameters against the formula) that need no
  emulator. `cargo test -p zxc --test basic_beep` checks `beep` against the
  ROM's BEEP running on the emulated 48K.
* The bit-for-bit comparison with the real ROM routines running on the Z80
  core stays in `crates/zx-basic/tests/romfp.rs` (it shares zx-basic's
  oracle harness): `cargo test -p zx-basic --test romfp` (needs LLVM to
  build zx-basic).
