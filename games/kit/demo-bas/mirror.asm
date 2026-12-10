; Ferrite Game Kit demo in BASIC: the sprite graphics in the mirror region
; (the same bytes in bank 0 and bank 7, so the 128K's double buffer can
; draw them whichever bank is paged) and the glyph planes, as in the asm
; demo. main.bas reaches the graphics through asm.bas (the ;@ var lines).
;@ var gfx_ball:u8[]
;@ var gfx_ship:u8[]
        org MIRROR_START
        include "gen/sprites.asm"
mirror_end:
        assert mirror_end <= GLYPHS
        IFDEF SPR_BACKDROP
        assert mirror_end <= SPR_BACKDROP && SPR_BACKDROP+6144 <= GLYPHS
        ENDIF

        org GLYPHS
        include "gen/glyphs.asm"
