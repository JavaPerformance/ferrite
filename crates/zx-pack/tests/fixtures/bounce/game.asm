; Bounce: the zx-pack sample game. A ball bounces around the screen over
; a floor whose colours scroll. Built from ferrite-game.toml.

ROWS    equ 22                  ; play area: rows 0-21, the floor below

        org $8000
start:  ei
        ld b,50                 ; leave the loading screen up for a second
.wait:  halt
        djnz .wait
        call clear
main:   halt
        call erase
        call move
        call draw
        call floor
        ld hl,(ticks)
        inc hl
        ld (ticks),hl
        jr main

; Black screen, white ink.
clear:  ld hl,$4000
        ld de,$4001
        ld bc,6143
        ld (hl),0
        ldir
        inc hl
        inc de
        ld bc,767
        ld (hl),$07
        ldir
        ret

; HL = pixel address of cell (x, y), DE = its attribute address.
cell:   ld a,(y)
        ld d,a
        and $18
        or $40
        ld h,a
        ld a,d
        and 7
        rrca
        rrca
        rrca
        ld l,a
        ld a,(x)
        or l
        ld l,a
        ld a,d                  ; attribute: $5800 + y * 32 + x
        rrca
        rrca
        rrca
        ld e,a
        and 3
        or $58
        ld d,a
        ld a,e
        and $E0
        ld e,a
        ld a,(x)
        or e
        ld e,a
        ret

erase:  call cell
        ld b,8
.row:   ld (hl),0
        inc h
        djnz .row
        ld a,$07
        ld (de),a
        ret

draw:   call cell
        push de
        ld de,ball
        ld b,8
.row:   ld a,(de)
        ld (hl),a
        inc de
        inc h
        djnz .row
        pop de
        ld a,$42                ; bright red
        ld (de),a
        ret

; Move one cell, bouncing off the edges.
move:   ld hl,x
        ld a,(dx)
        add a,(hl)
        ld (hl),a
        jr z,.flipx
        cp 31
        jr nz,.y
.flipx: ld a,(dx)
        neg
        ld (dx),a
.y:     ld hl,y
        ld a,(dy)
        add a,(hl)
        ld (hl),a
        jr z,.flipy
        cp ROWS-1
        ret nz
.flipy: ld a,(dy)
        neg
        ld (dy),a
        ret

; Two rows of paper colours scrolling with the frame counter.
floor:  ld hl,$5800 + ROWS*32
        ld a,(ticks)
        ld c,a
        ld b,64
.cell:  ld a,b
        add a,c
        and 7
        rlca
        rlca
        rlca
        ld (hl),a
        inc hl
        djnz .cell
        ret

ball:   incbin "ball.bin"
x:      db 3
y:      db 5
dx:     db 1
dy:     db 1
ticks:  dw 0
        end start
