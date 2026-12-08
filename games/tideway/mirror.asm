; Tideway: in the mirror region (the same bytes in bank 0 and bank 7,
; so the 128K's double buffer reads them whichever bank is paged): the
; course, the ground's patterns and the skyline (gen/road.asm), the
; scaled objects (made by zx_gfx::road::make_scaled) and the glyph
; planes.
;@ var course:road_seg[] readonly
;@ var tw_pats:u8[96] readonly
;@ var tw_pano:u8[512] readonly
;@ var o_van:rsp_obj readonly
;@ var o_cart:rsp_obj readonly
;@ var o_pole:rsp_obj readonly
;@ var o_box:rsp_obj readonly
;@ var isle_names:u8[24] readonly
        org MIRROR_START
        include "data.asm"
        include "gen/road.asm"
mirror_end:
        assert mirror_end <= GLYPHS

        org GLYPHS
        include "gen/glyphs.asm"
