; Glimmerwood 2: the front end (Kit 5: games/kit/front.asm and what it
; uses), placed where the game's main block does not reach:
;   * contended RAM after the Kit's blocks (COLD up to the game's code):
;     the title, menus, hi-scores, scenes, replay, the extra controls;
;   * bank 0 at $C000-$DAFF (the 128K's second screen is bank 7's):
;     saving, its buffers, and the recording of the last game (rec_step
;     runs between updates, after db_end has paged bank 0).
; The hi-scores the table starts with (the original's) are here; main.c
; has the front end's record and calls fe_run.
;@ var g2_best:hs_entry[5] readonly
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
        include "../kit/input2.asm"
        include "../kit/replay.asm"
        include "../kit/hiscore.asm"
        include "../kit/scene.asm"
        include "../kit/ui.asm"
        include "../kit/front.asm"

g2_best:                        ; BCD scores, initials (the original's table)
        db $01,$50,$00,"PIP"
        db $01,$00,$00,"MOT"
        db $00,$75,$00,"GLO"
        db $00,$50,$00,"FLT"
        db $00,$25,$00,"WRA"
        assert HS_N = 5 && HS_BYTES = 3 && HS_NAME = 3
g2_ticker:                      ; the title's ticker (data.asm declares it)
        db "GLIMMERWOOD 2  -  PIP THE FIREFLY RELIGHTS THE LANTERNS OF THE OLD GARDENS. "
        db "DUSKMOTHS SNUFF THEM, GLOOMS HUNT IN THE DARK. SPACE FIRES A FLARE (IT COSTS GLOW). "
        db "O P Q A MOVE, H PAUSES.        ",0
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
