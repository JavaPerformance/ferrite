; Cogwhistle: the data, the front end and the isometric module.
;   * in the main block (contended RAM, read only now and then): the
;     rooms, block types and frames (gen/iso.asm, the studio's export of
;     gfx/cogwhistle.zxa);
;   * after the Kit's blocks in contended RAM (COLD, up to the game's
;     code at $7600): Kit 5's front end (the title, menus, hi-scores,
;     scenes, replay), code that runs between games or once an update;
;   * above iso.asm's buffers (ISO_BUF: the background and work buffers,
;     7.5 KB at $C000), in fast RAM: iso.asm, whose inner loops run every
;     update, then the recording of the last game, up to the glyphs.
;@ var cw_rooms:u16[8] readonly
;@ var cw_kinds:u8[80] readonly
;@ var cw_titles:char[] readonly
;@ var cw_game:fe_game readonly
;@ var cw_best:hs_entry[] readonly

        include "gen/iso.asm"

COLD        equ $65C0           ; after the Kit's blocks (asserted below)
SCN_FADE    equ $7500           ; scene.asm's fade table (a page), last
ISO_CODE    equ $DE10

        org COLD
        include "../kit/input2.asm"
        include "../kit/replay.asm"
        include "../kit/hiscore.asm"
        include "../kit/scene.asm"
        include "../kit/ui.asm"
        include "../kit/front.asm"

cw_game:
        dw _start, _frame, _pilot, _title
        dw _game_over, _score
        dw REC_BUF, REC_SIZE
        dw cw_ticker, cw_file
        db $46, $30             ; the pages: bright yellow; the choice: black on yellow
        db 30                   ; updates after the end (2.4 s)

cw_best:                        ; cogs found (BCD: cogs, keys left), initials
        db $43,"TIK"
        db $40,"TOK"
        db $30,"PIN"
        db $20,"COG"
        db $10,"NUT"
        assert HS_N = 5 && HS_BYTES = 1 && HS_NAME = 3
cw_file:
        db "COGWHIST",0          ; (up to 8 letters: save.asm)
cw_ticker:
        db "COGWHISTLE  -  THE TOWER CLOCK HAS STOPPED, AND FOUR COGS OF ITS GOING TRAIN "
        db "ARE LOST IN THE STOREROOMS UNDER THE BELFRY. THE CLOCK'S LITTLE BRASS PORTER "
        db "GOES DOWN TO FIND THEM. PUSH THE CRATES, CLIMB THEM TO THE HIGH STACKS, AND "
        db "KEEP CLEAR OF THE DUST MITES.  Q A O P WALK, SPACE JUMPS.        ",0
cold_end:
        assert cold_end <= SCN_FADE
        ; the Kit's blocks in contended RAM end below COLD
        assert SCN_VARS+16 <= COLD && UI_VARS+32 <= COLD
        assert FE_VARS+24 <= COLD && REC_VARS+12 <= COLD && HS_VARS+2 <= COLD
        assert HS_TAB+HS_N*HS_SIZE <= COLD && IN2_VARS+4 <= COLD && SAV_VARS+64 <= COLD

        org ISO_CODE
        include "../kit/iso.asm"
REC_BUF:                        ; the recording, up to the glyphs
REC_SIZE    equ GLYPHS-REC_BUF
        assert ISO_BUF_END <= ISO_CODE
        assert REC_SIZE >= $400

        org GLYPHS
        include "gen/glyphs.asm"
