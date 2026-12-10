; =====================================================================
; Ferrite Game Kit - platform physics (pf_): a body (pf_body) that
; walks, jumps and falls through the map's tiles (map.asm: map_at):
; acceleration and deceleration, a variable jump (gravity is lighter
; while the button is held on the way up), coyote time (a jump is still
; allowed a few frames after walking off an edge), 45-degree slopes,
; ladders, one-way platforms, and moving platforms that carry what
; stands on them.
;
;       ld hl,world_phys        ; the map's physics (pf_params)
;       call pf_init
;   main:  (once per elapsed frame)
;       call pf_plats_move      ; the moving platforms
;       ld a,(in_now)           ; read_input's bits: IN_RIGHT .. IN_FIRE
;       ld ix,player            ; a pf_body
;       call pf_step            ; one frame
;       ... (ix+PF_FLAGS), (ix+PF_HIT): landed, hazards, ladders ...
;
; Units: pixels on the screen (x, y: the body's top left, signed: a body
; may leave by any side, map_at is empty there); fractions of 1/256 px;
; velocities in 1/256 px a frame (8.8). The same arithmetic is in
; zx-assets' map physics (jump arcs and reachability in the map studio):
; tests/tile_maps.rs runs both and compares them.
;
; One frame (pf_step):
;   1. riding a moving platform that moved: moved with it
;   2. ladders: UP with a ladder at the body's bottom row (centre), or
;      DOWN with one below the feet: climbing (centred on the ladder)
;   3. climbing: UP / DOWN move PFP_CLIMB px; leaving the top stands on
;      it, solid ground below stops it, jump lets go
;   4. walking: LEFT / RIGHT accelerate (PFP_ACCEL) to PFP_WALK, none
;      decelerates (PFP_DECEL); a new jump press on the ground or within
;      the coyote frames: vy = -PFP_JUMP; gravity PFP_GRAV, PFP_GHOLD
;      while rising with jump held; falling at most PFP_FALL
;   5. x moves; a solid tile at the leading edge stops it (rows top to
;      bottom; on the ground the bottom PF_STEP px are left to the floor,
;      so slopes run into level ground)
;   6. y moves; rising: a solid tile at the head stops it. Falling or
;      level: a slope under the centre decides alone (its surface, held
;      on when walking down it); otherwise the feet (1 px in from each
;      side) land on solid tiles and on one-way platforms they crossed
;      the top of, then on moving platforms
;   7. PF_HIT = the flags of the tiles under the centre line (head,
;      middle, feet): hazards, ladders, the game's own
;
;@ module plat uses core map
;@ config PF_PLATS 4
;@ reserve PF_VARS 32 fast
;@ reserve PF_PLAT 10*PF_PLATS fast
;@ struct pf_body 16
;@   field x:i16 @PF_X
;@   field y:i16 @PF_Y
;@   field vx:i16 @PF_VX
;@   field vy:i16 @PF_VY
;@   field flags:u8 @PF_FLAGS
;@   field coyote:u8 @PF_COYOTE
;@   field ride:u8 @PF_RIDE
;@   field w:u8 @PF_W
;@   field h:u8 @PF_H
;@   field hit:u8 @PF_HIT
;@ struct pf_params 12
;@   field grav:u8 @0
;@   field ghold:u8 @1
;@   field jump:u16 @2
;@   field fall:u16 @4
;@   field walk:u16 @6
;@   field accel:u8 @8
;@   field decel:u8 @9
;@   field coyote:u8 @10
;@   field climb:u8 @11
;@ struct pf_plat 10
;@   field x:u8 @0
;@   field y:u8 @1
;@   field w:u8 @2
;@   field dx:i8 @3
;@   field dy:i8 @4
;@   field lo:u8 @5
;@   field hi:u8 @6
;@   field rate:u8 @7
;@   field time:u8 @8
;@   field moved:u8 @9
;@ var pf_par:pf_params at PF_VARS
;@ var pf_nplat:u8
;@ var pf_plats:pf_plat[PF_PLATS] at PF_PLAT
; =====================================================================

        IFNDEF PF_PLATS
PF_PLATS    equ 4
        ENDIF

; The body (16 bytes; w <= 16, h <= 32; with slopes w <= 10):
PF_XF       equ 0               ; x fraction
PF_X        equ 1               ; x, pixels (word, signed)
PF_YF       equ 3
PF_Y        equ 4
PF_VX       equ 6               ; 8.8 px a frame (word, signed)
PF_VY       equ 8
PF_FLAGS    equ 10
PF_COYOTE   equ 11              ; frames a jump is still allowed
PF_RIDE     equ 12              ; moving platform + 1 stood on (0: none)
PF_W        equ 13
PF_H        equ 14
PF_HIT      equ 15              ; tile flags under the centre line
;@ const PF_GROUND 1 flag
;@ const PF_CLIMB 2 flag
;@ const PF_HELD 4 flag
;@ const PF_WALL 8 flag
;@ const PF_HEAD 16 flag
;@ const PF_JUMPED 32 flag
;@ const PF_LANDED 64 flag
;@ const PF_JUMP 16 flag
;@ const PF_STEP 4
PF_GROUND   equ 1               ; flags: standing (state)
PF_CLIMB    equ 2               ; on a ladder (state)
PF_HELD     equ 4               ; jump was held at the last step (state)
PF_WALL     equ 8               ; this step: ran into a wall
PF_HEAD     equ 16              ; this step: hit the ceiling
PF_JUMPED   equ 32              ; this step: jumped
PF_LANDED   equ 64              ; this step: landed
PF_JUMP     equ 16              ; input: jump (read_input's IN_FIRE)
PF_STEP     equ 4               ; px of floor the walls leave on the ground
PFI_DOWN    equ 4               ; input bits (read_input's IN_DOWN, IN_UP)
PFI_UP      equ 8

pf_par      equ PF_VARS+0       ; pf_params (12)
PFP_GRAV    equ 0
PFP_GHOLD   equ 1
PFP_JUMP    equ 2
PFP_FALL    equ 4
PFP_WALK    equ 6
PFP_ACCEL   equ 8
PFP_DECEL   equ 9
PFP_COYOTE  equ 10
PFP_CLIMB   equ 11
pf_nplat    equ PF_VARS+12
pf_in       equ PF_VARS+13      ; this step's input
pf_new      equ PF_VARS+14      ; jump pressed this step
pf_half     equ PF_VARS+15      ; w / 2
pf_bot      equ PF_VARS+16      ; pf_wall's last row
pf_ofy      equ PF_VARS+17      ; word: y + h before the move
pf_land     equ PF_VARS+19      ; 1: landed this step

PL_X        equ 0               ; moving platform (10 bytes)
PL_Y        equ 1               ; its top
PL_W        equ 2
PL_DX       equ 3               ; px a move (one of DX, DY is 0)
PL_DY       equ 4
PL_LO       equ 5               ; the range of x (DX) or y (DY)
PL_HI       equ 6
PL_RATE     equ 7               ; frames a move (1-255)
PL_TIME     equ 8               ; frames to the next move
PL_MOVED    equ 9               ; 1: moved at the last pf_plats_move

; ---------------------------------------------------------------------
; pf_init: HL = the physics (pf_params, 12 bytes): copied to pf_par. No
; moving platforms.
;@ pf_init(HL=params:ptr<pf_params>)
;@   clobbers AF BC DE HL
;@   cost 294
; ---------------------------------------------------------------------
pf_init:
        ld de,pf_par
        ld bc,12
        ldir
        xor a
        ld (pf_nplat),a
        ret

; ---------------------------------------------------------------------
; pf_plats_move: one frame of the moving platforms (pf_plats, pf_nplat of
; them): every PL_RATE frames each moves DX, DY px, turning back at the
; ends of its range; PL_MOVED says it moved (pf_step carries the bodies
; standing on it).
;@ pf_plats_move()
;@   clobbers AF B DE
;@   cost 60..80 + 200..330 per platform
;@   stack 2
; ---------------------------------------------------------------------
pf_plats_move:
        ld a,(pf_nplat)
        or a
        ret z
        push ix
        ld ix,PF_PLAT
        ld b,a
.p:     ld (ix+PL_MOVED),0
        dec (ix+PL_TIME)
        jr nz,.n
        ld a,(ix+PL_RATE)
        ld (ix+PL_TIME),a
        ld (ix+PL_MOVED),1
        ld a,(ix+PL_DX)
        or a
        jr z,.v
        add a,(ix+PL_X)
        cp (ix+PL_LO)
        jr c,.rx
        cp (ix+PL_HI)
        jr z,.x
        jr nc,.rx
.x:     ld (ix+PL_X),a
        jr .n
.rx:    ld a,(ix+PL_DX)         ; turn back
        neg
        ld (ix+PL_DX),a
        add a,(ix+PL_X)
        ld (ix+PL_X),a
        jr .n
.v:     ld a,(ix+PL_DY)
        add a,(ix+PL_Y)
        cp (ix+PL_LO)
        jr c,.ry
        cp (ix+PL_HI)
        jr z,.y
        jr nc,.ry
.y:     ld (ix+PL_Y),a
        jr .n
.ry:    ld a,(ix+PL_DY)
        neg
        ld (ix+PL_DY),a
        add a,(ix+PL_Y)
        ld (ix+PL_Y),a
.n:     ld de,10
        add ix,de
        djnz .p
        pop ix
        ret

; ---------------------------------------------------------------------
; pf_sense: A = the tile flags at the body's x + B, y + C (map_at).
;@ pf_sense(IX=body:ptr<pf_body>, B=dx:u8, C=dy:u8) -> A=flags:u8
;@   internal
;@   clobbers F DE HL
;@   cost 250..360
; ---------------------------------------------------------------------
pf_sense:
        ld l,(ix+PF_Y)
        ld h,(ix+PF_Y+1)
        ld e,c
        ld d,0
        add hl,de
        ex de,hl                ; DE = y + dy
        ld l,b
        ld h,0
        ld a,(ix+PF_X)
        add a,l
        ld l,a
        ld a,(ix+PF_X+1)
        adc a,h
        ld h,a                  ; HL = x + dx
        jp map_at

; pf_yh: HL = the body's y + h (the row below its feet). Keeps BC.
;@ pf_yh(IX=body:ptr<pf_body>) -> HL=feet:i16
;@   internal
;@   clobbers F DE
;@   cost 71
pf_yh:
        ld l,(ix+PF_Y)
        ld h,(ix+PF_Y+1)
        ld e,(ix+PF_H)
        ld d,0
        add hl,de
        ret

; pf_feet: put the body's feet (y + h) at HL: y = HL - h, fraction 0.
;@ pf_feet(IX=body:ptr<pf_body>, HL=feet:i16)
;@   internal
;@   clobbers AF DE HL
;@   cost 101
pf_feet:
        ld e,(ix+PF_H)
        ld d,0
        or a
        sbc hl,de
        ld (ix+PF_Y),l
        ld (ix+PF_Y+1),h
        ld (ix+PF_YF),0
        ret

; ---------------------------------------------------------------------
; pf_step: one frame of body IX with input A (read_input's bits: IN_RIGHT,
; IN_LEFT, IN_DOWN, IN_UP, and IN_FIRE = PF_JUMP). The flags tell what
; happened (PF_GROUND, PF_CLIMB; this step's PF_WALL, PF_HEAD, PF_JUMPED,
; PF_LANDED); PF_HIT the tiles touched. Call it once per elapsed frame.
;@ pf_step(IX=body:ptr<pf_body>, A=keys:u8)
;@   clobbers AF BC DE HL
;@   cost 1500..9800
;@   stack 10
;@   requires pf_init and map_init called, a room loaded
; ---------------------------------------------------------------------
pf_step:
        ld (pf_in),a
        ld c,a
        and PF_JUMP
        ld b,a                  ; B = jump now
        bit 2,(ix+PF_FLAGS)     ; PF_HELD: held before, so no new press
        jr z,.np
        ld b,0
.np:    ld a,b
        ld (pf_new),a
        ld a,(ix+PF_FLAGS)
        and PF_GROUND|PF_CLIMB  ; this step's events cleared
        bit 4,c
        jr z,.nh
        or PF_HELD
.nh:    ld (ix+PF_FLAGS),a
        xor a
        ld (pf_land),a
        ld a,(ix+PF_W)
        srl a
        ld (pf_half),a
        ; 1. carried by a moving platform
        ld a,(ix+PF_RIDE)
        or a
        call nz,pf_carry
        ; 2. ladders
        bit 1,(ix+PF_FLAGS)
        jr nz,.climb
        ld a,(pf_in)
        and PFI_UP
        jr z,.ldn
        ld a,(pf_half)
        ld b,a
        ld a,(ix+PF_H)
        dec a
        ld c,a
        call pf_sense
        and MAP_LADDER
        jr nz,.grab
.ldn:   ld a,(pf_in)
        and PFI_DOWN
        jp z,.walk
        ld a,(pf_half)
        ld b,a
        ld c,(ix+PF_H)
        call pf_sense
        and MAP_LADDER
        jp z,.walk
.grab:  ld a,(pf_half)          ; centred: x = (cx AND NOT 7) + 4 - w/2
        ld e,a
        ld d,0
        ld l,(ix+PF_X)
        ld h,(ix+PF_X+1)
        add hl,de
        ld a,l
        and $F8
        or 4
        ld l,a
        or a
        sbc hl,de
        ld (ix+PF_X),l
        ld (ix+PF_X+1),h
        xor a
        ld (ix+PF_XF),a
        ld (ix+PF_YF),a
        ld (ix+PF_VX),a
        ld (ix+PF_VX+1),a
        ld (ix+PF_VY),a
        ld (ix+PF_VY+1),a
        ld (ix+PF_RIDE),a
        ld a,(ix+PF_FLAGS)
        and 255-PF_GROUND
        or PF_CLIMB
        ld (ix+PF_FLAGS),a
        ; 3. climbing
.climb: ld a,(pf_new)
        or a
        jr z,.cl
        res 1,(ix+PF_FLAGS)     ; jump: let go
        jp .dojump
.cl:    ld a,(pf_in)
        and PFI_UP
        jr z,.cdn
        ld a,(pf_par+PFP_CLIMB) ; up
        ld e,a
        ld d,0
        ld l,(ix+PF_Y)
        ld h,(ix+PF_Y+1)
        or a
        sbc hl,de
        ld (ix+PF_Y),l
        ld (ix+PF_Y+1),h
        ld a,(pf_half)
        ld b,a
        ld a,(ix+PF_H)
        dec a
        ld c,a
        call pf_sense
        and MAP_LADDER
        jp nz,.hits
        call pf_yh              ; above its top: stand on it
        dec hl
        ld a,l
        or 7
        ld l,a
        inc hl
        call pf_feet
        ld a,(ix+PF_FLAGS)
        and 255-PF_CLIMB
        or PF_GROUND
        ld (ix+PF_FLAGS),a
        ld a,(pf_par+PFP_COYOTE)
        ld (ix+PF_COYOTE),a
        jp .hits
.cdn:   ld a,(pf_in)
        and PFI_DOWN
        jp z,.hits
        ld a,(pf_par+PFP_CLIMB) ; down
        ld e,a
        ld d,0
        ld l,(ix+PF_Y)
        ld h,(ix+PF_Y+1)
        add hl,de
        ld (ix+PF_Y),l
        ld (ix+PF_Y+1),h
        ld a,(pf_half)
        ld b,a
        ld a,(ix+PF_H)
        dec a
        ld c,a
        call pf_sense
        ld c,a
        and MAP_SOLID
        jr z,.cd2
        call pf_yh              ; solid ground: stand on it
        dec hl
        ld a,l
        and $F8
        ld l,a
        call pf_feet
        ld a,(ix+PF_FLAGS)
        and 255-PF_CLIMB
        or PF_GROUND
        ld (ix+PF_FLAGS),a
        ld a,(pf_par+PFP_COYOTE)
        ld (ix+PF_COYOTE),a
        jp .hits
.cd2:   ld a,c
        and MAP_LADDER
        jp nz,.hits
        res 1,(ix+PF_FLAGS)     ; below the ladder's foot: let go
        jp .hits
        ; 4. walking
.walk:  ld l,(ix+PF_VX)
        ld h,(ix+PF_VX+1)
        ld a,(pf_in)
        rrca                    ; IN_RIGHT
        jr nc,.nr
        ld a,(pf_par+PFP_ACCEL)
        ld e,a
        ld d,0
        add hl,de
        ld de,(pf_par+PFP_WALK)
        call pf_min
        jr .vx
.nr:    rrca                    ; IN_LEFT
        jr nc,.stop
        ld a,(pf_par+PFP_ACCEL)
        ld e,a
        ld d,0
        or a
        sbc hl,de
        ld de,(pf_par+PFP_WALK)
        call pf_neg
        call pf_max
        jr .vx
.stop:  ld a,(pf_par+PFP_DECEL)
        ld e,a
        ld d,0
        bit 7,h
        jr nz,.sl
        ld a,h
        or l
        jr z,.vx
        or a
        sbc hl,de               ; slowing down to the right
        jr nc,.vx
        ld hl,0
        jr .vx
.sl:    add hl,de               ; to the left
        jr nc,.vx
        ld hl,0
.vx:    ld (ix+PF_VX),l
        ld (ix+PF_VX+1),h
        ld a,(pf_new)           ; jump?
        or a
        jr z,.grav
        bit 0,(ix+PF_FLAGS)
        jr nz,.dojump
        ld a,(ix+PF_COYOTE)
        or a
        jr z,.grav
.dojump:
        ld hl,(pf_par+PFP_JUMP)
        call pf_neg_hl
        ld (ix+PF_VY),l
        ld (ix+PF_VY+1),h
        xor a
        ld (ix+PF_COYOTE),a
        ld (ix+PF_RIDE),a
        ld a,(ix+PF_FLAGS)
        and 255-PF_GROUND
        or PF_JUMPED
        ld (ix+PF_FLAGS),a
.grav:  ld l,(ix+PF_VY)
        ld h,(ix+PF_VY+1)
        ld a,(pf_par+PFP_GRAV)
        bit 7,h
        jr z,.g
        ld a,(pf_in)
        and PF_JUMP
        ld a,(pf_par+PFP_GRAV)
        jr z,.g
        ld a,(pf_par+PFP_GHOLD) ; rising, jump held: lighter
.g:     ld e,a
        ld d,0
        add hl,de
        ld de,(pf_par+PFP_FALL)
        call pf_min
        ld (ix+PF_VY),l
        ld (ix+PF_VY+1),h
        ; 5. x
        ld a,(ix+PF_VX+1)
        rla
        sbc a,a
        ld e,a                  ; vx's sign
        ld a,(ix+PF_XF)
        add a,(ix+PF_VX)
        ld (ix+PF_XF),a
        ld a,(ix+PF_X)
        adc a,(ix+PF_VX+1)
        ld (ix+PF_X),a
        ld a,(ix+PF_X+1)
        adc a,e
        ld (ix+PF_X+1),a
        ld a,(ix+PF_VX+1)
        or a
        jp m,.wl
        or (ix+PF_VX)
        jr z,.ymove
        ld b,(ix+PF_W)          ; moving right: the right edge
        dec b
        call pf_wall
        jr z,.ymove
        ld l,(ix+PF_X)          ; x = ((x + w - 1) AND NOT 7) - w
        ld h,(ix+PF_X+1)
        ld e,(ix+PF_W)
        ld d,0
        add hl,de
        dec hl
        ld a,l
        and $F8
        ld l,a
        or a
        sbc hl,de
        jr .wset
.wl:    ld b,0                  ; moving left: the left edge
        call pf_wall
        jr z,.ymove
        ld l,(ix+PF_X)          ; x = (x OR 7) + 1
        ld h,(ix+PF_X+1)
        ld a,l
        or 7
        ld l,a
        inc hl
.wset:  ld (ix+PF_X),l
        ld (ix+PF_X+1),h
        xor a
        ld (ix+PF_XF),a
        ld (ix+PF_VX),a
        ld (ix+PF_VX+1),a
        set 3,(ix+PF_FLAGS)     ; PF_WALL
        ; 6. y
.ymove: call pf_yh
        ld (pf_ofy),hl
        ld a,(ix+PF_VY+1)
        rla
        sbc a,a
        ld e,a
        ld a,(ix+PF_YF)
        add a,(ix+PF_VY)
        ld (ix+PF_YF),a
        ld a,(ix+PF_Y)
        adc a,(ix+PF_VY+1)
        ld (ix+PF_Y),a
        ld a,(ix+PF_Y+1)
        adc a,e
        ld (ix+PF_Y+1),a
        bit 7,(ix+PF_VY+1)
        jr z,.fall
        ld b,1                  ; rising: the head
        ld c,0
        call pf_sense
        ld d,a
        ld a,(ix+PF_W)
        sub 2
        ld b,a
        ld c,0
        push de
        call pf_sense
        pop de
        or d
        and MAP_SOLID
        jp z,.air
        ld l,(ix+PF_Y)          ; y = (y OR 7) + 1
        ld h,(ix+PF_Y+1)
        ld a,l
        or 7
        ld l,a
        inc hl
        ld (ix+PF_Y),l
        ld (ix+PF_Y+1),h
        xor a
        ld (ix+PF_YF),a
        ld (ix+PF_VY),a
        ld (ix+PF_VY+1),a
        set 4,(ix+PF_FLAGS)     ; PF_HEAD
        jp .air
.fall:  ld (ix+PF_RIDE),0       ; (pf_onplat: still on it?)
        call pf_slope           ; a slope under the centre decides
        jr c,.after
        ld a,1                  ; the feet
        call pf_foot
        ld a,(ix+PF_W)
        sub 2
        call pf_foot
        ld a,(pf_land)
        or a
        jr nz,.after
        call pf_onplat          ; moving platforms
.after: ld a,(pf_land)
        or a
        jr z,.air
        bit 0,(ix+PF_FLAGS)
        jr nz,.gr
        set 6,(ix+PF_FLAGS)     ; PF_LANDED
.gr:    set 0,(ix+PF_FLAGS)
        xor a
        ld (ix+PF_VY),a
        ld (ix+PF_VY+1),a
        ld (ix+PF_YF),a
        ld a,(pf_par+PFP_COYOTE)
        ld (ix+PF_COYOTE),a
        jr .hits
.air:   ld a,(ix+PF_FLAGS)
        and 255-PF_GROUND
        ld (ix+PF_FLAGS),a
        ld (ix+PF_RIDE),0
        ld a,(ix+PF_COYOTE)
        or a
        jr z,.hits
        dec (ix+PF_COYOTE)
        ; 7. what it touches
.hits:  ld a,(pf_half)
        ld b,a
        ld c,0
        call pf_sense
        ld (ix+PF_HIT),a
        ld a,(ix+PF_H)
        srl a
        ld c,a
        call pf_sense
        or (ix+PF_HIT)
        ld (ix+PF_HIT),a
        ld a,(ix+PF_H)
        dec a
        ld c,a
        call pf_sense
        or (ix+PF_HIT)
        ld (ix+PF_HIT),a
        ret

; pf_min: HL = the smaller of HL and DE (signed, |values| < 16384).
;@ pf_min(HL=a:i16, DE=b:i16) -> HL=min:i16
;@   internal
;@   clobbers AF DE
;@   cost 50..60
;@   stack 2
pf_min:
        push hl
        or a
        sbc hl,de
        pop hl
        ret m
        ex de,hl
        ret

; pf_max: HL = the larger of HL and DE (signed, |values| < 16384).
;@ pf_max(HL=a:i16, DE=b:i16) -> HL=max:i16
;@   internal
;@   clobbers AF DE
;@   cost 50..60
;@   stack 2
pf_max:
        push hl
        or a
        sbc hl,de
        pop hl
        ret p
        ex de,hl
        ret

; pf_neg: DE = -DE.
;@ pf_neg(DE=v:i16) -> DE=neg:i16
;@   internal
;@   clobbers AF
;@   cost 34
pf_neg:
        xor a
        sub e
        ld e,a
        sbc a,a
        sub d
        ld d,a
        ret

; pf_neg_hl: HL = -HL.
;@ pf_neg_hl(HL=v:i16) -> HL=neg:i16
;@   internal
;@   clobbers AF
;@   cost 34
pf_neg_hl:
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        ret

; pf_carry: the body stands on moving platform A - 1: if it moved, the
; body moves with it.
;@ pf_carry(IX=body:ptr<pf_body>, A=ride:u8)
;@   internal
;@   clobbers AF DE HL
;@   cost 120..330
;@   stack 2
pf_carry:
        call pf_plat_at
        ld a,(hl)               ; PL_MOVED
        or a
        ret z
        ld de,PL_DX-PL_MOVED
        add hl,de
        ld a,(hl)               ; DX
        inc hl
        ld e,a
        rla
        sbc a,a
        ld d,a
        ld a,(hl)               ; DY
        ld l,(ix+PF_X)
        ld h,(ix+PF_X+1)
        add hl,de
        ld (ix+PF_X),l
        ld (ix+PF_X+1),h
        ld e,a
        rla
        sbc a,a
        ld d,a
        ld l,(ix+PF_Y)
        ld h,(ix+PF_Y+1)
        add hl,de
        ld (ix+PF_Y),l
        ld (ix+PF_Y+1),h
        ret

; pf_plat_at: HL = moving platform A - 1's PL_MOVED byte.
;@ pf_plat_at(A=ride:u8) -> HL=moved:ptr
;@   internal
;@   clobbers AF DE
;@   cost 90
pf_plat_at:
        dec a
        ld l,a
        add a,a
        add a,a
        add a,l
        add a,a                 ; * 10
        ld l,a
        ld h,0
        ld de,PF_PLAT+PL_MOVED
        add hl,de
        ret

; pf_wall: NZ if a solid tile is at the body's column x + B, rows y to
; y + h - 1 (less PF_STEP on the ground), every 8 px and the last.
;@ pf_wall(IX=body:ptr<pf_body>, B=dx:u8) -> NZ=hit:bool
;@   internal
;@   clobbers AF C DE HL
;@   stack 2
pf_wall:
        ld a,(ix+PF_H)
        dec a
        bit 0,(ix+PF_FLAGS)
        jr z,.s
        sub PF_STEP
.s:     ld (pf_bot),a
        ld c,0
.r:     call pf_sense
        and MAP_SOLID
        ret nz
        ld a,(pf_bot)
        cp c
        ret z                   ; the last row: no wall
        ld a,c
        add a,8
        ld c,a
        ld a,(pf_bot)
        cp c
        jr nc,.r
        ld c,a
        jr .r

; pf_slope: a slope under the body's centre, in its bottom row or the
; one below its feet: land on its surface if the feet are at or below it
; (or within PF_STEP above it on the ground, walking down). Carry: there
; was a slope (it decided: pf_land 1 if landed).
;@ pf_slope(IX=body:ptr<pf_body>) -> C=slope:bool
;@   internal
;@   clobbers AF BC DE HL
;@   cost 600..1400
;@   stack 2
pf_slope:
        ld a,(pf_half)
        ld b,a
        ld a,(ix+PF_H)
        dec a
        ld c,a
        call pf_sense           ; the bottom row
        and MAP_SLOPE_R|MAP_SLOPE_L
        jr nz,.in
        inc c
        call pf_sense           ; below the feet
        and MAP_SLOPE_R|MAP_SLOPE_L
        ret z                   ; (NC)
.in:    ld b,a                  ; the slope's kind
        ld a,(ix+PF_Y)          ; the cell's top: (y + C) AND NOT 7
        add a,c
        and $F8
        ld c,a
        ld a,(pf_half)          ; centre x AND 7
        add a,(ix+PF_X)
        and 7
        bit 4,b                 ; MAP_SLOPE_R: surface = top + 7 - lx
        jr z,.l
        cpl
        and 7
.l:     add a,c                 ; surface (low byte)
        ld c,a
        ld a,(ix+PF_Y)          ; (y + h) low byte against it
        add a,(ix+PF_H)
        sub c                   ; feet - surface
        jr z,.on
        jp p,.on                ; at or below: on it (|diff| < 128)
        bit 0,(ix+PF_FLAGS)     ; above: on the ground, within PF_STEP?
        jr z,.no
        cp 256-PF_STEP
        jr c,.no
.on:    ld l,a                  ; feet - surface: y -= it
        ld h,0
        bit 7,a
        jr z,.p
        dec h
.p:     ex de,hl
        ld l,(ix+PF_Y)
        ld h,(ix+PF_Y+1)
        or a
        sbc hl,de
        ld (ix+PF_Y),l
        ld (ix+PF_Y+1),h
        ld (ix+PF_YF),0
        ld a,1
        ld (pf_land),a
.no:    scf
        ret

; pf_foot: the foot at x + A: a solid tile in the body's bottom row it
; crossed the top of this step (or any on the ground: a step up), a
; one-way platform it crossed the top of, or either just below the feet
; with the feet on its top: landed (pf_land 1, feet on the top).
;@ pf_foot(IX=body:ptr<pf_body>, A=dx:u8)
;@   internal
;@   clobbers AF BC DE HL
;@   cost 600..1000
;@   stack 2
pf_foot:
        ld b,a
        ld a,(ix+PF_H)
        dec a
        ld c,a
        call pf_sense           ; the bottom row
        ld c,a
        and MAP_SOLID|MAP_PLATFORM
        jr z,.below
        call pf_yh              ; the cell's top: (y + h - 1) AND NOT 7
        dec hl
        ld a,l
        and $F8
        ld l,a
        bit 0,c                 ; solid on the ground: step up
        jr z,.cross
        bit 0,(ix+PF_FLAGS)
        jr nz,.land
.cross: ld de,(pf_ofy)          ; crossed: old feet <= top
        ex de,hl
        or a
        sbc hl,de
        ex de,hl
        jr z,.land
        jp p,.below             ; old feet > top: it was inside already
.land:  call pf_feet
        ld a,1
        ld (pf_land),a
        ret
.below: ld a,(ix+PF_Y)          ; on a tile top: (y + h) AND 7 = 0
        add a,(ix+PF_H)
        and 7
        ret nz
        ld c,(ix+PF_H)
        call pf_sense
        and MAP_SOLID|MAP_PLATFORM
        ret z
        ld a,1                  ; standing (no move)
        ld (pf_land),a
        ld (ix+PF_YF),0
        ret

; pf_onplat: land on a moving platform whose top the feet crossed or
; stand on (overlapping it), and ride it.
;@ pf_onplat(IX=body:ptr<pf_body>)
;@   internal
;@   clobbers AF BC DE HL
;@   cost 40..1200
;@   stack 8
pf_onplat:
        ld a,(pf_nplat)
        or a
        ret z
        ld b,a
        ld c,1                  ; ride number
        ld hl,PF_PLAT
.p:     push bc
        push hl
        ld e,(hl)               ; x < p.x + p.w ?
        ld d,0
        inc hl
        inc hl
        ld a,(hl)
        add a,e
        ld e,a
        jr nc,.a
        inc d
.a:     ld l,(ix+PF_X)
        ld h,(ix+PF_X+1)
        or a
        sbc hl,de
        jp p,.no
        pop hl                  ; x + w > p.x ?
        push hl
        ld e,(hl)
        ld d,0
        ld l,(ix+PF_X)
        ld h,(ix+PF_X+1)
        ld a,(ix+PF_W)
        add a,l
        ld l,a
        jr nc,.b
        inc h
.b:     or a
        sbc hl,de
        jr z,.no
        jp m,.no
        pop hl                  ; old feet <= p.y <= feet ?
        push hl
        inc hl
        ld e,(hl)
        ld d,0
        ld hl,(pf_ofy)
        or a
        sbc hl,de
        jr z,.c
        jp p,.no
.c:     push de
        call pf_yh
        pop de
        or a
        sbc hl,de
        jp m,.no
        ex de,hl                ; land on it
        call pf_feet
        ld a,1
        ld (pf_land),a
        pop hl
        pop bc
        ld (ix+PF_RIDE),c
        ret
.no:    pop hl
        ld de,10
        add hl,de
        pop bc
        inc c
        djnz .p
        ret
