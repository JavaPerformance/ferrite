; Glimmerwood 2: the sprites Pip and the common creatures use (Sprites 2
; frames), the logo's text and the glyph planes (font, tiles, logo: the
; original's) in the mirror region $DB00-$FFFF, which kit_mirror copies to
; bank 7 for the 128K's second screen (so they are there whichever screen
; is drawn). The rarer creatures' frames are in main memory (data.asm).
;@ var spr_pip_r0:u8[1] readonly
;@ var spr_pip_r1:u8[1] readonly
;@ var spr_pip_r2:u8[1] readonly
;@ var spr_pip_l0:u8[1] readonly
;@ var spr_pip_l1:u8[1] readonly
;@ var spr_pip_l2:u8[1] readonly
;@ var spr_gloom_a:u8[1] readonly
;@ var spr_gloom_b:u8[1] readonly
;@ var spr_moth_a:u8[1] readonly
;@ var spr_moth_b:u8[1] readonly
;@ var spr_bat_a:u8[1] readonly
;@ var spr_bat_b:u8[1] readonly
;@ var logo_text:u8[1] readonly
        org MIRROR_START
        include "gen/sprites.asm"
        include "gen/logo.asm"
sprites_end:
        assert sprites_end <= GLYPHS
        org GLYPHS
        include "gen/glyphs.asm"
