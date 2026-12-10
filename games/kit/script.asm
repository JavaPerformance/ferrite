; =====================================================================
; Ferrite Game Kit - scripts and bullets (scr_): enemy bullets fired in
; patterns (aimed, fans, rings, spirals) and waves scripted as data on
; the Kit’s actors and paths: spawn an actor on a path, wait, fire from
; actors, loop, wait for the wave to be cleared, signal the game. Paths
; fire too: a PATH_EVENT step whose event is SCR_EV or more fires
; pattern event - SCR_EV of the game's table (the game's actor handler
; passes its events to scr_event).
;
;       ld hl,patterns          ; the table PATH_EVENT fires from
;       ld de,gfx_bullet        ; the bullets' XOR graphic
;       call scr_init
;       ld hl,wave1             ; a script (struct scr_step)
;       call scr_script
;   main: ...
;       ld a,(elapsed)
;       call act_update         ; the actors (handler: call scr_event)
;       ld a,(elapsed)
;       call scr_update         ; the script and the bullets
;       call cam_sprites
;       ld hl,ship_box          ; a bullet in the ship's box? (killed)
;       call scr_hit
;
; Bullets. SCR_MAX of them, bullet n drawn by XOR object SCR_XO0 + n
; (Sprites: drawn by spr_frame, clipped to its view). Positions are
; world pixels with a 1/256 fraction, shown through the camera
; (cam_sx, cam_sy: wrapping worlds too); a bullet leaving the camera's
; view, or whose life (frames; 0: no limit) runs out, is gone. Angles
; are the Kit's (maths.asm): 256 a turn, 0 = +x, 64 = down the screen;
; speeds in 1/16 pixel a frame (1-127).
;
; A pattern (struct scr_pat): db kind, n, angle, step, speed, life:
;   SCR_AIM     n bullets at the target (act_target_x, _y), step apart
;               (the angle to 1/32 of an octant: scr2_atan)
;   SCR_FAN     n bullets centred on angle, step apart
;   SCR_RING    n bullets from angle, step apart (step 256 / n: a ring)
;   SCR_SPIRAL  n bullets from the spin (scr_spin), step apart; then the
;               spin turns by angle (fired again and again: a spiral)
;
; A script is a list of 8-byte steps (struct scr_step: db cmd, a, dw p,
; x, y):
;   SCR_SPAWN   an actor of type a at x, y on path p (act_spawn,
;               act_path; while none is free, the step waits)
;   SCR_WAIT    the next step a frames later
;   SCR_FIRE    pattern p from the last actor spawned (a = 0) or from
;               every live actor of type a
;   SCR_LOOP    back p steps, until the steps have run a times (a = 0:
;               for ever; such a loop needs a SCR_WAIT)
;   SCR_CLEAR   wait until no actor is alive (the wave is cleared)
;   SCR_SIGNAL  scr_signal = a (the game reads it: a message, a speed-up)
;   SCR_END     the script is over
;
;@ module script uses core util sprite_frames actor camera
;@ config SCR_MAX 8
;@ config SCR_XO0 0
;@ config SCR_EV 16
;@ reserve SCR_TAB 16*SCR_MAX fast
;@ reserve SCR_VARS 16 fast
; =====================================================================
        assert SCR_MAX >= 1 && SCR_XO0 + SCR_MAX <= XO_MAX

;@ struct scr_bullet 16
;@   field on:u8 @SB_ON
;@   field life:u8 @SB_LIFE
;@   field x:i16.8 @SB_XF
;@   field y:i16.8 @SB_YF
;@   field owner:u8 @SB_OWN
;@ struct scr_pat 6
;@   field kind:u8 @0
;@   field n:u8 @1
;@   field angle:u8 @2
;@   field step:u8 @3
;@   field speed:u8 @4
;@   field life:u8 @5
;@ struct scr_step 8
;@   field cmd:u8 @0
;@   field a:u8 @1
;@   field p:ptr @2
;@   field x:i16 @4
;@   field y:i16 @6
;@ struct scr_box 6
;@   field x:i16 @0
;@   field y:i16 @2
;@   field w:u8 @4
;@   field h:u8 @5
;@ var scr_bullets:scr_bullet[SCR_MAX]
;@ var scr_at:ptr<const scr_step>
;@ var scr_signal:u8
;@ var scr_spin:u8
;@ var scr_owner:u8
;@ const SCR_AIM
;@ const SCR_FAN
;@ const SCR_RING
;@ const SCR_SPIRAL
;@ const SCR_END
;@ const SCR_SPAWN
;@ const SCR_WAIT
;@ const SCR_FIRE
;@ const SCR_LOOP
;@ const SCR_CLEAR
;@ const SCR_SIGNAL
SCR_AIM     equ 0               ; pattern kinds
SCR_FAN     equ 1
SCR_RING    equ 2
SCR_SPIRAL  equ 3
SCR_END     equ 0               ; script steps
SCR_SPAWN   equ 1
SCR_WAIT    equ 2
SCR_FIRE    equ 3
SCR_LOOP    equ 4
SCR_CLEAR   equ 5
SCR_SIGNAL  equ 6

scr_bullets equ SCR_TAB
SB_ON       equ 0               ; 1: flying
SB_LIFE     equ 1               ; frames left (0: no limit)
SB_XF       equ 2               ; x: fraction, pixels (i16)
SB_X        equ 3
SB_YF       equ 5               ; y: fraction, pixels (i16)
SB_Y        equ 6
SB_VX       equ 8               ; 3 bytes: 1/256 pixel a frame, sign
SB_VY       equ 11
SB_OWN      equ 14              ; scr_owner when fired (the game's)
SB_SIZE     equ 16

scr_at      equ SCR_VARS+0      ; word: the script's next step (0: none)
scr_wait    equ SCR_VARS+2      ; frames before it
scr_loops   equ SCR_VARS+3      ; SCR_LOOP's count
scr_last    equ SCR_VARS+4      ; the actor spawned last
scr_signal  equ SCR_VARS+5      ; SCR_SIGNAL's a
scr_spin    equ SCR_VARS+6      ; SCR_SPIRAL's angle
scr_owner   equ SCR_VARS+7      ; given to the bullets fired (the game's)
scr_gfx     equ SCR_VARS+8      ; word: the bullets' graphic
scr_pats    equ SCR_VARS+10     ; word: the patterns scr_event fires
scr2_t      equ SCR_VARS+12     ; scratch (4)

; ---------------------------------------------------------------------
; scr_init: no bullets (their XOR objects hidden), no script; patterns
; HL (a table of pattern pointers, for scr_event), bullet graphic DE
; (XOR object format).
;@ scr_init(HL=patterns:ptr<const ptr<const scr_pat>>, DE=gfx:ptr)
;@   clobbers AF BC DE HL
;@   cost 2700..2950 + 150..170 per bullet
;@   stack 4
; ---------------------------------------------------------------------
scr_init:
        ld (scr_pats),hl
        ld (scr_gfx),de
        ld hl,SCR_VARS
        ld bc,8
        xor a
        call memset
        jp scr_clear

; ---------------------------------------------------------------------
; scr_clear: every bullet gone.
;@ scr_clear()
;@   clobbers AF BC DE HL
;@   cost 2500..2650 + 150..170 per bullet
;@   stack 4
; ---------------------------------------------------------------------
scr_clear:
        ld hl,SCR_TAB
        ld bc,SB_SIZE*SCR_MAX
        xor a
        call memset
        ld b,SCR_MAX
        ld c,SCR_XO0
.h:     ld a,c
        call spr_hide_xor
        inc c
        djnz .h
        ret

; ---------------------------------------------------------------------
; scr_script: run script HL from its first step (now, at the next
; scr_update).
;@ scr_script(HL=script:ptr<const scr_step>)
;@   clobbers AF
;@   cost 56
; ---------------------------------------------------------------------
scr_script:
        ld (scr_at),hl
        xor a
        ld (scr_wait),a
        ld (scr_loops),a
        ret

; ---------------------------------------------------------------------
; scr_update: elapsed frames of the script and of the bullets' flight,
; then every bullet's XOR object where it shows (gone off the view).
;@ scr_update(A=elapsed:u8)
;@   clobbers AF AF' BC DE HL IY
;@   cost 230..300 + ~600 per bullet
;@   stack 32
;@   requires scr_init called, cam_init called
; ---------------------------------------------------------------------
scr_update:
        or a
        jr z,scr2_show
        push ix
        ld b,a
.f:     push bc
        call scr2_run
        call scr2_move
        pop bc
        djnz .f
        pop ix
        ; (falls into scr2_show)
; scr2_show (internal): each bullet's XOR object at its screen place;
; one off the camera's view is gone.
;@ scr2_show()
;@   clobbers AF BC DE HL
;@   stack 10
;@   internal
scr2_show:
        push ix
        ld ix,SCR_TAB
        ld b,SCR_MAX
        ld c,SCR_XO0
.b:     ld a,(ix+SB_ON)
        or a
        jr z,.n
        push bc
        ld e,(ix+SB_X)
        ld d,(ix+SB_X+1)
        call cam_sx
        push hl
        ld c,(ix+SB_Y)
        ld b,(ix+SB_Y+1)
        call cam_sy
        ex de,hl                ; DE = y
        pop hl                  ; HL = x
        call scr2_inview        ; Z: L = x, E = y inside
        pop bc
        jr nz,.off
        ld a,c
        push bc
        ld c,e
        ld e,l
        call spr_move_xor
        pop bc
        jr .n
.off:   ld (ix+SB_ON),0
        ld a,c
        call spr_hide_xor
.n:     ld de,SB_SIZE
        add ix,de
        inc c
        djnz .b
        pop ix
        ret

; scr2_inview (internal): Z if screen x HL, y DE leave an 8 x 8 graphic
; inside the camera's view.
;@ scr2_inview(HL=x:i16, DE=y:i16) -> Z=inside:bool
;@   clobbers AF B
;@   cost 70..190
;@   pure
;@   internal
scr2_inview:
        ld a,h                  ; x: view_x .. view_x + view_w - 8
        or a
        ret nz
        ld a,(cam_vx)
        ld b,a
        ld a,l
        sub b
        jr c,.no
        ld b,a
        ld a,(cam_vw)
        sub 8
        cp b
        jr c,.no
        ld a,d                  ; y: view_y .. view_y + view_h - 8
        or a
        ret nz
        ld a,(cam_vy)
        ld b,a
        ld a,e
        sub b
        jr c,.no
        ld b,a
        ld a,(cam_vh)
        sub 8
        cp b
        jr c,.no
        xor a
        ret
.no:    or 1
        ret

; ---------------------------------------------------------------------
; scr_fire: a bullet from x, y (world) at angle A, speed L (1/16 pixel a
; frame, 1-127), life H frames (0: no limit). A = the bullet ($FF: all
; SCR_MAX flying).
;@ scr_fire(DE=x:i16, BC=y:i16, A=angle:u8, L=speed:u8, H=life:u8) -> A=bullet:u8
;@   clobbers F AF' BC DE HL
;@   cost 1200..2500
;@   stack 10
;@   requires scr_init called
; ---------------------------------------------------------------------
scr_fire:
        push ix
        push af
        push hl
        ld ix,SCR_TAB
        ld hl,SB_SIZE
        ld a,SCR_MAX
.f:     ex af,af'
        ld a,(ix+SB_ON)
        or a
        jr z,.free
        ex de,hl
        add ix,de
        ex de,hl
        ex af,af'
        dec a
        jr nz,.f
        pop hl
        pop af
        pop ix
        ld a,$FF
        ret
.free:  ex af,af'
        neg                     ; the bullet: SCR_MAX - A
        add a,SCR_MAX
        ld (scr2_t),a
        ld (ix+SB_ON),1
        pop hl
        ld (ix+SB_LIFE),h
        ld (ix+SB_XF),$80
        ld (ix+SB_X),e
        ld (ix+SB_X+1),d
        ld (ix+SB_YF),$80
        ld (ix+SB_Y),c
        ld (ix+SB_Y+1),b
        ld a,(scr_owner)
        ld (ix+SB_OWN),a
        pop af                  ; the angle
        push af
        ld e,l                  ; vx = cos x speed / 8
        call scr2_cos
        call scr2_v
        ld (ix+SB_VX),l
        ld (ix+SB_VX+1),h
        ld (ix+SB_VX+2),a
        pop af
        push de
        call scr2_sin           ; vy = sin x speed / 8
        pop de
        call scr2_v
        ld (ix+SB_VY),l
        ld (ix+SB_VY+1),h
        ld (ix+SB_VY+2),a
        ld a,(scr2_t)
        add a,SCR_XO0
        ld de,(scr_gfx)
        call spr_image_xor
        ld a,(scr2_t)
        pop ix
        ret

; scr2_v (internal): AHL = s0.7 A x speed E / 8 (1/256 pixel, sign in
; A; rounded down, as an arithmetic shift). Keeps E.
;@ scr2_v(A=unit:i8, E=speed:u8) -> HL=v:i16, A=sign:u8
;@   clobbers F BC
;@   cost 420..560
;@   stack 4
;@   internal
scr2_v:
        push de
        ld c,a
        or a
        jp p,.p
        neg
.p:     call mul8               ; HL = |A| x E
        bit 7,c
        jr z,.s
        xor a                   ; negative: HL = -HL
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.s:     pop de
        sra h
        rr l
        sra h
        rr l
        sra h
        rr l
        ld a,h
        rla
        sbc a,a
        ret

; scr2_sin, scr2_cos (internal): A = the s0.7 sine (cosine) of angle A
; (256 a turn), from a quarter table.
;@ scr2_cos(A=angle:u8) -> A=cosine:i8
;@   clobbers F HL
;@   cost 90..130
;@   internal
scr2_cos:
        add a,64
;@ scr2_sin(A=angle:u8) -> A=sine:i8
;@   clobbers F HL
;@   cost 80..120
;@   internal
scr2_sin:
        ld h,a                  ; H: the angle
        and 127
        cp 65
        jr c,.q
        neg                     ; 65..127: 128 - a
        add a,128
.q:     add a,scr_sin_tab&255
        ld l,a
        ld a,h
        ld h,scr_sin_tab/256
        jr nc,.n
        inc h
.n:     rla                     ; the second half: negative
        ld a,(hl)
        ret nc
        neg
        ret

; scr2_atan (internal): A = the angle (256 a turn, 0 = +x, 64 = +y) of
; dx HL, dy DE: both made 7-bit, the octant's angle from a table of
; atan(small / large) in 32nds.
;@ scr2_atan(HL=dx:i16, DE=dy:i16) -> A=angle:u8
;@   clobbers F BC DE HL
;@   cost 300..1500
;@   stack 2
;@   internal
scr2_atan:
        ld c,0                  ; C: bit 0 dx < 0, bit 1 dy < 0
        bit 7,h
        jr z,.x
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        set 0,c
.x:     bit 7,d
        jr z,.sh
        xor a
        sub e
        ld e,a
        sbc a,a
        sub d
        ld d,a
        set 1,c
.sh:    ld a,h                  ; |dx|, |dy| under 128 both
        or d
        jr nz,.half
        ld a,l
        or e
        jp p,.ok
.half:  srl h
        rr l
        srl d
        rr e
        jr .sh
.ok:    ld a,l
        cp e
        jr nc,.xbig
        ld b,e                  ; |dy| larger: 64 - atan(x / y)
        call .oct
        neg
        add a,64
        jr .quad
.xbig:  ld b,l                  ; |dx| larger: atan(y / x)
        ld a,e
        call .oct
.quad:  bit 0,c                 ; dx < 0: 128 - a
        jr z,.q1
        neg
        add a,128
.q1:    bit 1,c                 ; dy < 0: -a
        ret z
        neg
        ret
.oct:   or a                    ; A = small, B = large: the table at
        ret z                   ; small x 32 / large
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld e,b
        ld d,0
        ld a,-1
.dv:    inc a
        or a
        sbc hl,de
        jr nc,.dv
        ld hl,scr_atan_tab
        add a,l
        ld l,a
        adc a,h
        sub l
        ld h,a
        ld a,(hl)
        ret

scr_sin_tab:                    ; sin(i / 256 turn) x 127, i 0-64
        db 0,3,6,9,12,16,19,22,25,28,31,34,37,40,43,46
        db 49,51,54,57,60,63,65,68,71,73,76,78,81,83,85,88
        db 90,92,94,96,98,100,102,104,106,107,109,111,112,113,115,116
        db 117,118,120,121,122,122,123,124,125,125,126,126,126,127,127,127
        db 127
scr_atan_tab:                   ; atan(i / 32) in 256ths of a turn, i 0-32
        db 0,1,3,4,5,6,8,9,10,11,12,13,15,16,17,18
        db 19,20,21,22,23,24,25,25,26,27,28,29,29,30,31,31
        db 32

; ---------------------------------------------------------------------
; scr_pattern: fire pattern HL (struct scr_pat) from x, y (world).
;@ scr_pattern(HL=pattern:ptr<const scr_pat>, DE=x:i16, BC=y:i16)
;@   clobbers AF AF' DE HL IY
;@   cost 300..2400 + 1400..2400 per bullet
;@   stack 18
;@   requires scr_init called
; ---------------------------------------------------------------------
scr_pattern:
        push hl
        pop iy                  ; IY = the pattern
        ld (scr2_t+1),de        ; (x; y in BC)
        ld a,(iy+0)
        cp SCR_AIM
        jr nz,.fan
        push bc                 ; aimed: the angle to the target
        ld hl,(act_target_x)
        or a
        sbc hl,de
        call cam2_near
        push hl
        ld hl,(act_target_y)
        or a
        sbc hl,bc
        ex de,hl
        pop hl
        call scr2_atan
        pop bc
        jr .centre
.fan:   cp SCR_FAN
        ld a,(iy+2)
        jr z,.centre
        ld a,(iy+0)
        cp SCR_SPIRAL
        ld a,(iy+2)
        jr nz,.go               ; a ring: from angle
        ld hl,scr_spin          ; a spiral: from the spin, which turns
        ld a,(hl)
        push af
        add a,(iy+2)
        ld (hl),a
        pop af
        jr .go
.centre:push bc                 ; centred: from angle - (n - 1) step / 2
        push af
        ld a,(iy+1)
        dec a
        ld e,(iy+3)
        call mul8
        srl h
        rr l
        pop af
        sub l
        pop bc
.go:    ld d,(iy+1)             ; D = n
.b:     push af
        push de
        push bc
        ld de,(scr2_t+1)
        ld l,(iy+4)             ; speed, life
        ld h,(iy+5)
        call scr_fire
        pop bc
        pop de
        pop af
        add a,(iy+3)
        dec d
        jr nz,.b
        ret

; ---------------------------------------------------------------------
; scr_event: an actor's event (its handler passes them on): SCR_EV or
; more fires pattern event - SCR_EV of scr_init's table from the actor.
;@ scr_event(IX=actor:ptr<actor>, A=event:u8)
;@   clobbers AF AF' BC DE HL IY
;@   cost 330..2600 + 1400..2400 per bullet
;@   stack 18
; ---------------------------------------------------------------------
scr_event:
        sub SCR_EV
        ret c
        add a,a
        ld e,a
        ld d,0
        ld hl,(scr_pats)
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ld e,(ix+A_X)
        ld d,(ix+A_X+1)
        ld c,(ix+A_Y)
        ld b,(ix+A_Y+1)
        jp scr_pattern

; ---------------------------------------------------------------------
; scr_hit: A = a flying bullet inside box HL (struct scr_box: world x,
; y, w, h; the short way round a wrapping world), which is gone now;
; $FF: none.
;@ scr_hit(HL=box:ptr<const scr_box>) -> A=bullet:u8
;@   clobbers F B DE HL IY
;@   cost 100..160 + 60..260 per bullet
;@   stack 8
; ---------------------------------------------------------------------
scr_hit:
        push ix
        push hl
        pop iy
        ld ix,SCR_TAB
        ld b,SCR_MAX
.b:     ld a,(ix+SB_ON)
        or a
        jr z,.n
        ld l,(ix+SB_X)          ; x - box x, the short way, in 0 .. w - 1
        ld h,(ix+SB_X+1)
        ld e,(iy+0)
        ld d,(iy+1)
        or a
        sbc hl,de
        push de
        call cam2_near
        pop de
        ld a,h
        or a
        jr nz,.n
        ld a,l
        cp (iy+4)
        jr nc,.n
        ld l,(ix+SB_Y)          ; y - box y in 0 .. h - 1
        ld h,(ix+SB_Y+1)
        ld e,(iy+2)
        ld d,(iy+3)
        or a
        sbc hl,de
        ld a,h
        or a
        jr nz,.n
        ld a,l
        cp (iy+5)
        jr c,.hit
.n:     ld de,SB_SIZE
        add ix,de
        djnz .b
        pop ix
        ld a,$FF
        ret
.hit:   ld (ix+SB_ON),0
        ld a,SCR_MAX
        sub b
        push af
        add a,SCR_XO0
        call spr_hide_xor
        pop af
        pop ix
        ret

; ---------------------------------------------------------------------
; scr_kill: bullet A gone.
;@ scr_kill(A=bullet:u8)
;@   clobbers AF DE HL
;@   cost 193
;@   stack 2
;@   requires bullet < SCR_MAX
; ---------------------------------------------------------------------
scr_kill:
        push af
        add a,a
        add a,a
        add a,a
        add a,a
        ld e,a
        ld d,0
        ld hl,SCR_TAB
        add hl,de
        ld (hl),0
        pop af
        add a,SCR_XO0
        jp spr_hide_xor

; scr2_move (internal): one frame of every bullet: life, flight, the
; world's wrap.
;@ scr2_move()
;@   clobbers AF B DE HL IX
;@   cost 70 + 40..300 per bullet
;@   stack 2
;@   internal
scr2_move:
        ld ix,SCR_TAB
        ld b,SCR_MAX
.b:     ld a,(ix+SB_ON)
        or a
        jr z,.n
        ld a,(ix+SB_LIFE)
        or a
        jr z,.m
        dec a
        ld (ix+SB_LIFE),a
        jr nz,.m
        ld (ix+SB_ON),a         ; (its object goes at scr2_show)
        jr .n
.m:     ld a,(ix+SB_XF)
        add a,(ix+SB_VX)
        ld (ix+SB_XF),a
        ld a,(ix+SB_X)
        adc a,(ix+SB_VX+1)
        ld l,a
        ld a,(ix+SB_X+1)
        adc a,(ix+SB_VX+2)
        ld h,a
        call cam2_wrap
        ld (ix+SB_X),l
        ld (ix+SB_X+1),h
        ld a,(ix+SB_YF)
        add a,(ix+SB_VY)
        ld (ix+SB_YF),a
        ld a,(ix+SB_Y)
        adc a,(ix+SB_VY+1)
        ld (ix+SB_Y),a
        ld a,(ix+SB_Y+1)
        adc a,(ix+SB_VY+2)
        ld (ix+SB_Y+1),a
.n:     ld de,SB_SIZE
        add ix,de
        djnz .b
        ret

; scr2_run (internal): one frame of the script.
;@ scr2_run()
;@   clobbers AF AF' BC DE HL IX IY
;@   stack 26
;@   internal
scr2_run:
        ld hl,(scr_at)
        ld a,h
        or l
        ret z
        ld a,(scr_wait)
        or a
        jr z,.step
        dec a
        ld (scr_wait),a
        ret nz
.step:  ld hl,(scr_at)
        ld a,(hl)
        or a                    ; SCR_END
        jr nz,.s1
        ld (scr_at),a
        ld (scr_at+1),a
        ret
.s1:    push hl
        pop iy                  ; IY = the step
        cp SCR_WAIT
        jr nz,.s2
        ld a,(iy+1)
        ld (scr_wait),a
        call .next
        ld a,(scr_wait)
        or a
        ret nz
        jp .step
.s2:    cp SCR_SPAWN
        jr nz,.s3
        ld a,(iy+1)
        ld e,(iy+4)
        ld d,(iy+5)
        ld c,(iy+6)
        ld b,(iy+7)
        call act_spawn
        cp $FF
        ret z                   ; none free: again next frame
        ld (scr_last),a
        ld hl,(scr_at)
        push hl
        pop iy
        ld e,(iy+2)
        ld d,(iy+3)
        call act_path
        call .next
        jp .step
.s3:    cp SCR_FIRE
        jr nz,.s4
        ld ix,ACT_TAB
        ld a,(iy+1)
        or a
        jr nz,.all
        ld a,(scr_last)         ; the last spawned
        add a,a
        add a,a
        add a,a
        add a,a
        add a,a
        ld e,a
        ld d,0
        add ix,de
        ld a,(ix+A_TYPE)
        or a
        call nz,.fire
        call .next
        jp .step
.all:   ld b,ACT_MAX            ; every live actor of type a
.al:    push bc
        ld a,(iy+1)
        cp (ix+A_TYPE)
        call z,.fire
        ld de,ACT_SIZE
        add ix,de
        pop bc
        djnz .al
        call .next
        jp .step
.s4:    cp SCR_LOOP
        jr nz,.s5
        ld a,(iy+1)
        or a
        jr z,.back              ; for ever
        ld hl,scr_loops
        inc (hl)
        cp (hl)
        jr z,.done
        jr c,.done
.back:  ld l,(iy+2)             ; back p steps
        ld h,(iy+3)
        add hl,hl
        add hl,hl
        add hl,hl
        ex de,hl
        ld hl,(scr_at)
        or a
        sbc hl,de
        ld (scr_at),hl
        jp .step
.done:  xor a
        ld (scr_loops),a
        call .next
        jp .step
.s5:    cp SCR_CLEAR
        jr nz,.s6
        ld hl,ACT_TAB           ; any actor alive: wait
        ld de,ACT_SIZE
        ld b,ACT_MAX
.c:     ld a,(hl)
        or a
        ret nz
        add hl,de
        djnz .c
        call .next
        jp .step
.s6:    ld a,(iy+1)             ; SCR_SIGNAL (and anything else)
        ld (scr_signal),a
        call .next
        jp .step
.next:  ld hl,(scr_at)
        ld de,8
        add hl,de
        ld (scr_at),hl
        ret
.fire:  push iy                 ; pattern p from actor IX
        ld l,(iy+2)
        ld h,(iy+3)
        ld e,(ix+A_X)
        ld d,(ix+A_X+1)
        ld c,(ix+A_Y)
        ld b,(ix+A_Y+1)
        call scr_pattern
        pop iy
        ret
