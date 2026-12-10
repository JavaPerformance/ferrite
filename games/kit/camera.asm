; =====================================================================
; Ferrite Game Kit - camera (cam_): where the view looks in a world
; bigger than the screen. It follows a target with a dead zone (the
; target moves freely inside it; at its edge the camera moves), looks
; ahead the way the target faces (swinging over at look_rate pixels an
; update), shakes, wraps round a world of any width, and turns world
; positions into screen positions (every actor's sprite with
; cam_sprites).
;
;       ld hl,world_cam         ; struct cam_def: the world, the view,
;       call cam_init           ; the dead zone, the look-ahead
;       ld de,(ship_x)
;       ld bc,(ship_y)
;       call cam_jump           ; straight there
;   main: ...
;       ld de,(ship_x)          ; the target, and where it faces:
;       ld bc,(ship_y)          ; A < 0 left, > 0 right, 0 ahead stays
;       ld a,(ship_dir)
;       call cam_follow         ; cam_x, cam_y; shaken: cam_ox, cam_oy
;       ld hl,(cam_ox)          ; what is drawn: the scroll layers ...
;       ld de,(cam_oy)
;       call scl_move
;       call act_update
;       call cam_sprites        ; ... and the actors' sprites
;
; Coordinates. The world is world_w x world_h pixels (world_w 0: no
; wrap; world_h 0: no limit); cam_x, cam_y is the world point at the
; view's top-left; the view is view_w x view_h pixels at view_x, view_y
; on the screen. With a wrapping world cam_x stays in 0 .. world_w - 1
; and a position's screen x is taken the short way round (cam_sx), so
; things just past the seam show on both sides of it. The dead zone is
; in view pixels: x dz_l .. dz_r, y dz_t .. dz_b. Vertically the camera
; stays inside the world (0 .. world_h - view_h) when world_h is set.
;
;@ module camera uses core util sprite_frames actor
;@ reserve CAM_VARS 32 fast
; =====================================================================

;@ struct cam_def 14
;@   field world_w:u16 @0
;@   field world_h:u16 @2
;@   field view_x:u8 @4
;@   field view_y:u8 @5
;@   field view_w:u8 @6
;@   field view_h:u8 @7
;@   field dz_l:u8 @8
;@   field dz_r:u8 @9
;@   field dz_t:u8 @10
;@   field dz_b:u8 @11
;@   field look:u8 @12
;@   field look_rate:u8 @13
;@ var cam_x:i16
;@ var cam_y:i16
;@ var cam_ox:i16
;@ var cam_oy:i16
;@ var cam_look_now:i16
;@ var cam_shaking:u8
cam_ww      equ CAM_VARS+0      ; the definition (cam_def) ...
cam_wh      equ CAM_VARS+2
cam_vx      equ CAM_VARS+4
cam_vy      equ CAM_VARS+5
cam_vw      equ CAM_VARS+6
cam_vh      equ CAM_VARS+7
cam_dzl     equ CAM_VARS+8
cam_dzr     equ CAM_VARS+9
cam_dzt     equ CAM_VARS+10
cam_dzb     equ CAM_VARS+11
cam_look    equ CAM_VARS+12
cam_rate    equ CAM_VARS+13
cam_x       equ CAM_VARS+14     ; word: the view's top-left in the world
cam_y       equ CAM_VARS+16
cam_ox      equ CAM_VARS+18     ; word: the same, shaken (what is drawn)
cam_oy      equ CAM_VARS+20
cam_look_now equ CAM_VARS+22    ; word: the look-ahead now (pixels, i16)
cam_shaking equ CAM_VARS+24     ; frames of shake left
cam_amp     equ CAM_VARS+25     ; its size (pixels)

; ---------------------------------------------------------------------
; cam_init: the world and view from HL (struct cam_def, copied); the
; camera at 0, 0, no look-ahead, no shake.
;@ cam_init(HL=def:ptr<const cam_def>)
;@   clobbers AF BC DE HL
;@   cost 545
; ---------------------------------------------------------------------
cam_init:
        ld de,CAM_VARS
        ld bc,14
        ldir
        ld hl,CAM_VARS+14
        ld bc,12
        xor a
        jp memset

; ---------------------------------------------------------------------
; cam_jump: the camera straight to the target x, y (world): the target
; in the middle of the dead zone, no look-ahead, no shake.
;@ cam_jump(DE=x:i16, BC=y:i16)
;@   clobbers AF BC DE HL
;@   cost 300..1200
;@   stack 6
; ---------------------------------------------------------------------
cam_jump:
        ld hl,0
        ld (cam_look_now),hl
        xor a
        ld (cam_shaking),a
        push bc
        ld a,(cam_dzl)          ; x - (dz_l + dz_r) / 2
        ld hl,cam_dzr
        add a,(hl)
        rra
        ld c,a
        ld b,0
        ex de,hl
        or a
        sbc hl,bc
        call cam2_wrap
        ld (cam_x),hl
        pop hl
        ld a,(cam_dzt)          ; y - (dz_t + dz_b) / 2
        ld bc,(cam_dzb-1)       ; (B = dz_b)
        add a,b
        rra
        ld c,a
        ld b,0
        or a
        sbc hl,bc
        call cam2_clamp
        ld (cam_y),hl
        jp cam2_shake

; ---------------------------------------------------------------------
; cam_follow: one update of the camera after the target x, y (world)
; facing A (< 0 left, > 0 right, 0: the look-ahead stays): the
; look-ahead swings towards +-look by look_rate; the target plus the
; look-ahead kept in the dead zone; the camera inside the world; the
; shake (cam_ox, cam_oy: the camera to draw from).
;@ cam_follow(DE=x:i16, BC=y:i16, A=facing:i8)
;@   clobbers AF BC DE HL
;@   cost 1100..3100
;@   stack 6
; ---------------------------------------------------------------------
cam_follow:
        push bc
        push de
        ld hl,(cam_look_now)    ; the look-ahead's goal: +-look (facing 0:
        or a                    ; where it is)
        jr z,.g
        ld e,a
        ld a,(cam_look)
        ld l,a
        ld h,0
        bit 7,e
        jr z,.g
        xor a                   ; -look
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.g:     ld de,(cam_look_now)    ; swing: at most rate towards the goal
        or a
        sbc hl,de               ; HL = goal - now
        ld a,(cam_rate)
        ld c,a
        ld b,0
        bit 7,h
        jr nz,.n
        push hl                 ; up: min(goal - now, rate)
        or a
        sbc hl,bc
        pop hl
        jr c,.d
        ld h,b
        ld l,c
        jr .d
.n:     push hl                 ; down: max(goal - now, -rate)
        add hl,bc
        bit 7,h
        pop hl
        jr z,.d
        ld hl,0
        or a
        sbc hl,bc
.d:     add hl,de
        ld (cam_look_now),hl
        pop de                  ; x: the target's view x = x + look -
        add hl,de               ; cam_x (the short way round)
        ld de,(cam_x)
        or a
        sbc hl,de
        call cam2_near
        ld a,(cam_dzl)
        ld e,a
        ld a,(cam_dzr)
        ld d,a
        call cam2_dz            ; HL = how far out of the dead zone
        ld de,(cam_x)
        add hl,de
        call cam2_wrap
        ld (cam_x),hl
        pop hl                  ; y
        ld de,(cam_y)
        or a
        sbc hl,de
        ld a,(cam_dzt)
        ld e,a
        ld a,(cam_dzb)
        ld d,a
        call cam2_dz
        ld de,(cam_y)
        add hl,de
        call cam2_clamp
        ld (cam_y),hl
        jp cam2_shake

; ---------------------------------------------------------------------
; cam_shake: shake the view for A frames (updates), up to E pixels each
; way (cam_ox, cam_oy move; cam_x, cam_y do not).
;@ cam_shake(A=frames:u8, E=amplitude:u8)
;@   clobbers A
;@   cost 40
; ---------------------------------------------------------------------
cam_shake:
        ld (cam_shaking),a
        ld a,e
        ld (cam_amp),a
        ret

; ---------------------------------------------------------------------
; cam_sx: HL = the screen x of world x DE (the short way round a
; wrapping world; it may be off the screen either side).
;@ cam_sx(DE=x:i16) -> HL=sx:i16
;@   clobbers AF DE
;@   cost 110..320
;@   stack 4
; ---------------------------------------------------------------------
cam_sx:
        ex de,hl
        ld de,(cam_ox)
        or a
        sbc hl,de
        call cam2_near
        ld a,(cam_vx)
        ld e,a
        ld d,0
        add hl,de
        ret

; ---------------------------------------------------------------------
; cam_sy: HL = the screen y of world y BC.
;@ cam_sy(BC=y:i16) -> HL=sy:i16
;@   clobbers AF DE
;@   cost 92
; ---------------------------------------------------------------------
cam_sy:
        ld h,b
        ld l,c
        ld de,(cam_oy)
        or a
        sbc hl,de
        ld a,(cam_vy)
        ld e,a
        ld d,0
        add hl,de
        ret

; ---------------------------------------------------------------------
; cam_sprites: every live actor's sprite (slot ACT_SLOT0 + the actor) at
; its screen position (cam_sx, cam_sy of its x, y): after act_update,
; whose spr_move took world positions as screen ones.
;@ cam_sprites()
;@   clobbers AF BC DE HL
;@   cost 480..540 + 640..800 per actor
;@   stack 10
; ---------------------------------------------------------------------
cam_sprites:
        push ix
        ld ix,ACT_TAB
        ld b,ACT_MAX
        ld c,ACT_SLOT0
.a:     ld a,(ix+A_TYPE)
        or a
        jr z,.n
        push bc
        ld e,(ix+A_X)
        ld d,(ix+A_X+1)
        call cam_sx
        push hl
        ld c,(ix+A_Y)
        ld b,(ix+A_Y+1)
        call cam_sy
        pop de                  ; DE = x, HL = y
        pop bc                  ; C = the slot
        push bc
        ld a,c
        ld b,h
        ld c,l
        call spr_move
        pop bc
.n:     ld de,ACT_SIZE
        add ix,de
        inc c
        djnz .a
        pop ix
        ret

; cam2_near (internal): HL (a difference of world x) the short way round
; a wrapping world: into -world_w / 2 .. world_w / 2 - 1.
;@ cam2_near(HL=d:i16) -> HL=d:i16
;@   clobbers AF DE
;@   cost 60..200
;@   stack 2
;@   internal
cam2_near:
        ld de,(cam_ww)
        ld a,d
        or e
        ret z
        srl d                   ; DE = half
        rr e
        push hl                 ; d >= half: d - w
        or a
        sbc hl,de
        add hl,hl               ; (the sign of d - half: d < half?)
        pop hl
        jr c,.lo                ; (d - half < 0; an i16 overflow is not
.hi:    ld de,(cam_ww)          ; a case: worlds are under 32 K)
        or a
        sbc hl,de
        ret
.lo:    push hl                 ; d < -half: d + w
        add hl,de
        add hl,hl               ; the sign of d + half
        pop hl
        ret nc
        ld de,(cam_ww)
        add hl,de
        ret

; cam2_wrap (internal): HL (a world x) into 0 .. world_w - 1 (a
; wrapping world; at most one world out either way).
;@ cam2_wrap(HL=x:i16) -> HL=x:i16
;@   clobbers AF DE
;@   cost 50..110
;@   internal
cam2_wrap:
        ld de,(cam_ww)
        ld a,d
        or e
        ret z
        bit 7,h
        jr z,.p
        add hl,de
        ret
.p:     or a
        sbc hl,de
        ret nc
        add hl,de
        ret

; cam2_clamp (internal): HL (a camera y) into 0 .. world_h - view_h
; (world_h set).
;@ cam2_clamp(HL=y:i16) -> HL=y:i16
;@   clobbers AF DE
;@   cost 40..140
;@   stack 2
;@   internal
cam2_clamp:
        ld de,(cam_wh)
        ld a,d
        or e
        ret z
        bit 7,h
        jr z,.p
        ld hl,0
        ret
.p:     ld a,(cam_vh)
        push hl
        ex de,hl
        ld e,a
        ld d,0
        or a
        sbc hl,de               ; HL = the lowest top
        ex de,hl
        pop hl
        push hl
        or a
        sbc hl,de
        pop hl
        ret c
        ex de,hl
        ret

; cam2_dz (internal): HL = how far view position HL is outside E .. D
; (negative: before E; 0: inside).
;@ cam2_dz(HL=v:i16, E=lo:u8, D=hi:u8) -> HL=excess:i16
;@   clobbers AF DE
;@   cost 50..100
;@   internal
cam2_dz:
        ld a,h
        or a
        jp m,.lo
        jr nz,.hi
        ld a,l
        cp e
        jr c,.lo
        cp d
        jr z,.in
        jr nc,.hi
.in:    ld hl,0
        ret
.lo:    ld d,0
        or a
        sbc hl,de
        ret
.hi:    ld e,d
        ld d,0
        or a
        sbc hl,de
        ret

; cam2_shake (internal): cam_ox, cam_oy: the camera, shaken while
; cam_shaking (each up to cam_amp pixels either way, at random).
;@ cam2_shake()
;@   clobbers AF B DE HL
;@   cost 120..1900
;@   stack 6
;@   internal
cam2_shake:
        ld hl,(cam_x)
        ld (cam_ox),hl
        ld hl,(cam_y)
        ld (cam_oy),hl
        ld a,(cam_shaking)
        or a
        ret z
        dec a
        ld (cam_shaking),a
        call cam2_jig
        ld de,(cam_x)
        add hl,de
        call cam2_wrap
        ld (cam_ox),hl
        call cam2_jig
        ld de,(cam_y)
        add hl,de
        ld (cam_oy),hl
        ret

; cam2_jig (internal): HL = a random -amp .. amp.
;@ cam2_jig() -> HL=offset:i16
;@   clobbers AF B DE
;@   cost 280..760
;@   stack 4
;@   internal
cam2_jig:
        ld a,(cam_amp)
        add a,a
        inc a
        call rand_below
        ld hl,cam_amp
        sub (hl)
        ld l,a
        ld h,0
        ret nc
        dec h
        ret
