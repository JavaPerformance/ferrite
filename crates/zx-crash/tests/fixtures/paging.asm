; A constructed crash for the crash walk-back (docs/studio/S8.md):
; the sound routine lives in RAM bank 1 at $C000, but after five
; seconds the game pages bank 3 before calling it.

        org $8000
start:
        ei
main:
        halt
        ld hl,(ticks)
        inc hl
        ld (ticks),hl
        ld a,l
        cp 250
        ld a,1              ; the bank of play_sound
        jr nz,call_it
        ld a,3              ; the wrong bank
call_it:
        call page_in
        call play_sound
        jr main

; Page RAM bank A in at $C000 (the screen stays bank 5, ROM 1).
page_in:
        or $10
        ld bc,$7ffd
        out (c),a
        ret

ticks:  dw 0

        bank 1
        org $c000
play_sound:
        ld a,(ticks)
        and 7
        out ($fe),a
        ret
        endbank
        end start
