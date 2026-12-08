; The front end (Kit 5: kit/front.asm and what it uses), as in Rooms,
; code that runs between games or once an update outside the game's own
; frame, placed where the game's main block does not reach:
;   * contended RAM after the Kit's blocks (COLD up to the game's code
;     at $7600): the title, menus, hi-scores, scenes, replay, the extra
;     controls;
;   * bank 0 at $C000-$DAFF (the 128K's second screen is bank 7's; on a
;     48K plain RAM): saving (only from the front end's pages, where
;     bank 0 is paged), its buffers, and the recording of the last game
;     (rec_step runs between updates, after db_end has paged bank 0).
; The front end's record (rooms_game) and the hi-scores the table starts
; with (rooms_best) are here; the record names main.bas's start, frame,
; auto_input, title, game_over and score (a BASIC name is its label with
; _ before it); main.bas calls fe_run.
;@ var rooms_game:fe_game readonly
;@ var rooms_best:hs_entry[] readonly
;@ const REC_BUF
;@ const REC_SIZE

COLD        equ $65C0           ; after the Kit's blocks (asserted below)
SCN_FADE    equ $7500           ; scene.asm's fade table (a page), last

SAV_SYS     equ $C000           ; save.asm's blocks (294, 256, 256 bytes)
SAV_BUF     equ $C200
SAV_SEC     equ $C300
SAV_CODE    equ $C400           ; save.asm
REC_BUF     equ $C900           ; the recording, up to the mirror region
REC_SIZE    equ MIRROR_START-REC_BUF

        org COLD
        include "kit/input2.asm"
        include "kit/replay.asm"
        include "kit/hiscore.asm"
        include "kit/scene.asm"
        include "kit/ui.asm"
        include "kit/front.asm"

rooms_game:
        dw _start, _frame, _auto_input, _title
        dw _game_over, _score
        dw REC_BUF, REC_SIZE
        dw rooms_ticker, rooms_file
        db $46, $70             ; the pages: bright yellow; the choice: black on yellow
        db 150                  ; three seconds after the game is over

rooms_ticker:
        db "ROOMS  -  FIND EVERY SPARK IN THE OLD OBSERVATORY.  O P WALK, Q A CLIMB, SPACE JUMPS, H PAUSES.  "
        db "OR CHOOSE A JOYSTICK OR MOUSE IN CONTROLS.        ",0
rooms_file:
        db "ROOMS",0

rooms_best:                     ; sparks (BCD), initials
        db $20,"PIP"
        db $15,"OWL"
        db $10,"BAT"
        db $05,"EMU"
        db $01,"ANT"
        assert HS_N = 5 && HS_BYTES = 1 && HS_NAME = 3
cold_end:
        assert cold_end <= SCN_FADE
        ; the Kit's blocks in contended RAM end below COLD
        assert SCN_VARS+16 <= COLD && UI_VARS+32 <= COLD
        assert FE_VARS+24 <= COLD && REC_VARS+12 <= COLD && HS_VARS+2 <= COLD
        assert HS_TAB+HS_N*HS_SIZE <= COLD && IN2_VARS+4 <= COLD && SAV_VARS+64 <= COLD

        org SAV_CODE
        include "kit/save.asm"
save_end:
        assert save_end <= REC_BUF
        assert REC_SIZE >= $1000
