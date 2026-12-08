; =====================================================================
; A new game on the Ferrite Game Kit: a starry sky and a ship you move
; with the keys (O P Q A, SPACE beeps) or a joystick, at 50 frames a
; second; double buffered on the 128K, racing the beam on the 48K.
; Change it and save: live reload puts the change into the running game.
; The Kit is in kit/ (kit/README.md); gfx_ship is gfx/sprites.art.
; =====================================================================

; ---- memory map (the Kit's tables, page aligned) ----------------------
KIT_VARS    equ $5B00           ; 256 bytes of Kit variables
SPR_TAB     equ $5C00           ; sprite slots (32 bytes each)
SPR_SLOTS   equ 8
VARS        equ $5D00           ; this game's variables
MIRROR_BUF  equ $5E00           ; 1 KB buffer for kit_mirror (128K start)
SPR_OWN0    equ $6200           ; who painted each cell, screen 0 / 1
SPR_OWN1    equ $6500
TILEMAP     equ $A000           ; 768: glyph per cell (uncontended RAM)
ATTRBG      equ $A300           ; 768: background attributes
BGQ         equ $A600           ; 512: change queues
IM2_PAGE    equ $BE             ; IM2 table $BE00-$BF00, ISR jump $BFBF
STACK_TOP   equ $BE00
MIRROR_START equ $DB00          ; same bytes in bank 0 and bank 7
GLYPHS      equ $F800           ; 2 KB glyph planes (font + tiles)
ticks       equ VARS            ; word: frames of the main loop
SHIP        equ 0               ; the ship's sprite slot

        org $8000
start:  di
        ld sp,STACK_TOP
        call kit_init           ; machine, IM 2, frame counter
        call kit_mirror         ; 128K: the mirror region into bank 7
        call input_init
        call snd_init
        call bg_init
        call spr_clear
        ld hl,0
        ld (ticks),hl
        ld hl,$2026
        call srand
        call draw_sky
        xor a
        call cls
        ld c,0
        ld e,24
        call bg_draw_rows       ; the sky on the screen
        ld hl,title
        ld bc,$0000             ; column 0, row 0
        ld e,$46                ; bright yellow
        call print_str
        call kit_copy_screen
        ld a,1
        call db_enable          ; double buffer on a 128K
        ld a,SHIP
        ld bc,120*256+100       ; x 120, y 100
        ld hl,gfx_ship
        ld de,$F847             ; own ink: bright white
        call spr_set

main:   call frame_sync         ; wait for the frame (50 a second)
        call db_flip
        call db_begin
        call bg_apply
        call spr_render         ; the sprites
        call db_end
        call read_input
        call move_ship
        ld hl,(ticks)
        inc hl
        ld (ticks),hl
        jr main

; The background: a few stars (tile 128) on black.
draw_sky:
        ld hl,TILEMAP
        ld de,ATTRBG
        ld bc,768
.cell:  push hl
        call rand               ; A = a random byte (HL: the seed)
        pop hl
        ld (hl),0
        cp 12
        jr nc,.attr
        ld a,h                  ; not in the title rows (the first 64 cells)
        cp TILEMAP/256
        jr nz,.star
        ld a,l
        cp 64
        jr c,.attr
.star:  ld (hl),128
.attr:  ld a,c
        and 1
        ld a,$05                ; cyan
        jr nz,.set
        ld a,$47                ; bright white
.set:   ld (de),a
        inc hl
        inc de
        dec bc
        ld a,b
        or c
        jr nz,.cell
        ret

; One frame of the game: move the ship with what is held.
move_ship:
        ld a,SHIP
        call spr_slot           ; IX = the ship's slot
        ld a,(in_now)
        ld b,a
        bit 0,b                 ; right
        jr z,.l
        ld a,(ix+S_X)
        cp 238
        jr nc,.l
        inc (ix+S_X)
        inc (ix+S_X)
.l:     bit 1,b                 ; left
        jr z,.d
        ld a,(ix+S_X)
        cp 2
        jr c,.d
        dec (ix+S_X)
        dec (ix+S_X)
.d:     bit 2,b                 ; down
        jr z,.u
        ld a,(ix+S_Y)
        cp 175
        jr nc,.u
        inc (ix+S_Y)
        inc (ix+S_Y)
.u:     bit 3,b                 ; up
        jr z,.f
        ld a,(ix+S_Y)
        cp 18
        jr c,.f
        dec (ix+S_Y)
        dec (ix+S_Y)
.f:     ld a,(in_new)
        and IN_FIRE
        ret z
        ld hl,sfx_beep
        ld a,1
        jp sfx_play

; SPACE: a short beep (frames, period, sweep, volume and flags).
sfx_beep:
        db 6,60,4,$C0
        db 0

title:  db "MY NEW GAME",1,0,1,"O P Q A MOVE  SPACE BEEPS",0

        include "kit/core.asm"
        include "kit/screen.asm"
        include "kit/bg.asm"
        include "kit/sprites.asm"
        include "kit/input.asm"
        include "kit/sound.asm"
        include "kit/util.asm"
        include "gen/notes.asm"
MUS_INSTR:
        db 0,0
code_end:
        assert code_end <= TILEMAP

        org MIRROR_START
        include "gen/sprites.asm"
mirror_end:
        assert mirror_end <= GLYPHS

        org GLYPHS
        include "gen/glyphs.asm"

        end start
