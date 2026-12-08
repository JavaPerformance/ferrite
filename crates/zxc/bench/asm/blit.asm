; Hand-written reference for bench/c/blit.c: the masked 16x16 blit
; (three bytes a row, mask and graphics interleaved) at character
; columns, the screen address stepped a pixel row at a time.
; expect: 7400
        org 32768
start:
        ld hl,sprite            ; the same sprite as blit.c
        ld b,0
mk:     ld a,b
        xor $F0
        ld (hl),a
        inc hl
        ld c,a
        ld a,b                  ; (i * 7) & ~mask
        add a,a
        add a,a
        add a,a
        sub b
        ld e,a
        ld a,c
        cpl
        and e
        ld (hl),a
        inc hl
        inc b
        inc b
        ld a,b
        cp 16*6
        jr nz,mk
        ld hl,$4000             ; the screen filled with its address
fs:     ld (hl),l
        inc hl
        ld a,h
        cp $58
        jr nz,fs
        ld a,1
        ld (23728),a
        ld c,0                  ; y
rows:
        ld b,0                  ; column
cols:
        push bc
        call blit
        pop bc
        inc b
        inc b
        ld a,b
        cp 30
        jr c,cols
        ld a,c
        add a,24
        ld c,a
        cp 176
        jr c,rows
        ld a,2
        ld (23728),a
        ld hl,$4000             ; checksum: every third byte
        ld bc,0
sum:    ld a,(hl)
        add a,c
        ld c,a
        jr nc,$+3
        inc b
        inc hl
        inc hl
        inc hl
        ld a,h
        cp $58
        jr c,sum
        ret

; blit: column B, pixel row C. Clobbers AF, BC, DE, HL.
blit:
        ld de,sprite
        ld a,c                  ; screen address of row C, column B
        and 7
        or $40
        ld h,a
        ld a,c
        rra
        rra
        rra
        and $18
        or h
        ld h,a
        ld a,c
        rla
        rla
        and $E0
        or b
        ld l,a
        ld b,16
row:
        push hl
        ld a,(de)               ; three bytes: (screen & mask) | gfx
        and (hl)
        inc de
        ex de,hl
        or (hl)
        ex de,hl
        ld (hl),a
        inc de
        inc l
        ld a,(de)
        and (hl)
        inc de
        ex de,hl
        or (hl)
        ex de,hl
        ld (hl),a
        inc de
        inc l
        ld a,(de)
        and (hl)
        inc de
        ex de,hl
        or (hl)
        ex de,hl
        ld (hl),a
        inc de
        pop hl
        inc h                   ; next pixel row
        ld a,h
        and 7
        jr nz,next
        ld a,l
        add a,32
        ld l,a
        jr c,next
        ld a,h
        sub 8
        ld h,a
next:
        djnz row
        ret
sprite: ds 16*6
