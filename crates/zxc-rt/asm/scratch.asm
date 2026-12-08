; zxc runtime: the 32-bit operand registers in memory.

; ---------------------------------------------------------------------
; Operands and results of the 32-bit helpers (__zxc_mul32, __zxc_udiv32,
; __zxc_sdiv32). Not interrupt-safe: an interrupt handler that uses 32-bit
; multiplication or division must save them.
;@ var __zxc_l:u32
;@ var __zxc_r:u32
; ---------------------------------------------------------------------
__zxc_l:
        ds 4
__zxc_r:
        ds 4
