; Glimmerwood 2: data the C code reads, from the original's generators
; (ferrite_games::glimmerwood2: the same tables and music as
; games/showcase): the light and flare tables, the tile classes and
; palette, the music and the rarer creatures' frames (spider, wraith,
; puff); in main memory, because the play step runs in RAM bank 1 (paged
; at $C000), bank 7 is there while the second screen is drawn, and the
; ISR plays the music at any time. The light map is the Kit's MIRROR_BUF
; (free once kit_mirror has run, at the start).
;@ var pal_table:u8[36] readonly
;@ var glyph_class:u8[256] readonly
;@ var glyph_flags:u8[256] readonly
;@ var glyph_paint:u8[256] readonly
;@ var light_pat:u8[100] readonly
;@ var flare_rings:u16[6] readonly
;@ var sine32:u8[32] readonly
;@ const G_LAMP_TL
;@ const G_LIT_TL
;@ const G_DEW
;@ var song_game:u8[1] readonly
;@ var song_dawn:u8[1] readonly
;@ var song_over:u8[1] readonly
;@ var song_ready:u8[1] readonly
;@ var spr_spider_a:u8[1] readonly
;@ var spr_spider_b:u8[1] readonly
;@ var spr_wraith_a:u8[1] readonly
;@ var spr_wraith_b:u8[1] readonly
;@ var spr_puff_a:u8[1] readonly
;@ var spr_puff_b:u8[1] readonly
;@ var g2_ticker:u8[1] readonly
;@ var light:u8[768]
light       equ MIRROR_BUF      ; the light map (kit_mirror has run by then)
        include "gen/tables.asm"
        include "gen/notes.asm"
        include "gen/music.asm"
        include "gen/sprites_low.asm"
