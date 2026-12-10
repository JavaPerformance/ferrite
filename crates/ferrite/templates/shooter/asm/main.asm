; =====================================================================
; An arcade shooter on the Ferrite Game Kit (Kit), in assembly: the
; same game as the C and BASIC versions of this template, built the way
; Swarm is (games/swarm). The game's rules are here; the Kit draws
; (Sprites: clipped, animated sprites, XOR shots, particles), flies
; the bugs along their paths (actor), finds the hits (collide) and keeps
; the 50 fps pace (frame). Keys: O P move, SPACE fires (or a joystick).
; The graphics are gfx/shooter.anim (Tools > Graphics studio).
;
; The Kit's routines are called directly; each one's registers are in
; its ;@ contract line (kit/*.asm): `spr_move(A=slot, DE=x, BC=y)` takes
; the slot in A, x in DE and y in BC. The memory the Kit needs
; (STACK_TOP, TILEMAP, the actors' table ACT_TAB...) is placed by the
; build from [kit] in ferrite-game.toml (build/kit.asm).
; =====================================================================

SHIP        equ 0               ; sprite slot 0; the bugs (actors) use slots 1-ACT_MAX
SHOT        equ 0               ; XOR object 0: the ship's shot
BOMB0       equ 1               ; XOR objects 1-2: the bugs' bombs
T_BUG       equ 1               ; the actors' type
EV_BOMB     equ 16              ; a path event: drop a bomb
T_STAR      equ 136             ; the star tiles

        org $8000
start:  di
        ld sp,STACK_TOP
        call kit_init           ; the machine, IM 2, the frame counter
        call kit_mirror         ; 128K: the mirror region into bank 7
        call input_init
        call snd_init
        call bg_init
        call spr_clear
        ld hl,$3A7C
        call srand
        call draw_stars
        xor a
        call cls
        ld c,0                  ; the stars on the screen: rows 0-23
        ld e,24
        call bg_draw_rows
        ld hl,labels            ; SCORE ... SHIPS
        ld bc,0                 ; B = column 0, C = row 0
        ld e,INK_WHITE
        call print_str
        call kit_copy_screen
        ld a,1
        call db_enable          ; double buffering on the 128K
        ld a,1
        call fr_init            ; 50 frames a second
        xor a                   ; sprites drawn in columns 0-31, lines 8-191
        ld e,32
        ld c,8
        ld b,192
        call spr_view
        ld a,SHOT
        ld de,gfx_shot
        call spr_image_xor
        ld a,BOMB0
        ld de,gfx_bomb
        call spr_image_xor
        ld a,BOMB0+1
        ld de,gfx_bomb
        call spr_image_xor
        ld a,SHIP
        ld de,gfx_ship
        call spr_image
        ld a,SHIP
        ld e,BRIGHT+INK_WHITE
        call spr_ink
        ld a,1                  ; col_find looks at the bugs' slots
        ld e,ACT_MAX
        call col_range
        ld hl,on_actor          ; the Kit calls it for the bugs' events
        call act_init
        call new_game

main:   ld a,3
        call fr_update          ; A = frames since the last loop (1 when on time)
        ld (el),a
        call fr_begin
        call spr_frame          ; draw the sprites
        ld a,(hud_dirty)        ; the status line, one part a frame
        or a
        jr z,.hud
        dec a
        ld (hud_dirty),a
        call draw_hud
.hud:   call db_end
        ld a,(flying)
        or a
        call nz,col_update      ; the hitboxes as drawn
        call move_ship
        call move_shot
        xor a
        call move_bomb
        ld a,1
        call move_bomb
        ld a,(el)
        call act_update         ; the bugs fly
        ld a,(el)
        call anim_tick
        ld a,(el)
        call pt_tick
        ld a,(flying)           ; all gone: the next wave
        ld hl,(act_wave_at)
        or h
        or l
        jr nz,.over
        ld hl,wave_no
        inc (hl)
        ld hl,wave
        call act_wave
.over:  ld a,(game_over)        ; a new game: at once in the attract mode,
        or a                    ; else when fire is pressed
        jr z,.tick
        ld a,(autoplay)
        or a
        jr nz,.new
        ld a,(in_new)
        and IN_FIRE
        jr z,.tick
.new:   call new_game
.tick:  ld hl,(ticks)
        inc hl
        ld (ticks),hl
        jr main

; The status line: A = 0 the score, 1 the ships left.
draw_hud:
        and 1
        jr nz,.lives
        ld hl,score
        ld a,3                  ; 3 bytes of BCD: 6 digits
        ld bc,6*256+0
        ld e,BRIGHT+INK_WHITE
        jp print_bcd
.lives: ld a,(lives)
        ld bc,29*256+0
        ld e,BRIGHT+INK_CYAN
        jp print_u8

; The status line changed: draw its 2 parts (twice on the 128K: both
; screens of the double buffer).
hud_changed:
        ld a,(machine)          ; 0 48K, 1 128K
        add a,a
        add a,2
        ld (hud_dirty),a
        ret

; Points: A = tens, up to 9 (as packed BCD, the last digit always 0).
add_score:
        add a,a
        add a,a
        add a,a
        add a,a
        ld (points+2),a
        ld hl,score+2           ; BCD is added from its last byte
        ld de,points+2
        ld b,3
        call bcd_add
        jr hud_changed

; HL = the record of actor A (clobbers DE).
act_ptr:
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl               ; A * ACT_SIZE (32)
        ld de,act
        add hl,de
        ret

; What happens to the bugs: the Kit calls this for each event with
; HL = IX = the bug; its A_EVENT field says what happened.
on_actor:
        ld de,act
        or a
        sbc hl,de
        ld a,l
        rlca                    ; which actor: (HL - act) / 32
        rlca
        rlca
        and 7
        ld b,a                  ; B = the actor; its sprite is slot B + 1
        ld a,(ix+A_EVENT)
        cp ACT_EV_SPAWN
        jr z,.spawn
        cp ACT_EV_END
        jr z,.gone
        cp EV_BOMB
        ret nz
        ld l,(ix+A_X)           ; a bomb from x, y + 6
        ld h,(ix+A_X+1)
        ld e,(ix+A_Y)
        ld d,(ix+A_Y+1)
        ex de,hl
        ld bc,6
        add hl,bc
        ex de,hl
        jr drop_bomb
.spawn: ld hl,flying            ; a new bug from the wave
        inc (hl)
        ld a,b
        inc a
        push bc
        ld de,gfx_bug_flap
        call anim_play
        pop bc
        ld e,INK_MAGENTA+BRIGHT ; green and magenta in turn
        bit 0,b
        jr z,.ink
        ld e,INK_GREEN+BRIGHT
.ink:   ld a,b
        inc a
        jp spr_ink
.gone:  ld hl,flying            ; flew off the bottom
        dec (hl)
        ld a,b
        jp act_kill

; A bomb from HL = x, DE = y (both i16), if one is free and it is on
; the screen.
drop_bomb:
        ld a,h                  ; 4 <= x <= 251
        or d                    ; 8 <= y <= 170
        ret nz
        ld a,l
        cp 4
        ret c
        cp 252
        ret nc
        ld a,e
        cp 8
        ret c
        cp 171
        ret nc
        ld a,(bombs+1)          ; the first free one (y = 0)
        ld b,BOMB0
        ld ix,bombs
        or a
        jr z,.drop
        ld a,(bombs+3)
        inc b
        ld ix,bombs+2
        or a
        ret nz
.drop:  ld a,l
        sub 4
        ld (ix+0),a             ; x - 4
        ld (ix+1),e
        ld c,e
        ld e,a
        ld a,b
        jp spr_move_xor

; Something was hit at HL = x, DE = y: a burst of particles and a bang.
burst:  ld a,h                  ; particles only on the screen
        or d
        jr nz,.bang
        ld a,e
        cp 8
        jr c,.bang
        cp 192
        jr nc,.bang
        ld a,l
        ld c,4
        call pt_burst
.bang:  ld hl,sfx_boom
        ld a,2
        jp sfx_play

; The shot: up 6 pixels a frame; a bug it touches is gone.
move_shot:
        ld a,(shot_y)
        or a
        ret z                   ; no shot
        ld a,(el)
        ld c,a
        add a,a
        add a,c
        add a,a
        ld c,a                  ; C = 6 * elapsed
        add a,10
        ld b,a
        ld a,(shot_y)
        cp b
        jr c,.gone              ; off the top
        sub c
        ld (shot_y),a
        ld a,(flying)
        or a
        jr z,.move
        ld a,(shot_x)           ; which bug is at x + 3, y?
        add a,3
        ld l,a
        ld h,0
        ld a,(shot_y)
        ld e,a
        ld d,0
        call col_find           ; A = its slot, $FF none
        cp $FF
        jr z,.move
        dec a                   ; the actor
        ld (hit),a
        call act_ptr
        push hl
        pop ix
        ld l,(ix+A_X)
        ld h,(ix+A_X+1)
        ld e,(ix+A_Y)
        ld d,(ix+A_Y+1)
        call burst
        ld a,(hit)
        call act_kill
        ld hl,flying
        dec (hl)
        ld a,1
        call add_score
.gone:  xor a
        ld (shot_y),a
        ld a,SHOT
        jp spr_hide_xor
.move:  ld a,(shot_x)
        ld e,a
        ld a,(shot_y)
        ld c,a
        ld a,SHOT
        jp spr_move_xor

ship_hit:
        ld a,(hurt)
        or a
        ret nz                  ; safe for a while after a hit
        ld a,(ship_x)
        ld l,a
        ld h,0
        ld de,180
        call burst
        ld hl,sfx_hurt
        ld a,3
        call sfx_play
        ld a,120
        ld (hurt),a
        ld hl,lives
        ld a,(hl)
        or a
        jr z,.hud
        dec (hl)
.hud:   call hud_changed
        ld a,(lives)
        or a
        ret nz
        inc a
        ld (game_over),a
        ret

; Bomb A falls 3 pixels a frame; it is gone at the bottom or on the ship.
move_bomb:
        ld (bomb_n),a
        add a,a
        ld e,a
        ld d,0
        ld ix,bombs
        add ix,de               ; (IX+0) = x, (IX+1) = y
        ld a,(ix+1)
        or a
        ret z                   ; not falling
        ld a,(el)
        ld b,a
        add a,a
        add a,b
        add a,(ix+1)
        ld (ix+1),a
        cp 187
        jr nc,.off              ; at the bottom
        ld a,(ix+0)             ; on the ship? the point x + 3, y + 2
        add a,3
        ld e,a
        ld d,0
        ld a,(ix+1)
        add a,2
        ld c,a
        ld b,0
        ld a,SHIP
        call col_point          ; NZ: hit
        jr z,.draw
        call .off
        jp ship_hit
.off:   ld (ix+1),0
        ld a,(bomb_n)
        add a,BOMB0
        jp spr_hide_xor
.draw:  ld e,(ix+0)
        ld c,(ix+1)
        ld a,(bomb_n)
        add a,BOMB0
        jp spr_move_xor

; The attract mode: follow the first bug and fire every 16 frames.
; -> A = the control bits.
auto_keys:
        ld l,128                ; L = where to go: the middle, or the bug
        ld ix,act
        ld de,ACT_SIZE
        ld b,ACT_MAX
.find:  ld a,(ix+A_TYPE)
        cp T_BUG
        jr z,.got
        add ix,de
        djnz .find
        jr .aim
.got:   ld l,(ix+A_X)
        ld a,(ix+A_X+1)
        or a
        jr z,.aim               ; on the screen
        ld l,0
        jp m,.aim               ; left of it
        ld l,255                ; right of it
.aim:   ld c,0
        ld a,(ship_x)
        sub 4
        cp l
        jr c,.r
        jr z,.r
        set 1,c                 ; IN_LEFT
.r:     ld a,(ship_x)
        add a,4
        cp l
        jr nc,.f
        set 0,c                 ; IN_RIGHT
.f:     ld a,(ticks)
        and 15
        jr nz,.done
        set 4,c                 ; IN_FIRE
.done:  ld a,c
        ret

move_ship:
        call read_input         ; A = what is held, in_new what was pressed now
        ld b,a
        ld a,(in_new)
        and IN_FIRE
        ld c,a                  ; C = fire
        ld a,b
        or a
        jr z,.auto
        xor a                   ; a key: the player plays
        ld (autoplay),a
.auto:  ld a,(autoplay)
        or a
        jr z,.keys
        call auto_keys
        ld b,a
        and IN_FIRE
        ld c,a
.keys:  ld a,(el)               ; B = the bits, C = fire
        add a,a
        ld d,a                  ; D = 2 pixels a frame
        bit 0,b                 ; right
        jr z,.left
        ld a,(ship_x)
        cp 246
        jr nc,.left
        add a,d
        ld (ship_x),a
.left:  bit 1,b
        jr z,.fire
        ld a,(ship_x)
        cp 11
        jr c,.fire
        sub d
        ld (ship_x),a
.fire:  ld a,c
        or a
        jr z,.ship
        ld a,(shot_y)
        or a
        jr nz,.ship             ; one shot at a time
        ld a,(ship_x)
        sub 4
        ld (shot_x),a
        ld e,a
        ld a,168
        ld (shot_y),a
        ld c,a
        ld a,SHOT
        call spr_move_xor
        ld hl,sfx_shot
        xor a
        call sfx_play
.ship:  ld a,(ship_x)
        ld e,a
        ld d,0
        ld (act_target_x),de    ; (paths can aim at the ship)
        ld bc,180
        ld (act_target_y),bc
        ld a,SHIP
        call spr_move
        ld a,(hurt)
        or a
        jr z,.touch
        ld hl,el                ; hurt goes down to 0, flashing red
        sub (hl)
        jr nc,.h
        xor a
.h:     ld (hurt),a
        ld e,BRIGHT+INK_WHITE
        and 4
        jr z,.ink
        ld e,BRIGHT+INK_RED
.ink:   ld a,SHIP
        call spr_ink
.touch: ld a,(hurt)
        or a
        ret nz
        ld a,(flying)
        or a
        ret z
        ld a,SHIP               ; does a bug touch the ship?
        ld e,1
        ld c,ACT_MAX
        call col_scan           ; A = its slot, $FF none
        inc a
        ret z
        jp ship_hit

; The sky: stars (tiles T_STAR, T_STAR + 1) below the status line.
draw_stars:
        ld de,0                 ; DE = the cell, 0-767
.cell:  push de
        call rand               ; A = a random byte
        pop de
        ld c,a
        ld hl,TILEMAP
        add hl,de
        ld (hl),0
        ld a,d
        or a
        jr nz,.sky
        ld a,e
        cp 32
        jr c,.top               ; row 0: the status line
.sky:   ld a,c
        cp 10
        jr nc,.attr
        and 1
        add a,T_STAR
        ld (hl),a
.attr:  bit 0,c
        ld a,INK_WHITE
        jr z,.set
        ld a,INK_BLUE+BRIGHT
        jr .set
.top:   ld a,INK_WHITE
.set:   ld hl,ATTRBG
        add hl,de
        ld (hl),a
        inc de
        ld a,d
        cp 3                    ; 768 cells
        jr nz,.cell
        ret

new_game:
        ld a,3
        ld (lives),a
        xor a
        ld (score),a
        ld (score+1),a
        ld (score+2),a
        ld (game_over),a
        ld (hurt),a
        ld (wave_no),a
        ld (shot_y),a
        ld (bombs+1),a
        ld (bombs+3),a
        ld a,128
        ld (ship_x),a
        ld a,SHOT
        call spr_hide_xor
        ld a,BOMB0
        call spr_hide_xor
        ld a,BOMB0+1
        call spr_hide_xor
        ld b,0                  ; every bug gone
.kill:  ld a,b
        call act_ptr
        ld a,(hl)               ; A_TYPE: 0 free
        or a
        ld a,b
        push bc
        call nz,act_kill
        pop bc
        inc b
        ld a,b
        cp ACT_MAX
        jr c,.kill
        xor a
        ld (flying),a
        ld hl,wave
        call act_wave
        jp hud_changed

; ---- data ---------------------------------------------------------------
; Sound effects: frames, period, sweep, volume and flags.
sfx_shot:   db 4,20,8,12*SFX_VOL
            db SFX_END
sfx_boom:   db 10,200,-12&$FF,15*SFX_VOL|SFX_NOISE
            db SFX_END
sfx_hurt:   db 30,250,-4&$FF,15*SFX_VOL|SFX_NOISE
            db SFX_END

; Paths (the actor module's steps: command, a, b, frames). Velocities
; are in 1/16 pixel a frame; a turn turns the velocity a little each
; frame.
swoop_left:
        db PATH_VEL,40,24,24            ; in from the top left
        db PATH_TURN,10,0,40            ; a curve
        db PATH_EVENT,EV_BOMB,0,0
        db PATH_TURN,-10&$FF,0,40
        db PATH_EVENT,EV_BOMB,0,0
        db PATH_VEL,-8&$FF,40,120       ; down and away
        db PATH_END,0,0,0
swoop_right:
        db PATH_VEL,-40&$FF,24,24
        db PATH_TURN,-10&$FF,0,40
        db PATH_EVENT,EV_BOMB,0,0
        db PATH_TURN,10,0,40
        db PATH_EVENT,EV_BOMB,0,0
        db PATH_VEL,8,40,120
        db PATH_END,0,0,0

; A wave: a bug every 20 frames, from the left and the right in turn
; (frames to wait, type, path, x, y).
wave:
        rept 4
        db 20,T_BUG
        dw swoop_left,24,12
        db 20,T_BUG
        dw swoop_right,232,12
        endr
        db WAVE_END

; SCORE at column 0, SHIPS at column 23 (1, column, row: move; 0: end).
labels: db "SCORE",1,23,0,"SHIPS",0

; The XOR objects' graphics (gfx_shot, gfx_bomb), the sound module's
; note tables and an empty instrument list (no music yet). gen/ is
; made by Ferrite.
        include "gen/xor.asm"
        include "gen/notes.asm"
MUS_INSTR:
        db 0,0

; ---- variables ----------------------------------------------------------
el:         db 0                ; frames since the last loop
lives:      db 0
game_over:  db 0
ticks:      dw 0                ; main loop iterations (the tests read it)
autoplay:   db 1                ; until a key is pressed, the ship plays itself
score:      db 0,0,0            ; BCD, 6 digits
points:     db 0,0,0            ; what add_score adds
hud_dirty:  db 0                ; parts of the status line still to draw
flying:     db 0                ; bugs in the air
wave_no:    db 0
hurt:       db 0                ; frames the ship is safe after a hit
hit:        db 0                ; the bug the shot hit
ship_x:     db 128
shot_x:     db 0
shot_y:     db 0                ; 0: no shot
bomb_n:     db 0
bombs:      db 0,0,0,0          ; x, y of each bomb (y 0: none)

; ---- the Kit ------------------------------------------------------------
        include "kit/core.asm"
        include "kit/screen.asm"
        include "kit/bg.asm"
        include "kit/util.asm"
        include "kit/sprites.asm"
        include "kit/sprite_frames.asm"
        include "kit/actor.asm"
        include "kit/collide.asm"
        include "kit/frame.asm"
        include "kit/input.asm"
        include "kit/sound.asm"
code_end:
        assert code_end <= FR_VARS      ; below the Kit's tables (build/kit.asm)

; The animation frames and animations (gfx/shooter.anim) in the mirror
; region: the same bytes in bank 0 and bank 7, so the 128K's double
; buffer can draw them whichever bank is paged. Then the font and the
; star tiles.
        org MIRROR_START
        include "gen/sprites.asm"
mirror_end:
        assert mirror_end <= GLYPHS

        org GLYPHS
        include "gen/glyphs.asm"

        end start
