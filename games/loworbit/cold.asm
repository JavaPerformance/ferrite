; Low Orbit: the Kit front end in contended RAM after the Kit's
; blocks (COLD up to the game's code at $7600), as in Swarm; and from
; $C000 the rest of the game that the main block has no room for. Low
; Orbit draws into the shown screen on both machines (no double buffer:
; with the 128K's flip, $C000-$FFFF pages between banks 0 and 7, and the
; game needs all 48K's RAM: docs/kit/SCROLLING.md), so $C000 up is plain RAM:
; saving and its buffers, the scroll, stamp, camera and script modules,
; the scanner, the sound tables, the XOR graphics, the ground's map,
; the band's export (layer records, maps, pods), the rings (the ground's,
; written as the camera moves, and the hills' and the city's), the
; sprites, the recording, and the glyph planes at GLYPHS.
;@ var lo_game:fe_game readonly
;@ var lo_best:hs_entry[] readonly
;@ var map_orbit:scl_def[3] readonly
;@ var map_orbit_m2:u8[256] readonly
;@ var map_orbit_attrs:u8[3] readonly
;@ var map_orbit_ents:u8[] readonly
;@ const map_orbit_START_X
;@ var gfx_bolt:u8[]
;@ var gfx_bullet:u8[]
;@ var lo_ground:u8[256]
;@ var gfx_skimmer:u8[]
;@ var gfx_skimmer_l:u8[]
;@ var gfx_lancer:u8[]
;@ var gfx_harvester_pulse:anim_step[] readonly
;@ var gfx_spinner_turn:anim_step[] readonly

COLD        equ $65C0
SCN_FADE    equ $7500

SAV_SYS     equ $C000           ; save.asm's blocks (294, 256, 256 bytes)
SAV_BUF     equ $C200
SAV_SEC     equ $C300
SAV_CODE    equ $C400

        org COLD
        include "../kit/input2.asm"
        include "../kit/replay.asm"
        include "../kit/hiscore.asm"
        include "../kit/scene.asm"
        include "../kit/ui.asm"
        include "../kit/front.asm"

lo_game:
        dw _start, _frame, _auto_keys, lo_title
        dw _game_over, _score
        dw REC_BUF, REC_SIZE
        dw lo_ticker, lo_file
        db $45, $78             ; the pages: bright cyan; the choice: black on white
        db 100                  ; two seconds after the end

lo_best:                        ; BCD scores, initials
        db $00,$50,$00,"ORB"
        db $00,$40,$00,"POD"
        db $00,$30,$00,"SKY"
        db $00,$20,$00,"ARC"
        db $00,$10,$00,"DEW"
        assert HS_N = 5 && HS_BYTES = 3 && HS_NAME = 3

; The title page's top: the name, under it a strip of the planet's
; ground with a pod in its middle.
lo_title:
        ld hl,lo_t_name
        ld bc,10*256+2
        ld e,BRIGHT|INK_CYAN
        call print_str
        ld bc,8*256+5           ; column 8, row 5: 16 tiles
        ld hl,lo_t_row
.t:     ld a,(hl)
        or a
        ret z
        inc hl
        ld e,BRIGHT|INK_GREEN
        cp T_POD
        jr c,.p
        ld e,BRIGHT|INK_YELLOW
.p:     push hl
        call print_glyph
        pop hl
        inc b
        jr .t

T_POD       equ 184             ; main.c's T_POD (a pod: two tiles)
T_GROUND    equ 180             ; the ground's four tiles
lo_t_row:
        db T_GROUND,T_GROUND+1,T_GROUND+2,T_GROUND+3,T_GROUND,T_GROUND+1,T_GROUND+2,T_GROUND+3
        db T_POD,T_POD+1,T_GROUND,T_GROUND+1,T_GROUND+2,T_GROUND+3,T_GROUND,T_GROUND+1
        db 0
lo_t_name:
        db "L O W   O R B I T",0
lo_file:
        db "LOWORBIT",0
lo_ticker:
        db "LOW ORBIT  -  KEEP THE SEED PODS ALIVE: RAIDERS COME DOWN TO "
        db "DRAIN THEM. THE PODS ARE YOUR RADAR TOO - THE SCANNER SHOWS RAIDERS "
        db "ONLY NEAR A LIVE POD.  O P THRUST, Q A CLIMB AND DIVE, SPACE FIRES.        ",0
; lo_clear_queue: the background's queue all zero (bg_init empties it;
; this clears what earlier games left past its end, so that a replay's
; state is the same as the game's).
;@ lo_clear_queue()
;@   clobbers AF BC DE HL
;@   cost 10800
lo_clear_queue:
        ld hl,BGQ
        ld de,BGQ+1
        ld bc,511
        ld (hl),0
        ldir
        ret
cold_end:
        assert cold_end <= SCN_FADE
        assert SCN_VARS+16 <= COLD && UI_VARS+32 <= COLD
        assert FE_VARS+24 <= COLD && REC_VARS+12 <= COLD && HS_VARS+2 <= COLD
        assert HS_TAB+HS_N*HS_SIZE <= COLD && IN2_VARS+4 <= COLD && SAV_VARS+64 <= COLD

        org SAV_CODE
        include "../kit/save.asm"
        include "../kit/scroll.asm"
        include "../kit/stamp.asm"
        include "../kit/camera.asm"
        include "../kit/script.asm"
        include "gen/orbit.asm"
        include "scan.asm"
        include "gen/notes.asm"         ; the sound tables (the Kit's sound module)
MUS_INSTR:
        db 0,0
        include "gen/xor.asm"           ; the bolt's and the bullets' XOR graphics
lo_ground:                      ; the ground's map (pods wither in it)
        ds 256
        align 32
map_orbit_MRING:                ; the ground's ring
        ds map_orbit_MRING_SIZE
map_orbit_RING:                 ; the hills' and the city's (scl_layer fills them)
        ds map_orbit_RING_SIZE
        include "gen/sprites.asm"
REC_BUF:                        ; the recording, up to the glyphs
REC_SIZE    equ GLYPHS-REC_BUF
        assert REC_SIZE >= $500

        org GLYPHS
        include "gen/glyphs.asm"
