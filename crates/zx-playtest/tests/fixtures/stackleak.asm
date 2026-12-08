; Planted bug: every 16th frame leaves a word on the stack.
STACK_TOP   equ $FF00
STACK_SIZE  equ 512

            org $8000
start:      di
            ld sp,STACK_TOP
            ei
loop:       halt
            call beat
            call tick
            jr loop

tick:       ld hl,(ticks)
            inc hl
            ld (ticks),hl
            ld a,l
            and 15
            ret nz
            ; The bug: a push without its pop.
            pop de
            push hl
            push de
            ret

beat:       ld hl,$57FF
            inc (hl)
            ret

ticks:      dw 0
            end start
