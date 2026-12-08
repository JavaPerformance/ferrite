; Planted bug: after 10 seconds a stray pointer writes into code that
; has run (the operand of LD A,0 in score), and the code runs again.
STACK_TOP   equ $FF00

            org $8000
start:      di
            ld sp,STACK_TOP
            ei
loop:       halt
            call beat
            call tick
            call score
            jr loop

tick:       ld hl,(ticks)
            inc hl
            ld (ticks),hl
            ld de,500
            or a
            sbc hl,de
            ret nz
            ; The bug: the pointer should be score_val.
            ld hl,score+1
            jp stray

stray:      ld a,5
            ld (hl),a
            ret

score:      ld a,0
            ld (score_val),a
            ret

beat:       ld hl,$57FF
            inc (hl)
            ret

score_val:  db 0
ticks:      dw 0
            end start
