; Map orbit (scroll: 3 layers, 2048 px, wraps): made by Ferrite's map studio from
; the asset file. Edit that, not this. Format: games/kit/scroll.asm (scl_def),
; zx_assets::map::scroll. The game defines map_orbit_RING (2048 bytes: the pattern layers' rings,
; filled once) and map_orbit_MRING (1024 bytes: the map layers', written as it moves), 32-aligned.
map_orbit_LAYERS equ 3
map_orbit_W equ 2048
map_orbit_H equ 32
map_orbit_WRAP equ 1
map_orbit_RING_SIZE equ 2048
map_orbit_MRING_SIZE equ 1024
map_orbit_START_X equ 128
map_orbit_START_Y equ 80
map_orbit:                         ; scl_def: top, lines, col, cols, shift, flags; ring, map, width, glyphs; mask
        db 168, 8, 0, 32, 2, 1        ; hills
        dw map_orbit_RING+0, map_orbit_m0, 32, map_orbit_glyphs
        db 0, 0
        db 176, 8, 0, 32, 1, 1        ; city
        dw map_orbit_RING+1024, map_orbit_m1, 32, map_orbit_glyphs
        db 0, 0
        db 184, 8, 1, 31, 0, 5        ; ground
        dw map_orbit_MRING+0, map_orbit_m2, 256, map_orbit_glyphs
        db 0, 0
map_orbit_attrs:
        db $04,$04,$46
map_orbit_m0:                    ; hills: 1 rows of 32
        db $81,$82,$83,$84,$85,$86,$87,$88,$89,$8A,$8B,$8C,$8D,$83,$8E,$8F
        db $90,$91,$92,$93,$94,$95,$96,$97,$98,$99,$9A,$9B,$9C,$92,$9D,$9E
map_orbit_m1:                    ; city: 1 rows of 32
        db $9F,$A0,$9F,$A1,$A2,$A3,$A4,$A5,$A6,$A7,$A7,$A8,$A9,$AA,$AB,$80
        db $AC,$AD,$AE,$A0,$A0,$AF,$AE,$B0,$80,$B1,$B1,$B1,$80,$B2,$80,$B3
map_orbit_m2:                    ; ground: 1 rows of 256
        db $B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5,$B8,$B9,$B5,$B6,$B6,$B7
        db $B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7
        db $B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5
        db $B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5,$B8,$B9,$B5,$B6,$B6,$B7,$B4,$B5
        db $B5,$B6,$B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5,$B7,$B4
        db $B5,$B6,$B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5,$B7,$B4
        db $B6,$B7,$B4,$B5,$B7,$B4,$B8,$B9,$B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6
        db $B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6
        db $B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7
        db $B4,$B5,$B7,$B4,$B8,$B9,$B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7
        db $B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5
        db $B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5
        db $B5,$B6,$B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7,$B8,$B9,$B7,$B4
        db $B5,$B6,$B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5,$B7,$B4
        db $B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6
        db $B6,$B7,$B4,$B5,$B7,$B4,$B5,$B6,$B6,$B7,$B8,$B9,$B7,$B4,$B5,$B6
map_orbit_ents:                    ; count; type, x (word), y, param
        db $06,$01,$50,$00,$20,$00,$01,$C0,$01,$20,$00,$01,$30,$03,$20,$00
        db $01,$A0,$04,$20,$00,$01,$60,$06,$20,$00,$01,$D0,$07,$20,$00
map_orbit_glyphs equ GLYPHS             ; the Kit's planes: the tiles at 128
