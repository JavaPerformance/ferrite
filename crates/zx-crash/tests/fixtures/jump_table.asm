; A constructed crash for the crash walk-back (docs/studio/S8.md): a
; jump table of three states, and a state number that grows past them.

        org $8000
start:
        ei
main:
        halt
        ld a,(frames)
        inc a
        ld (frames),a
        cp 100
        jr nz,run
        ld a,7              ; the next state: there are only three
        ld (state),a
run:
        ld a,(state)
        add a,a
        ld e,a
        ld d,0
        ld hl,states
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        ex de,hl
        jp (hl)

states: dw idle, walk, jump
idle:   jr main
walk:   jr main
jump:   jr main

state:  db 0
frames: db 0
        end start
