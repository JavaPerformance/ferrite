; Planted bug: frame overruns that start after 30 seconds.
; A Kit-like telemetry record (fr_stats, version 1) counts them.
STACK_TOP   equ $FF00

            org $8000
start:      di
            ld sp,STACK_TOP
            ei
loop:       halt
            call beat
            ld hl,(updates)
            inc hl
            ld (updates),hl
            ld hl,(ticks)
            inc hl
            ld (ticks),hl
            ; The bug: after 1500 frames (30 s), every 64th frame does
            ; more work than a frame holds.
            ld de,1500
            or a
            sbc hl,de
            jr c,loop
            ld a,(ticks)
            and 63
            jr nz,loop
            ld bc,4000          ; 4000 x 26 T: about 104,000 T
slow:       dec bc
            ld a,b
            or c
            jr nz,slow
            ld hl,(overruns)
            inc hl
            ld (overruns),hl
            jr loop

; A heartbeat on the screen (the game is alive).
beat:       ld hl,$57FF
            inc (hl)
            ret

fr_stats:   db 1
            dw updates, frames, overruns, rate, 0
updates:    dw 0
frames:     dw 0
overruns:   dw 0
rate:       db 1
ticks:      dw 0
            end start
