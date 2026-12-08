; Rooms: the Sprites 2 frames and the world (map, tiles, the 48K's rooms
; and the resource table) in the mirror region, the same bytes in bank 0
; and bank 7 so the 128K's double buffer reads them whichever bank is
; paged; the font's glyph planes (map_init adds the tiles at 128).
; Made by ferrite_games::rooms from gfx/sprites.anim and gfx/world.zxa
; (the studio's save writes gen/world.asm too).
;@ var map_world:map_desc readonly
;@ var map_world_phys:pf_params readonly
;@ var map_world_names:u16[] readonly
;@ var BK_RES:u8[] readonly
;@ var gfx_pip_stand:u8[]
;@ var gfx_pip_walk1:u8[]
;@ var gfx_pip_walk2:u8[]
;@ var gfx_pip_jump:u8[]
;@ var gfx_pip_climb:u8[]
;@ var gfx_pip_stand_l:u8[]
;@ var gfx_pip_walk1_l:u8[]
;@ var gfx_pip_walk2_l:u8[]
;@ var gfx_pip_jump_l:u8[]
;@ var gfx_pip_climb_l:u8[]
;@ var gfx_crawler_a:u8[]
;@ var gfx_crawler_b:u8[]
;@ var gfx_crawler_a_l:u8[]
;@ var gfx_crawler_b_l:u8[]
;@ var gfx_bat_a:u8[]
;@ var gfx_bat_b:u8[]
;@ var gfx_lift:u8[]
        org MIRROR_START
        include "gen/sprites.asm"
        include "gen/world.asm"
mirror_end:
        assert mirror_end <= GLYPHS

        org GLYPHS
        include "gen/glyphs.asm"
