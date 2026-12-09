; Cinder Convoy checkpoint. The two bolted arms meet at a butterfly latch.
; The stencil occupies 24 bytes starting at column four, seven scanlines high.
; Invoke again at the old y before advancing the road to remove it.
;
;@ draw_barrier(A=y:u8)
;@   clobbers AF BC DE HL
draw_barrier:
        ld c,a
        and 7
        or $40
        ld h,a
        ld a,c
        rrca
        rrca
        rrca
        and $18
        or h
        ld h,a
        ld a,c
        rlca
        rlca
        and $E0
        or 4
        ld l,a
        ld de,barrier_bitmap
        ld c,7
barrier_scanline:
        ld b,8
barrier_three:
        ld a,(de)
        inc de
        xor (hl)
        ld (hl),a
        inc l
        ld a,(de)
        inc de
        xor (hl)
        ld (hl),a
        inc l
        ld a,(de)
        inc de
        xor (hl)
        ld (hl),a
        inc l
        djnz barrier_three
        dec c
        ret z
        ld a,l
        sub 24
        ld l,a
        inc h
        ld a,h
        and 7
        jr nz,barrier_scanline
        ld a,l
        add a,32
        ld l,a
        jr c,barrier_scanline
        ld a,h
        sub 8
        ld h,a
        jr barrier_scanline

barrier_bitmap:
        defb $7E,$3C,$00,$00,$18,$00,$00,$18,$00,$00,$00,$06
        defb $60,$00,$00,$00,$18,$00,$00,$18,$00,$00,$3C,$7E
        defb $C3,$66,$7F,$FE,$7E,$7F,$FE,$7E,$7F,$FE,$7C,$0F
        defb $F0,$3E,$7F,$FE,$7E,$7F,$FE,$7E,$7F,$FE,$66,$C3
        defb $E7,$5A,$0E,$1C,$42,$0E,$1C,$42,$0E,$1C,$06,$19
        defb $98,$60,$38,$70,$42,$38,$70,$42,$38,$70,$5A,$E7
        defb $DB,$E7,$1C,$38,$5A,$1C,$38,$5A,$1C,$38,$03,$F3
        defb $CF,$C0,$1C,$38,$5A,$1C,$38,$5A,$1C,$38,$E7,$DB
        defb $E7,$5A,$38,$70,$42,$38,$70,$42,$38,$70,$06,$19
        defb $98,$60,$0E,$1C,$42,$0E,$1C,$42,$0E,$1C,$5A,$E7
        defb $C3,$66,$7F,$FE,$7E,$7F,$FE,$7E,$7F,$FE,$7C,$0F
        defb $F0,$3E,$7F,$FE,$7E,$7F,$FE,$7E,$7F,$FE,$66,$C3
        defb $7E,$3C,$00,$00,$18,$00,$00,$18,$00,$00,$00,$06
        defb $60,$00,$00,$00,$18,$00,$00,$18,$00,$00,$3C,$7E
