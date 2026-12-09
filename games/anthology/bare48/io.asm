; Small bare-metal 48K interface shared by three anthology C projects.
; B and C are character column and row. HL points at eight scanline bytes.
;@ paint_tile(HL=tile:ptr<const u8>, B=col:u8, C=row:u8, E=colour:u8)
;@   clobbers AF BC DE HL
paint_tile:
        push hl
        ld a,c
        and 24
        or 64
        ld h,a
        ld a,c
        and 7
        rrca
        rrca
        rrca
        or b
        ld l,a
        push hl
        ld a,c
        rrca
        rrca
        rrca
        and 3
        or 88
        ld h,a
        ld (hl),e
        pop de
        pop hl
        ld b,8
paint_lines:
        ld a,(hl)
        ld (de),a
        inc hl
        inc d
        djnz paint_lines
        ret

;@ wipe(A=colour:u8)
;@   clobbers AF BC DE HL
wipe:
        push af
        ld hl,$4000
        ld de,$4001
        ld bc,6143
        ld (hl),0
        ldir
        pop af
        ld hl,$5800
        ld de,$5801
        ld bc,767
        ld (hl),a
        ldir
        xor a
        out ($FE),a
        ret

;@ read_keys() -> A=keys:u8
;@   clobbers F BC DE
read_keys:
        ld bc,$DFFE
        in a,(c)
        cpl
        and 3
        ld e,a               ; P/O = right/left
        ld b,$FD
        in a,(c)
        cpl
        and 1
        rlca
        rlca
        or e                 ; A = down
        ld e,a
        ld b,$FB
        in a,(c)
        cpl
        ld d,a
        and 1
        rlca
        rlca
        rlca
        or e                 ; Q = up
        ld e,a
        ld a,d
        and 8
        rlca
        rlca
        or e                 ; R = restart
        ld e,a
        ld b,$7F
        in a,(c)
        cpl
        ld d,a
        and 1
        rlca
        rlca
        rlca
        rlca
        or e                 ; SPACE = action
        ld e,a
        ld a,d
        and 4
        rlca
        rlca
        rlca
        rlca
        or e                 ; M = mute
        ret

; Use the ROM interrupt clock. Wait for an even clock tick on a 48K.
;@ next_beat()
;@   clobbers AF
next_beat:
        ei
next_irq:
        halt
        ld a,($5c78)
        and 1
        jr nz,next_irq
        ret

;@ click_tone(A=period:u8)
;@   clobbers AF BC DE
click_tone:
        ld d,a
        ld e,16
        xor a
click_edge:
        xor 16
        out ($fe),a
        ld b,d
click_delay:
        djnz click_delay
        dec e
        jr nz,click_edge
        ret
