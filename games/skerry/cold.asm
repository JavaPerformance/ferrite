; Skerry Post: the front end (Kit 5: games/kit/front.asm and what it
; uses), code that runs between games or once an update outside the
; game's own frame, placed where the game's main block does not reach:
;   * contended RAM after the Kit's blocks (COLD up to the game's code
;     at $7600): the title, menus, hi-scores, scenes, replay, controls;
;   * bank 0 at $C000-$DAFF (the 128K's second screen is bank 7's):
;     saving (only from the front end's pages, where bank 0 is paged),
;     its buffers, and the recording of the last game.
; The front end's record (skerry_game) and the first hi-scores
; (skerry_best) are here too; main.c calls fe_run.
;@ var skerry_game:fe_game readonly
;@ var skerry_best:hs_entry[] readonly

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

skerry_game:
        dw _start, _frame, _auto_keys, skerry_title
        dw _game_over, _score
        dw REC_BUF, REC_SIZE
        dw skerry_ticker, skerry_file
        db $45, $78             ; the pages: bright cyan; the choice: black on white
        db 150                  ; three seconds after the last plane

skerry_best:                    ; BCD scores, initials
        db $00,$25,$00,"GUL"
        db $00,$20,$00,"TRN"
        db $00,$15,$00,"PUF"
        db $00,$10,$00,"SKU"
        db $00,$05,$00,"EID"
        assert HS_N = 5 && HS_BYTES = 3 && HS_NAME = 3

; The title page's top: the name, a line of sea and a skerry.
skerry_title:
        ld hl,skerry_t_name
        ld bc,6*256+2
        ld e,BRIGHT|INK_BLUE|PAPER_CYAN
        call print_str
        ld hl,skerry_t_sub
        ld bc,4*256+4
        ld e,BRIGHT|INK_BLACK|PAPER_CYAN
        call print_str
        ld bc,0*256+6           ; the sea: column 0-31 of row 6
.s:     ld a,T_WAVE
        ld e,BRIGHT|INK_BLUE|PAPER_CYAN
        call print_glyph
        inc b
        ld a,b
        cp 32
        jr nz,.s
        ld bc,14*256+5          ; the plane over it
        ld a,T_PLANE
        ld e,BRIGHT|INK_BLACK|PAPER_CYAN
        call print_glyph
        inc b
        ld a,T_PLANE+1
        jp print_glyph

T_WAVE      equ 128             ; ferrite_games::skerry's glyphs
T_PLANE     equ 129
skerry_t_name:
        db "S K E R R Y   P O S T",0
skerry_t_sub:
        db "THE ISLAND MAIL, BY AIR",0
skerry_file:
        db "SKERRY",0
skerry_ticker:
        db "SKERRY POST  -  FLY THE MAIL FROM STRIP TO STRIP AMONG THE ISLANDS "
        db "AND SET THE TERN DOWN GENTLY: WINGS LEVEL, SINKING SLOWLY, NOSE UP.  "
        db "Q A: NOSE DOWN, UP.  O P: BANK.  SPACE WITH Q A: THROTTLE.  SPACE: BRAKES.        ",0
cold_end:
        assert cold_end <= SCN_FADE
        assert SCN_VARS+16 <= COLD && UI_VARS+32 <= COLD
        assert FE_VARS+24 <= COLD && REC_VARS+12 <= COLD && HS_VARS+2 <= COLD
        assert HS_TAB+HS_N*HS_SIZE <= COLD && IN2_VARS+4 <= COLD && SAV_VARS+64 <= COLD

        org SAV_CODE
        include "../kit/save.asm"
save_end:
        assert save_end <= REC_BUF
        assert REC_SIZE >= $1000
