; zxc runtime: the bits of a byte, for `1 << n` with a variable n whose
; result is a byte or whose n is under 8 (crates/zxc/src/bitlower.rs):
; the compiler loads __zxc_bit8[n] (after checking n < 8 unless it is
; known) instead of calling __zxc_shl16. Data only.

__zxc_bit8:
        defb 1,2,4,8,16,32,64,128
