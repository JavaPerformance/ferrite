; =====================================================================
; Ferrite Game Kit demo: the smallest complete program using the kit.
; Two bouncing balls on the 48K, five on the 128K, plus the player's ship.
; O P Q A move it and SPACE plays a sound. The 48K leaves time for the
; visible-screen redraw above the playfield. The 128K uses a hidden screen.
; Build: ferrite_games::demo::project() (cargo test -p ferrite-games --test kit)
; =====================================================================

; ---- memory map ------------------------------------------------------
KIT_VARS    equ $5B00           ; 256 bytes of kit variables
SPR_TAB     equ $5C00           ; sprite slots (32 bytes each)
SPR_SLOTS   equ 8
VARS        equ $5D00           ; the demo's own variables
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
balls       equ VARS            ; 7 x (dx, dy)
ticks       equ VARS+16         ; word: main loop iterations
NBALLS      equ 5               ; ship is always in slot 5
NBALLS48    equ 2
TOP48       equ 40              ; first sprite line on the single screen
ball_count  equ VARS+18
play_top    equ VARS+19

        org $8000
start:  di
        ld sp,STACK_TOP
        call kit_init
        call kit_mirror
        call input_init
        call snd_init
        call bg_init
        call spr_clear
        ld hl,VARS
        ld bc,32
        xor a
        call memset
        ld hl,$1234
        call srand
        ; the map: a checker of tiles with a frame, attributes by row
        ld hl,TILEMAP
        ld de,ATTRBG
        ld c,0                  ; row
.row:   ld b,0                  ; column
.col:   ld a,b
        xor c
        and 3
        add a,128               ; tiles 128-131
        ld (hl),a
        ld a,c
        cp 2
        jr nc,.play
        ld (hl),0               ; rows 0-1: HUD, blank
        ld a,$47
        jr .at
.play:  and 7
        jr nz,.c
        inc a
.c:     ld (de),a               ; ink = row & 7, black paper
        ld a,(de)
.at:    ld (de),a
        inc hl
        inc de
        inc b
        ld a,b
        cp 32
        jr nz,.col
        inc c
        ld a,c
        cp 24
        jr nz,.row
        ld a,0
        call cls
        ld c,0
        ld e,24
        call bg_draw_rows
        ld hl,title
        ld bc,$0000
        ld e,$46
        call print_str
        call kit_copy_screen
        ld a,1
        call db_enable          ; double buffer on a 128K
        ld a,(machine)
        or a
        ld b,NBALLS
        ld c,16
        jr nz,.limits
        ld b,NBALLS48
        ld c,TOP48
.limits:
        ld a,c
        ld (play_top),a
        ld a,b
        ld (ball_count),a
.ball:  push bc
        ld a,b
        dec a
        push af
        call rand
        and 127
        add a,40
        ld d,a                  ; x
        call rand
        and 127
        ld hl,play_top
        add a,(hl)
        add a,4
        ld c,a                  ; y
        ld b,d
        pop af
        push af
        ld hl,gfx_ball
        ld d,$F8                ; keep paper/bright, own ink
        ld e,$42                ; bright red
        call spr_set
        pop af
        add a,a
        ld l,a
        ld h,balls/256
        ld a,balls&255
        add a,l
        ld e,a
        ld d,h                  ; DE = this ball's (dx, dy)
        call rand               ; (rand returns its seed in HL)
        and 1
        add a,a
        dec a
        ld (de),a               ; dx = +-1
        inc e
        call rand
        and 1
        add a,a
        dec a
        ld (de),a               ; dy
        pop bc
        djnz .ball
        ; the player's sprite: the last slot
        ld a,NBALLS
        ld bc,120*256+100
        ld hl,gfx_ship
        ld de,$F847
        call spr_set

main:   call frame_sync
        call db_flip
        call db_begin
        call bg_apply
        call spr_render
        call db_end
        call read_input
        call move_balls
        call move_ship
        ld hl,(ticks)
        inc hl
        ld (ticks),hl
        jr main

move_balls:
        ld a,0
.b:     push af
        call spr_slot
        pop af
        push af
        add a,a
        add a,balls&255
        ld l,a
        ld h,balls/256
        ld a,(ix+S_X)
        add a,(hl)
        cp 238
        jr c,.xok
        ld a,(hl)
        neg
        ld (hl),a
        add a,(ix+S_X)
.xok:   ld (ix+S_X),a
        inc l
        ld a,(play_top)
        ld b,a
        ld a,(ix+S_Y)
        add a,(hl)
        cp b
        jr c,.yflip
        cp 176
        jr c,.yok
.yflip: ld a,(hl)
        neg
        ld (hl),a
        add a,(ix+S_Y)
.yok:   ld (ix+S_Y),a
        pop af
        inc a
        ld hl,ball_count
        cp (hl)
        jr nz,.b
        ret

move_ship:
        ld a,NBALLS
        call spr_slot
        ld a,(in_now)
        ld b,a
        bit 0,b
        jr z,.l
        ld a,(ix+S_X)
        cp 238
        jr nc,.l
        inc (ix+S_X)
        inc (ix+S_X)
.l:     bit 1,b
        jr z,.d
        ld a,(ix+S_X)
        cp 2
        jr c,.d
        dec (ix+S_X)
        dec (ix+S_X)
.d:     bit 2,b
        jr z,.u
        ld a,(ix+S_Y)
        cp 175
        jr nc,.u
        inc (ix+S_Y)
        inc (ix+S_Y)
.u:     bit 3,b
        jr z,.f
        ld a,(ix+S_Y)
        ld hl,play_top
        sub 2
        cp (hl)
        jr c,.f
        dec (ix+S_Y)
        dec (ix+S_Y)
.f:     ld a,(in_new)
        and IN_FIRE
        ret z
        ld hl,sfx_zap
        ld a,1
        jp sfx_play

sfx_zap:
        db 12,40,6,$F0          ; 12 frames, period 40 rising, AY volume 15
        db 6,120,-10,$A1        ; noisy tail
        db 0

title:  db "FERRITE GAME KIT DEMO",1,0,1,"48K: 3 SPRITES   128K: 6 SPRITES",0

        include "../core.asm"
        include "../screen.asm"
        include "../bg.asm"
        include "../sprites.asm"
        include "../input.asm"
        include "../sound.asm"
        include "../util.asm"
        include "gen/notes.asm"
MUS_INSTR:
        db 1,0
        dw mus_zero,mus_arp0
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
