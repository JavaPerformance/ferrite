; Swarm: the front end (Kit 5: games/kit/front.asm and what it uses),
; code that runs between games or once an update outside the game's own
; frame, placed where the game's main block does not reach:
;   * contended RAM after the Kit's blocks (COLD up to the game's code
;     at $7600): the title, menus, hi-scores, scenes, replay, the extra
;     controls;
;   * bank 0 at $C000-$DAFF (the 128K's second screen is bank 7's; on a
;     48K plain RAM): saving (only from the front end's pages, where
;     bank 0 is paged), its buffers, and the recording of the last game
;     (rec_step runs between updates, after db_end has paged bank 0).
; The front end's record (swarm_game) and the hi-scores the table
; starts with (swarm_best) are here too; main.c calls fe_run.
;@ var swarm_game:fe_game readonly
;@ var swarm_best:hs_entry[] readonly

COLD        equ $65C0           ; after the Kit's blocks (asserted below)
SCN_FADE    equ $7500           ; scene.asm's fade table (a page), last

SAV_SYS     equ $C000           ; save.asm's blocks (294, 256, 256 bytes)
SAV_BUF     equ $C200
SAV_SEC     equ $C300
SAV_CODE    equ $C400           ; save.asm
REC_BUF     equ $C900           ; the recording, up to the mirror region
REC_SIZE    equ MIRROR_START-REC_BUF

        org COLD
        include "../kit/input2.asm"
        include "../kit/replay.asm"
        include "../kit/hiscore.asm"
        include "../kit/scene.asm"
        include "../kit/ui.asm"
        include "../kit/front.asm"

swarm_game:
        dw _start, _frame, _auto_keys, swarm_title
        dw _game_over, _score
        dw REC_BUF, REC_SIZE
        dw swarm_ticker, swarm_file
        db $45, $78             ; the pages: bright cyan; the choice: black on white
        db 100                  ; two seconds after the last ship

swarm_best:                     ; BCD scores, initials
        db $00,$50,$00,"HIV"
        db $00,$40,$00,"BEE"
        db $00,$30,$00,"BUZ"
        db $00,$20,$00,"WAX"
        db $00,$10,$00,"ANT"
        assert HS_N = 5 && HS_BYTES = 3 && HS_NAME = 3

; The title page's top: the name over a row of drones in the hive's
; colours (main.c's row_ink), hornets at the ends.
swarm_title:
        ld hl,swarm_t_name
        ld bc,9*256+2
        ld e,BRIGHT|INK_YELLOW
        call print_str
        ld bc,4*256+5           ; column 4, row 5
        ld hl,swarm_t_drones
.d:     ld a,(hl)               ; the glyph (0: the end), its colour
        or a
        ret z
        inc hl
        ld e,(hl)
        inc hl
        push hl
        push af
        call print_glyph        ; (B, C, E kept)
        pop af
        inc a
        inc b
        call print_glyph
        inc b
        inc b
        pop hl
        jr .d

T_MITE      equ 128             ; main.c's T_MITE_A, T_HORNET_A
T_HORNET    equ 132
swarm_t_drones:
        db T_HORNET,BRIGHT|INK_MAGENTA, T_MITE,BRIGHT|INK_CYAN, T_MITE,BRIGHT|INK_GREEN, T_MITE,BRIGHT|INK_YELLOW
        db T_MITE,BRIGHT|INK_MAGENTA, T_MITE,BRIGHT|INK_CYAN, T_MITE,BRIGHT|INK_GREEN, T_HORNET,BRIGHT|INK_YELLOW
        db 0
swarm_t_name:
        db "S  W  A  R  M",0
swarm_file:
        db "SWARM",0
swarm_ticker:
        db "SWARM  -  KEEP THE HIVE FROM SPREADING: SHOOT THE DRONES "
        db "BEFORE THEY SETTLE AND BUD.  O P MOVE, SPACE FIRES, H PAUSES.  "
        db "OR CHOOSE A JOYSTICK OR MOUSE IN CONTROLS.        ",0
cold_end:
        assert cold_end <= SCN_FADE
        ; the Kit's blocks in contended RAM end below COLD
        assert SCN_VARS+16 <= COLD && UI_VARS+32 <= COLD
        assert FE_VARS+24 <= COLD && REC_VARS+12 <= COLD && HS_VARS+2 <= COLD
        assert HS_TAB+HS_N*HS_SIZE <= COLD && IN2_VARS+4 <= COLD && SAV_VARS+64 <= COLD

        org SAV_CODE
        include "../kit/save.asm"
save_end:
        assert save_end <= REC_BUF
        assert REC_SIZE >= $1000
