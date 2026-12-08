; Skerry Post: the sound tables, the aircraft, the view and the world:
; four islands with their strips (ground polygons, wd_poly) and runways
; (wd_rwy, for the landing), their names, the view's colours.
;@ var tern:fl_craft readonly
;@ var sea_view:fl_view readonly
;@ var view_box:u8[4] readonly
;@ var view_colours:u8[3] readonly
;@ var isles:wd_poly[4] readonly
;@ var shapes:wd_poly[4] readonly
;@ var strips:wd_poly[4] readonly
;@ var bars:wd_poly[4] readonly
;@ var posts:wd_mark[9] readonly
;@ var post_isle:u8[9] readonly
;@ var runways:wd_rwy[4] readonly
;@ var isle_names:u8[24] readonly
;@ var compass:u8[32] readonly
        include "gen/notes.asm"
MUS_INSTR:
        db 0,0

; The Tern: a light high-wing mail plane (stalls near 25 m/s, cruises at
; 40); for the game, twice the thrust of the model in the K7 tests (the
; take-off run 12 s, not 25).
tern:   db 0, 65, 77, 36, 9, 123, 205, 180, 32, 20, 60, 21, 8, 77, 22, 40, 7, 2

; The view (sd_cells): no bands; in whole cells, the sky bright cyan,
; the sea bright blue, the cells the horizon crosses blue ink on cyan.
; The ground polygons' colours are in gen/world.asm: the islands bright
; green, the strips bright white, their thresholds red.
sea_view:
        db 6, 0, 2, 3, 0, 0
view_box:
        db 0, 0, 32, 128
view_colours:
        db $6D, $49, $69

; the islands (Ness: home, Holm, Sule, Varde; shapes: the same far off,
; four sides), their strips, the strips' threshold bars, the landmarks
; (posts: a lighthouse, a mast, huts, a chapel) and the runways: made by
; ferrite_games::skerry
        include "gen/world.asm"
isle_names:
        db "NESS ",0
        db "HOLM ",0
        db "SULE ",0
        db "VARDE",0
; the heading tape: a letter every 64, dots between
compass:
        db "N...:...E...:...S...:...W...:..."
