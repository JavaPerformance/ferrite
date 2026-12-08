; Skerry Post: in the mirror region (the same bytes in bank 0 and bank
; 7, so the 128K's double buffer runs it whichever bank is paged): the
; Kit's cells, flight and world modules (no self-modifying code), the
; game's data, and the glyph planes (the font, the title's wave and
; plane). (panel.asm is in the main block: the Kit adds it there.)
        org MIRROR_START
        include "../kit/cells.asm"
        include "../kit/flight.asm"
        include "../kit/world.asm"
        include "data.asm"
mirror_end:
        assert mirror_end <= GLYPHS

        org GLYPHS
        include "gen/glyphs.asm"
