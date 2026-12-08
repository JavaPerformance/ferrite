; Planted bug (128K): a double-buffered game loop that draws on the
; screen being shown, right where the beam is. It flips the screens
; every frame ($7FFD bit 3) and then writes line 96 of the *shown*
; screen while the beam draws it, a new pattern each frame: torn.
; Before it, for 10 s, a menu loop draws on the shown screen too, but
; it never flips: single-buffered by design, not reported.
; flip_req: the game claims double buffering (as the Kit's games do).

            org $8000
start:      di
            ; Bank 7 at $C000 (screen 1), screen 0 shown, the 48 ROM.
            ld a,$17
            ld (port),a
            ld bc,$7FFD
            out (c),a
            ; IM 2 with the vector table in bank 7: $FE00-$FF00 all
            ; $FD, a JP to the handler at $FDFD.
            ld hl,$FE00
            ld de,$FE01
            ld bc,256
            ld (hl),$FD
            ldir
            ld a,$C3
            ld ($FDFD),a
            ld hl,isr
            ld ($FDFE),hl
            ld a,$FE
            ld i,a
            im 2
            ; Both screens: white paper, black ink; screen 1's pixels clear.
            ld hl,$D800
            ld de,$D801
            ld bc,767
            ld (hl),$38
            ldir
            ld hl,$C000
            ld de,$C001
            ld bc,6143
            ld (hl),0
            ldir
            ld hl,$5800
            ld de,$5801
            ld bc,767
            ld (hl),$38
            ldir
            ei

; The menu: 500 frames, no flips.
menu:       call frame_sync
            call draw
            ld hl,(ticks)
            inc hl
            ld (ticks),hl
            ld de,500
            or a
            sbc hl,de
            jr c,menu

; The game: flip, then draw on the screen now shown (the bug: the
; hidden one was meant).
game:       call frame_sync
            ld a,(port)
            xor 8
            ld (port),a
            ld bc,$7FFD
            out (c),a
            call draw
            jr game

; Line 96 (row 12, its first line) of the shown screen, over and over
; while the beam passes it: six passes from about line 85 to line
; 105, a new pattern in each. (Six: with the screens alternating, each
; screen's first pass still differs from what that screen shows.)
draw:       ld bc,1300          ; about 33,800 T: the beam near line 85
.wait:      dec bc
            ld a,b
            or c
            jr nz,.wait
            ld h,$48
            ld a,(port)
            and 8
            jr z,.at
            ld h,$C8            ; screen 1 shown: write it (bank 7 at $C000)
.at:        ld e,6
.pass:      ld a,(pat)
            rlca
            ld (pat),a
            ld l,$80            ; $4880: line 96 (row 12, its top line)
            ld b,32
.line:      ld (hl),a
            inc l
            djnz .line
            dec e
            jr nz,.pass
            ret

frame_sync: halt
            ret

isr:        ei
            reti

port:       db 0
pat:        db $0F
ticks:      dw 0
flip_req:   db 0
