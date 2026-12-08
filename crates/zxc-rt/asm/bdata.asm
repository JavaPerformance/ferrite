; zxc runtime: READ (BASIC DATA). The program's DATA items are one table
; of tagged items: 1 and a 5-byte number (the ROM's form), 2 and a string
; as a String handle holds it ([length:u16][characters]), 0 at the end.
; `__zxc_data_ptr` (the program's) is the next item.

; ---------------------------------------------------------------------
; __zxc_read: the next DATA item, read as kind A (1 a number, 2 a
; string): HL = its value (the 5 bytes, or the handle-shaped string). As
; zxbc does: after the last item READ starts again at the first; an item
; of the other kind reads as 0 or "" (HL = five zero bytes, which are
; both).
;@ __zxc_read(A=kind:u8) -> HL=item:ptr
;@   clobbers AF DE
; ---------------------------------------------------------------------
__zxc_read:
        ld e,a
        ld hl,(__zxc_data_ptr)
        ld a,(hl)
        or a
        jr nz,.item
        ld hl,__zxc_data        ; past the last: the first again
        ld a,(hl)
        or a
        jr z,.none              ; no DATA at all
.item:  ld d,a
        inc hl
        push hl
        push de
        cp 1
        ld de,5
        jr z,.next
        ld e,(hl)
        inc hl
        ld d,(hl)
        dec hl
        inc de
        inc de
.next:  add hl,de
        ld (__zxc_data_ptr),hl
        pop de
        pop hl
        ld a,d
        cp e
        ret z
.none:  ld hl,__zxc_read_zero
        ret
