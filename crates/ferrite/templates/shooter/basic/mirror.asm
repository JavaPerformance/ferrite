; The animation frames and animations in the mirror region (the same
; bytes in bank 0 and bank 7, so the 128K's double buffer can draw them
; whichever bank is paged) and the glyph planes (font and tiles). Made
; from gfx/shooter.anim (gen/sprites.asm).
;@ var gfx_ship:u8[]
;@ var gfx_bug_flap:anim_step[] readonly
        org MIRROR_START
        include "gen/sprites.asm"
mirror_end:
        assert mirror_end <= GLYPHS

        org GLYPHS
        include "gen/glyphs.asm"
