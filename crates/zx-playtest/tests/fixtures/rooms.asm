; Planted bug: four rooms in a row (P goes right, O left), but the
; exit test stops at the third: the vault is never reached.
STACK_TOP   equ $FF00

            org $8000
start:      di
            ld sp,STACK_TOP
            xor a
            ld (room_cur),a
            call draw
            ei
loop:       halt
            call beat
            call keys
            jr loop

keys:       ld bc,$DFFE         ; P O I U Y: P is bit 0, O bit 1
            in a,(c)
            cpl
            and 3
            ld hl,last
            ld b,(hl)
            ld (hl),a
            ld c,a
            ld a,b
            cpl
            and c               ; newly pressed
            ret z
            bit 0,a
            jr nz,right
            ld a,(room_cur)
            or a
            ret z
            dec a
            jr go
right:      ld a,(room_cur)
            cp 2                ; the bug: should be 3
            ret nc
            inc a
go:         ld (room_cur),a
draw:       ld a,(room_cur)
            ld e,a
            ld d,0
            ld hl,colours
            add hl,de
            ld a,(hl)
            ld hl,$5800
            ld de,$5801
            ld bc,767
            ld (hl),a
            ldir
            ret

beat:       ld hl,$57FF
            inc (hl)
            ret

colours:    db $0F,$17,$27,$37
room_cur:   db 0
last:       db 0
            end start
