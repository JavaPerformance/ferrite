; A constructed crash for the crash walk-back (docs/studio/S8.md):
; draw_bar saves its screen pointer with PUSH HL and never takes it off
; the stack, so its RET goes to the screen line instead of its caller.

        org $8000
start:
        ei
main:
        halt
        ld hl,(ticks)
        inc hl
        ld (ticks),hl
        ld a,l
        cp 150              ; the bar appears after three seconds
        jr nz,main
        ld hl,$4800         ; the bar's screen line
        call draw_bar
        jr main

; Fill one pixel line of 32 bytes at HL.
draw_bar:
        push hl             ; keeps the start of the line
        ld b,32
.fill:
        ld (hl),$ff
        inc hl
        djnz .fill
        ret

ticks:  dw 0
        end start
