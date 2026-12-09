; =====================================================================
; GLIMMERWOOD - a Ferrite Game Kit showcase.
;
; Pip the firefly relights the lanterns of Glimmerwood's gardens, night
; after night, while duskmoths snuff them out and the gloom hunts in the
; dark. Built from ferrite-game.toml (see README.md).
; =====================================================================

; ---- memory map ------------------------------------------------------
; $4000-$5AFF  screen 0                (bank 5)
; $5B00        autopilot path distances (672, runtime; free after loading)
; $5E00        light map (768)         (runtime; kit_mirror's buffer at start;
;              the PT3 player's variables and the fireflies' frames on the title)
; $6200-$67FF  sprite owner maps       (runtime)
; $6800-$7FFF  data: text, music, effects, title code, rare.asm (loaded, contended RAM)
; $8000-$AFFF  code: kit + game        (loaded, uncontended)
; $B000        kit variables, sprite slots (entities), game variables,
;              lanterns: 4 x 256 bytes (runtime, uncontended: hot data)
; $B400-$BBFF  tile map, background attributes, change queues (runtime)
; $BC00-$BDFF  stack
; $BE00-$BF01  IM2 vector table, ISR jump at $BFBF
; $C000-$DAFF  zx-music's PT3 player and the title module, level data
;              (bank 0 only: never while drawing)
; $DB00-$F7FF  sprites                 (mirror: same in banks 0 and 7)
; $F800-$FFFF  glyphs: font, tiles, logo  (mirror)
KIT_VARS    equ $B000
SPR_TAB     equ $B100
SPR_SLOTS   equ 6               ; Pip and up to five creatures
GVARS       equ $B200
LANT        equ $B300
LIGHT       equ $5E00
MIRROR_BUF  equ $5E00
ENT         equ SPR_TAB         ; entities are the sprite slots
SPR_OWN0    equ $6200           ; sprite owner maps (768 each)
SPR_OWN1    equ $6500
TILEMAP     equ $B400
ATTRBG      equ $B700
BGQ         equ $BA00
STACK_TOP   equ $BE00
IM2_PAGE    equ $BE
MIRROR_START equ $DB00
GLYPHS      equ $F800
SPR_PAINT   equ glyph_paint     ; sprites colour only open ground (tables.asm)

        include "vars.asm"

; ---- data (contended RAM, readable whatever bank is paged) -----------
        org $6800
data_start:
mod_data:
        include "data.asm"
mod_music:
        include "gen/music.asm"
mod_notes:
        include "gen/notes.asm"
mod_logo:
        include "gen/logo.asm"
mod_sprites_low:
        include "gen/sprites_low.asm"
mod_title:
        include "title.asm"
mod_rare:
        include "rare.asm"
data_end:
        assert data_end <= $8000

; ---- code ------------------------------------------------------------
        org $8000
start:  di
        ld sp,STACK_TOP
        call kit_init
        call kit_mirror
        call input_init
        call snd_init
        call pf_init            ; the autopilot's path-finding, in idle time
        call bg_init
        call spr_clear
        call hi_init
        xor a
        ld (g_demo),a
        ld (g_cheat),a
        ld (g_levsel),a
        ld (g_tpage),a
        ld (g_demolv),a
        ld hl,(frames)
        ld a,r
        xor l
        ld l,a
        call srand
        xor a                   ; SC_TITLE
; The scene loop: each scene returns the next one in A.
scene_loop:
        ld (g_scene),a
        call scene_go
        jr scene_loop
scene_go:
        cp SC_GAME
        jp z,game_scene
        cp SC_DEMO
        jp z,demo_scene
        cp SC_OVER
        jp z,over_scene
        jp title_scene

mod_core:
        include "../kit/core.asm"
mod_screen:
        include "../kit/screen.asm"
mod_bg:
        include "../kit/bg.asm"
mod_kit_sprites:
        include "../kit/sprites.asm"
mod_input:
        include "../kit/input.asm"
mod_sound:
        include "../kit/sound.asm"
mod_util:
        include "../kit/util.asm"
mod_game:
        include "game.asm"
mod_light:
        include "light.asm"
mod_enemies:
        include "enemies.asm"
mod_path:
        include "path.asm"
mod_hud:
        include "hud.asm"
mod_tables:
        include "gen/tables.asm"
code_end:
        assert code_end <= KIT_VARS

; ---- cold code and level data (bank 0) ---------------------------------
        org $C000
cold_start:
mod_pt3:
        include "gen/pt3.asm"
mod_dzx0:
        include "gen/dzx0.asm"
mod_levels:
        include "gen/levels.asm"
mod_hiscore:                    ; (title and game-over scenes only: bank 0)
        include "hiscore.asm"
mod_cold:
        include "cold.asm"
cold_end:
        assert cold_end <= MIRROR_START

; ---- mirror: sprites and glyphs ----------------------------------------
        org MIRROR_START
mod_gen_sprites:
        include "gen/sprites.asm"
sprites_end:
        assert sprites_end <= GLYPHS
        org GLYPHS
mod_glyphs:
        include "gen/glyphs.asm"

        end start
