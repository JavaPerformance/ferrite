; ---------------------------------------------------------------------
; Game variables (GVARS page) and structures.
; ---------------------------------------------------------------------
SC_TITLE    equ 0
SC_GAME     equ 1
SC_DEMO     equ 2
SC_OVER     equ 3

g_scene     equ GVARS+0
g_level     equ GVARS+1     ; 0-7
g_night     equ GVARS+2     ; 0 = first night (loops make it harder)
g_lives     equ GVARS+3
g_score     equ GVARS+4     ; 3 bytes BCD, most significant first
g_glow      equ GVARS+7     ; 0-128
g_state     equ GVARS+8     ; ST_*
g_timer     equ GVARS+9     ; word
g_demo      equ GVARS+11    ; 1 = attract mode (autopilot)
g_cheat     equ GVARS+12    ; bit 0 invulnerable, bit 1 endless glow, bit 2 autopilot,
                            ; bit 3 no dawn (tests measuring one garden)
g_levsel    equ GVARS+13    ; first level (tests / demo)
g_inv       equ GVARS+14    ; invulnerability frames left
g_tick      equ GVARS+15    ; frame counter for animation
g_drain     equ GVARS+16    ; darkness drain counter
g_nlant     equ GVARS+17    ; lanterns in this level
g_flare     equ GVARS+18    ; flare ring 0 = off, else radius 1-6
g_flcx      equ GVARS+19    ; flare centre cell
g_flcy      equ GVARS+20
g_fltime    equ GVARS+21
g_hud       equ GVARS+22    ; HUD parts to redraw (bits), per screen count below
g_hudn      equ GVARS+23    ; frames left to redraw the HUD (2 = both screens)
g_extra     equ GVARS+24    ; next extra life: score's top BCD byte to reach
g_dewt      equ GVARS+25    ; word: frames until a dewdrop appears / it dries up
g_ndew      equ GVARS+27
g_dews      equ GVARS+28    ; pointer to the level's dew spots (word)
g_dewon     equ GVARS+110   ; 1 = a dewdrop lies at g_dewx, g_dewy (cells)
g_dewx      equ GVARS+111
g_dewy      equ GVARS+112
g_dewg      equ GVARS+113   ; the glyph it covers
g_dawntxt   equ GVARS+114   ; screens still to get the dawn message
g_pipx0     equ GVARS+30    ; Pip's start
g_pipy0     equ GVARS+31
g_lname     equ GVARS+32    ; word: level name
g_auto      equ GVARS+34    ; autopilot state (8 bytes)
g_autot     equ GVARS+42
g_lastx     equ GVARS+43
g_lasty     equ GVARS+44
g_stuck     equ GVARS+45
g_wander    equ GVARS+46
g_wdir      equ GVARS+47
g_jobl      equ GVARS+48    ; light job: lantern being stamped ($FF none)
g_jobr      equ GVARS+49    ; row of its box
g_lit       equ GVARS+50    ; lanterns at full strength
g_speed     equ GVARS+51    ; enemy speed factor (night)
g_glowshown equ GVARS+52    ; glow value on the HUD
g_demot     equ GVARS+53    ; word: demo time left
g_warn      equ GVARS+55    ; low-glow warning timer
g_rank      equ GVARS+56    ; hi-score rank reached (0-4, $FF none)
g_ini       equ GVARS+57    ; 3 bytes: initials being entered
g_dying     equ GVARS+60
g_kills     equ GVARS+61
g_bonus     equ GVARS+62    ; 2 bytes BCD
g_lsnd      equ GVARS+64
g_hiscore   equ GVARS+65    ; 3 bytes BCD: best score (HUD)
g_frames    equ GVARS+68    ; word: frames played this level
g_title     equ GVARS+70    ; title page timer etc.
g_tpage     equ GVARS+72
g_tcount    equ GVARS+73
g_menu      equ GVARS+74
g_flies     equ GVARS+75    ; title fireflies: 3 x 4 bytes
g_demolv    equ GVARS+148   ; garden the next attract-mode demo plays
g_dbg_loops equ GVARS+100   ; word: game loop iterations (tests)
g_dbg_level equ GVARS+102   ; levels completed (tests)
g_dbg_deaths equ GVARS+103
g_dbg_over  equ GVARS+104   ; word: late frames during play (tests)

ST_PLAY     equ 0
ST_DYING    equ 1
ST_DAWN     equ 2
ST_OVER     equ 3
ST_QUIT     equ 4

; Entities live in the kit's sprite slots (32 bytes, ENT = SPR_TAB):
; the slot's S_X/S_Y are the entity's position, and the game's fields
; use the slot's user bytes (S_USER = 16..31). Entity n = sprite slot n:
; 0 = Pip, 1-5 = creatures (a dewdrop is a tile). Moving an entity moves its
; sprite; sync_sprites only picks frames and colours.
E_X     equ S_X     ; pixel x (with E_XF: 8.8 fixed point)
E_Y     equ S_Y
E_TYPE  equ 16      ; ET_*
E_ST    equ 17      ; state
E_XF    equ 18      ; fractions
E_YF    equ 19
E_VX    equ 20      ; velocity, 1/32 pixel per frame
E_VY    equ 21
E_T     equ 22      ; timer
E_A     equ 23      ; animation counter
E_TG    equ 24      ; target lantern
E_HX    equ 25      ; home (spawn) position
E_HY    equ 26
E_P     equ 27      ; phase
E_C     equ 28      ; colour
E_F     equ 29      ; facing / misc
ESIZE   equ SPR_SIZE

ET_NONE   equ 0
ET_MOTH   equ 1
ET_GLOOM  equ 2
ET_BAT    equ 3
ET_SPIDER equ 4
ET_WRAITH equ 5
ET_PIP    equ 8
ET_DEW    equ 9

; enemy states
ES_LIVE   equ 0     ; type-specific behaviour (see enemies.asm)
ES_SNUFF  equ 1     ; moth sitting on a lantern
ES_FLEE   equ 2     ; moth shooed away
ES_DYING  equ 3     ; puff animation
ES_DEAD   equ 4     ; waiting to respawn
ES_DROP   equ 5     ; spider falling
ES_WAIT   equ 6     ; spider at the bottom
ES_CLIMB  equ 7     ; spider going back up

; Lanterns: 6 x 8 bytes at LANT.
L_COL   equ 0
L_ROW   equ 1       ; screen row of the top-left cell
L_STR   equ 2       ; light strength 0 (out) - 3 (full)
L_TGT   equ 3       ; strength it is moving to
L_SNUFF equ 4       ; snuffing progress (a moth on it)
L_STEP  equ 5       ; frames to the next strength step
L_DIRTY equ 6       ; 1 = its light must be stamped again
LSIZE   equ 8
