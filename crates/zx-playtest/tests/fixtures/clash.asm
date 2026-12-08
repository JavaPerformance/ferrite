; Planted bug: a sprite bounces across the border between a red and a
; green part of character row 10, clashing as it crosses.
STACK_TOP   equ $FF00
ROW10       equ $4840           ; first pixel line of character row 10

            org $8000
start:      di
            ld sp,STACK_TOP
            ld hl,$5800+10*32   ; row 10: red ink on black, then green
            ld b,16
red:        ld (hl),$02
            inc hl
            djnz red
            ld b,16
green:      ld (hl),$04
            inc hl
            djnz green
            ld a,112
            ld (sx),a
            call sprite
            ei
loop:       halt
            call beat
            call sprite         ; erase (XOR)
            ld a,(dx)
            ld b,a
            ld a,(sx)
            add a,b
            ld (sx),a
            cp 140
            jr nz,notr
            ld a,-1
            ld (dx),a
notr:       ld a,(sx)
            cp 112
            jr nz,notl
            ld a,1
            ld (dx),a
notl:       call sprite         ; draw
            jr loop

; XOR an 8x8 block at pixel column sx in character row 10.
sprite:     ld a,(sx)
            ld c,a
            rrca
            rrca
            rrca
            and 31
            ld l,a
            ld h,0
            ld de,ROW10
            add hl,de
            ld a,c
            and 7
            ld b,a
            ld d,$FF
            ld e,0
            jr z,noshift
shift:      srl d
            rr e
            djnz shift
noshift:    ld b,8
line:       ld a,(hl)
            xor d
            ld (hl),a
            inc l
            ld a,(hl)
            xor e
            ld (hl),a
            dec l
            inc h
            djnz line
            ret

beat:       ld hl,$57FF
            inc (hl)
            ret

sx:         db 112
dx:         db 1
            end start
