; =====================================================================
; Ferrite Game Kit - actors (act_): things that fly along paths given
; as data, in waves given as data, each drawn by an animated sprite slot
; (actor n by slot ACT_SLOT0 + n), with one game routine told of their
; events (spawned, path ended, home reached, path events).
;
;       ld hl,on_actor          ; the game's handler (act_fn)
;       call act_init
;       ld hl,wave1             ; a wave: actors spawned over time
;       call act_wave
;   main: ...
;       ld a,(elapsed)
;       call act_update         ; the wave, every actor's path, their
;       ...                     ; sprites moved (spr_move)
;
;   on_actor:                   ; HL = IX = the actor, its event field
;       ld a,(ix+A_EVENT)       ; says why (ACT_EV_*)
;       ...
;
; A path is a list of 4-byte steps (struct path_step: cmd, a, b, n):
;   PATH_VEL vx, vy, n    fly at vx, vy (1/16 pixel a frame, i8) n frames
;   PATH_TURN rate, 0, n  turn the velocity rate/256 radian a frame
;                         (+ clockwise on the screen), n frames
;   PATH_HOME speed, 0, n fly to the actor's home (home_x, home_y) at
;                         speed/16 pixels a frame on each axis; at most n
;                         frames (0: until there); then ACT_EV_HOME
;   PATH_AIM speed        point the velocity at act_target (8 directions)
;   PATH_WAIT 0, 0, n     stand still n frames
;   PATH_EVENT e          the handler is called with event e
;   PATH_GOTO k           go on k steps from this one (k < 0: back)
;   PATH_END              stop; the handler gets ACT_EV_END
; TURN rotates with the symplectic (semi-implicit) step, so circles
; close and loops come back to where they started.
; A wave is a list of 8-byte steps (struct wave_step): db delay (frames
; after the previous one; $FF ends the wave), db type, dw path, dw x, dw
; y. Each step spawns an actor of that type there on that path (its
; handler gets ACT_EV_SPAWN first: set its frames and home there); while
; all ACT_MAX actors are in use the step waits, a frame at a time.
;
;@ module actor uses core sprites sprite_frames
;@ config ACT_MAX 6
;@ config ACT_SLOT0 1
;@ reserve ACT_TAB 32*ACT_MAX fast
;@ reserve ACT_VARS 16 fast
; =====================================================================
        assert ACT_SLOT0 + ACT_MAX <= SPR_SLOTS

;@ struct actor 32
;@   field type:u8 @A_TYPE
;@   field state:u8 @A_STATE
;@   field x:i16.8 @A_XF
;@   field y:i16.8 @A_YF
;@   field vx:i16 @A_VX
;@   field vy:i16 @A_VY
;@   field path:ptr<const path_step> @A_PATH readonly by act_path
;@   field time:u8 @A_TIME readonly by act_update
;@   field cmd:u8 @A_CMD readonly by act_update
;@   field event:u8 @A_EVENT readonly by act_update
;@   field home_x:i16 @A_HOMEX
;@   field home_y:i16 @A_HOMEY
;@   field hp:u8 @A_HP
;@   field user:u8[8] @A_USER
;@ struct path_step 4
;@   field cmd:u8 @0
;@   field a:i8 @1
;@   field b:i8 @2
;@   field n:u8 @3
;@ struct wave_step 8
;@   field delay:u8 @0
;@   field type:u8 @1
;@   field path:ptr<const path_step> @2
;@   field x:i16 @4
;@   field y:i16 @6
;@ callback act_fn(HL=actor:ptr<actor>)
;@   clobbers all
;@ var act:actor[ACT_MAX]
;@ var act_target_x:i16
;@ var act_target_y:i16
;@ var act_wave_at:ptr<const wave_step>
;@ const ACT_SIZE
;@ const PATH_END
;@ const PATH_VEL
;@ const PATH_TURN
;@ const PATH_HOME
;@ const PATH_AIM
;@ const PATH_WAIT
;@ const PATH_EVENT
;@ const PATH_GOTO
;@ const ACT_EV_SPAWN
;@ const ACT_EV_END
;@ const ACT_EV_HOME
;@ const WAVE_END
act         equ ACT_TAB
ACT_SIZE    equ 32
A_TYPE      equ 0               ; 0: free
A_STATE     equ 1               ; the game's
A_XF        equ 2               ; x: fraction (1/256), pixels (i16)
A_X         equ 3
A_YF        equ 5               ; y: fraction, lines (i16)
A_Y         equ 6
A_VX        equ 8               ; word: 1/256 pixel a frame
A_VY        equ 10
A_PATH      equ 12              ; word: the next path step
A_TIME      equ 14              ; frames left of the step running
A_CMD       equ 15              ; the step running
A_ARG       equ 16              ; its argument (turn rate, home speed)
A_EVENT     equ 17              ; why the handler is called
A_HOMEX     equ 18              ; word
A_HOMEY     equ 20              ; word
A_HP        equ 23              ; the game's
A_USER      equ 24              ; 8 bytes for the game
PATH_END    equ 0
PATH_VEL    equ 1
PATH_TURN   equ 2
PATH_HOME   equ 3
PATH_AIM    equ 4
PATH_WAIT   equ 5
PATH_EVENT  equ 6
PATH_GOTO   equ 7
ACT_EV_SPAWN equ 1
ACT_EV_END  equ 2
ACT_EV_HOME equ 3
WAVE_END    equ $FF
act_wave_at equ ACT_VARS+0      ; word: the wave's next step (0: none)
act_wave_t  equ ACT_VARS+2      ; frames to it
act_target_x equ ACT_VARS+3     ; word: where PATH_AIM aims (the player)
act_target_y equ ACT_VARS+5
act2_t      equ ACT_VARS+7      ; scratch (4)
act2_fn     equ ACT_VARS+11     ; 3: JP the handler (or RET)

; ---------------------------------------------------------------------
; act_init: no actors, no wave; handler is told of every event
; (callback act_fn: HL = IX = the actor, its event field says what).
;@ act_init(HL=handler:fn<act_fn>)
;@   clobbers AF BC DE HL
;@   stack 2
; ---------------------------------------------------------------------
act_init:
        ld (act2_fn+1),hl
        ld a,$C3                ; JP
        ld (act2_fn),a
        ld hl,ACT_TAB
        ld bc,32*ACT_MAX
        xor a
        call memset
        ld hl,0
        ld (act_wave_at),hl
        ret

; ---------------------------------------------------------------------
; act_wave: start a wave (its first actor comes after its first delay).
;@ act_wave(HL=wave:ptr<const wave_step>)
;@   clobbers A
;@   cost 46
; ---------------------------------------------------------------------
act_wave:
        ld (act_wave_at),hl
        ld a,(hl)
        ld (act_wave_t),a
        ret

; ---------------------------------------------------------------------
; act_spawn: a new actor of type (1-255) at x, y, standing still with no
; path (act_path gives one); its sprite slot is ACT_SLOT0 + the actor.
; Returns the actor ($FF: all ACT_MAX in use). The handler is not told.
;@ act_spawn(A=kind:u8, DE=x:i16, BC=y:i16) -> A=actor:u8
;@   clobbers F DE HL AF'
;@   stack 4
; ---------------------------------------------------------------------
act_spawn:
        push af
        ld hl,ACT_TAB
        ld a,ACT_MAX
.f:     ex af,af'
        ld a,(hl)
        or a
        jr z,.free
        ld a,l
        add a,ACT_SIZE
        ld l,a
        jr nc,.n
        inc h
.n:     ex af,af'
        dec a
        jr nz,.f
        pop af
        ld a,$FF
        ret
.free:  pop af
        push hl
        push bc
        ld (hl),a               ; type
        inc hl
        ld b,ACT_SIZE-1
        xor a
.z:     ld (hl),a               ; the rest 0
        inc hl
        djnz .z
        pop bc
        pop hl
        push hl
        inc hl
        inc hl
        inc hl
        ld (hl),e               ; x
        inc hl
        ld (hl),d
        inc hl
        inc hl
        ld (hl),c               ; y
        inc hl
        ld (hl),b
        ld a,A_CMD-A_Y-1
        add a,l
        ld l,a
        jr nc,.c
        inc h
.c:     ld (hl),PATH_END        ; no path
        pop hl
        ld de,ACT_TAB           ; the actor: (HL - ACT_TAB) / 32
        or a
        sbc hl,de
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,h
        ret

; ---------------------------------------------------------------------
; act_path: actor follows this path from its first step now.
;@ act_path(A=actor:u8, DE=path:ptr<const path_step>)
;@   clobbers AF HL
;@   stack 2
;@   cost 180
; ---------------------------------------------------------------------
act_path:
        call act2_ptr
        ld a,l
        add a,A_PATH
        ld l,a
        jr nc,.n
        inc h
.n:     ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld (hl),0               ; A_TIME: the first step now
        inc hl
        ld (hl),PATH_VEL        ; A_CMD: (not the end)
        ret

; act2_ptr (internal): HL = actor A's record.
;@ act2_ptr(A=actor:u8) -> HL=actor_ptr:ptr<actor>
;@   clobbers AF
;@   cost 74
;@   pure
;@   internal
act2_ptr:
        rrca
        rrca
        rrca
        ld l,a
        and $1F
        ld h,a
        ld a,l
        and $E0
        add a,ACT_TAB&255
        ld l,a
        ld a,h
        adc a,ACT_TAB/256
        ld h,a
        ret

; ---------------------------------------------------------------------
; act_kill: actor is free again and its sprite hidden.
;@ act_kill(A=actor:u8)
;@   clobbers AF HL
;@   stack 4
;@   cost 177
; ---------------------------------------------------------------------
act_kill:
        push af
        call act2_ptr
        ld (hl),0
        pop af
        add a,ACT_SLOT0
        rrca
        rrca
        rrca
        ld l,a
        ld h,SPR_TAB/256
        res 0,(hl)
        ret

; ---------------------------------------------------------------------
; act_update: the wave and every actor go on by elapsed frames (each
; frame a path step: what is due, then the move), then every live
; actor's sprite goes to its x, y.
;@ act_update(A=elapsed:u8)
;@   clobbers AF AF' BC DE HL IX IY alt
;@   stack 14+
;@   requires act_init called
; ---------------------------------------------------------------------
act_update:
        or a
        ret z
        ld b,a
.f:     push bc
        call act2_wave
        ld ix,ACT_TAB
        ld b,ACT_MAX
.a:     push bc
        ld a,(ix+A_TYPE)
        or a
        call nz,act2_step
        ld de,ACT_SIZE
        add ix,de
        pop bc
        djnz .a
        pop bc
        djnz .f
        ld ix,ACT_TAB           ; the sprites
        ld b,ACT_MAX
        ld c,ACT_SLOT0
.s:     ld a,(ix+A_TYPE)
        or a
        jr z,.ns
        push bc
        ld e,(ix+A_X)
        ld d,(ix+A_X+1)
        ld a,c
        ld c,(ix+A_Y)
        ld b,(ix+A_Y+1)
        call spr_move
        pop bc
.ns:    ld de,ACT_SIZE
        add ix,de
        inc c
        djnz .s
        ret

; act2_wave (internal): one frame of the wave: spawn what is due.
;@ act2_wave()
;@   clobbers AF AF' BC DE HL IX IY alt
;@   stack 10+
;@   internal
act2_wave:
        ld hl,(act_wave_at)
        ld a,h
        or l
        ret z
        ld a,(act_wave_t)
        or a
        jr z,.due
        dec a
        ld (act_wave_t),a
        ret nz
.due:   ld a,(hl)               ; the step's delay: $FF ends
        inc a
        jr z,.end
        push hl                 ; the step (again next frame if it waits)
        inc hl
        ld a,(hl)               ; type
        inc hl
        ld e,(hl)               ; path
        inc hl
        ld d,(hl)
        inc hl
        push de
        ld e,(hl)               ; x
        inc hl
        ld d,(hl)
        inc hl
        ld c,(hl)               ; y
        inc hl
        ld b,(hl)
        inc hl
        ld (act_wave_at),hl
        call act_spawn
        pop de                  ; the path
        cp $FF
        jr z,.full
        pop bc
        push af
        call act_path
        pop af
        call act2_ptr
        push hl
        pop ix
        ld a,ACT_EV_SPAWN
        call act2_tell
.next:  ld hl,(act_wave_at)     ; the next step: its delay
        ld a,(hl)
        cp $FF
        jr z,.end
        ld (act_wave_t),a
        or a
        jr z,.due
        ret
.end:   ld hl,0
        ld (act_wave_at),hl
        ret
.full:  pop hl                  ; no actor free: the step waits a frame
        ld (act_wave_at),hl
        ld a,1
        ld (act_wave_t),a
        ret

; act2_tell (internal): the handler gets event A for actor IX (kept).
;@ act2_tell(IX=actor_ptr:ptr<actor>, A=event:u8)
;@   clobbers AF AF' BC DE HL IY alt
;@   stack 4+
;@   internal
;@ patch act2_tell.call -> act_fn
act2_tell:
        ld (ix+A_EVENT),a
        push ix
        push ix
        pop hl
.call:  call act2_fn
        pop ix
        ret

; ---------------------------------------------------------------------
; act2_step (internal): one frame of actor IX's path: the steps due,
; then the frame's turn or homing, then the move.
;@ act2_step(IX=actor_ptr:ptr<actor>)
;@   clobbers AF AF' BC DE HL IY alt
;@   stack 8+
;@   internal
; ---------------------------------------------------------------------
act2_step:
        ld a,(ix+A_CMD)
        or a
        ret z                   ; PATH_END: stays
        ld a,(ix+A_TIME)
        or a
        jr nz,.run
        ld b,8                  ; at most 8 steps without a frame's work
.fetch: push bc
        call act2_next
        pop bc
        ld a,(ix+A_TYPE)
        or a
        ret z                   ; killed by the handler
        ld a,(ix+A_CMD)
        or a
        ret z                   ; the end
        ld a,(ix+A_TIME)
        or a
        jr nz,.run
        djnz .fetch
        ret
.run:   ld a,(ix+A_CMD)
        cp PATH_TURN
        call z,act2_turn
        ld a,(ix+A_CMD)
        cp PATH_HOME
        jp z,act2_home
        call act2_move
        dec (ix+A_TIME)
        ret

; act2_next (internal): start actor IX's next path step (A_TIME = its
; frames; 0 for the immediate ones).
;@ act2_next(IX=actor_ptr:ptr<actor>)
;@   clobbers AF AF' BC DE HL IY alt
;@   stack 4+
;@   internal
act2_next:
        ld l,(ix+A_PATH)
        ld h,(ix+A_PATH+1)
        ld a,(hl)               ; cmd, a, b, n
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld c,(hl)
        inc hl
        ld (ix+A_PATH),l
        ld (ix+A_PATH+1),h
        ld (ix+A_CMD),a
        ld (ix+A_TIME),c
        ld (ix+A_ARG),e
        or a
        jr z,.end
        dec a
        jr z,.vel
        dec a
        ret z                   ; TURN: rate in A_ARG
        dec a
        jr z,.home              ; HOME: speed in A_ARG
        dec a
        jr z,.aim
        dec a
        jr z,.wait
        ld (ix+A_TIME),0        ; EVENT and GOTO take no time
        dec a
        jr z,.event
        ld a,e                  ; GOTO k: path = this step + 4 k
        add a,a
        add a,a
        add a,-4
        ld e,a
        rla
        sbc a,a
        ld d,a
        add hl,de
        ld (ix+A_PATH),l
        ld (ix+A_PATH+1),h
        ret
.event: ld a,e
        jp act2_tell
.home:  or c
        ret nz
        ld (ix+A_TIME),255      ; n = 0: until there (255 frames at most)
        ret
.end:   ld hl,0
        ld (ix+A_VX),l
        ld (ix+A_VX+1),h
        ld (ix+A_VY),l
        ld (ix+A_VY+1),h
        ld a,ACT_EV_END
        jp act2_tell
.wait:  ld de,0
.vel:   ld a,e                  ; vx, vy = a x 16, b x 16
        call act2_x16
        ld (ix+A_VX),l
        ld (ix+A_VX+1),h
        ld a,d
        call act2_x16
        ld (ix+A_VY),l
        ld (ix+A_VY+1),h
        ret
.aim:   ld (ix+A_TIME),0
        jp act2_aim

; act2_x16 (internal): HL = A (i8) x 16.
;@ act2_x16(A=v:i8) -> HL=v16:i16
;@   clobbers AF
;@   cost 70
;@   pure
;@   internal
act2_x16:
        ld l,a
        rla
        sbc a,a
        ld h,a
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ret

; act2_move (internal): actor IX moves by its velocity (one frame).
;@ act2_move(IX=actor_ptr:ptr<actor>)
;@   clobbers AF C DE HL
;@   cost 376
;@   internal
act2_move:
        ld e,(ix+A_VX)
        ld d,(ix+A_VX+1)
        ld a,d                  ; C = the velocity's sign, extended
        rla
        sbc a,a
        ld c,a
        ld l,(ix+A_XF)
        ld h,(ix+A_X)
        add hl,de
        ld (ix+A_XF),l
        ld (ix+A_X),h
        ld a,c                  ; the high byte: + the sign + the carry
        adc a,(ix+A_X+1)
        ld (ix+A_X+1),a
        ld e,(ix+A_VY)
        ld d,(ix+A_VY+1)
        ld a,d
        rla
        sbc a,a
        ld c,a
        ld l,(ix+A_YF)
        ld h,(ix+A_Y)
        add hl,de
        ld (ix+A_YF),l
        ld (ix+A_Y),h
        ld a,c
        adc a,(ix+A_Y+1)
        ld (ix+A_Y+1),a
        ret

; act2_turn (internal): actor IX's velocity turned by A_ARG / 256 radian
; (symplectic: vx -= vy k, then vy += vx k).
;@ act2_turn(IX=actor_ptr:ptr<actor>)
;@   clobbers AF C DE HL
;@   stack 4
;@   internal
act2_turn:
        ld l,(ix+A_VY)
        ld h,(ix+A_VY+1)
        ld a,(ix+A_ARG)
        call act2_mul
        ex de,hl
        ld l,(ix+A_VX)
        ld h,(ix+A_VX+1)
        or a
        sbc hl,de
        ld (ix+A_VX),l
        ld (ix+A_VX+1),h
        ld a,(ix+A_ARG)
        call act2_mul
        ld e,(ix+A_VY)
        ld d,(ix+A_VY+1)
        add hl,de
        ld (ix+A_VY),l
        ld (ix+A_VY+1),h
        ret

; act2_mul (internal): HL = HL x A / 256 (HL i16, A i8), the magnitude
; rounded to nearest (truncating would slow every turn by up to a step,
; and a full turn would not close).
;@ act2_mul(HL=v:i16, A=k:i8) -> HL=product:i16
;@   clobbers AF C DE
;@   stack 2
;@   cost 330..480
;@   internal
act2_mul:
        ld c,a
        xor h
        push af                 ; A bit 7: the result's sign
        bit 7,h
        jr z,.p1
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.p1:    ex de,hl                ; DE = |v|
        ld a,c
        bit 7,a
        jr z,.p2
        neg                     ; A = |k|
.p2:    ld hl,0                 ; A:HL = |k| x |v|, a bit of k a step
        ld c,l                  ; (unrolled)
        add hl,hl
        rla
        jr nc,.m0
        add hl,de
        adc a,c
.m0:
        add hl,hl
        rla
        jr nc,.m1
        add hl,de
        adc a,c
.m1:
        add hl,hl
        rla
        jr nc,.m2
        add hl,de
        adc a,c
.m2:
        add hl,hl
        rla
        jr nc,.m3
        add hl,de
        adc a,c
.m3:
        add hl,hl
        rla
        jr nc,.m4
        add hl,de
        adc a,c
.m4:
        add hl,hl
        rla
        jr nc,.m5
        add hl,de
        adc a,c
.m5:
        add hl,hl
        rla
        jr nc,.m6
        add hl,de
        adc a,c
.m6:
        add hl,hl
        rla
        jr nc,.m7
        add hl,de
        adc a,c
.m7:
        sla l                   ; / 256, rounded (bit 7 of the low byte)
        ld l,h
        ld h,a
        jr nc,.p3
        inc hl
.p3:    pop af
        rla
        ret nc
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        ret

; act2_home (internal): one frame of PATH_HOME for actor IX: each axis
; moves speed / 16 pixels towards home (A_ARG = speed), or lands on it
; when that close; both there: A_TIME 0 and the handler gets ACT_EV_HOME.
;@ act2_home(IX=actor_ptr:ptr<actor>)
;@   clobbers AF AF' BC DE HL IY alt
;@   stack 4+
;@   internal
act2_home:
        ld a,(ix+A_ARG)         ; C = the reach in pixels (speed / 16, >= 1)
        rrca
        rrca
        rrca
        rrca
        and $0F
        jr nz,.r
        inc a
.r:     ld c,a
        ld b,0                  ; B = axes there
        ld l,(ix+A_HOMEX)
        ld h,(ix+A_HOMEX+1)
        ld e,(ix+A_X)
        ld d,(ix+A_X+1)
        call .axis
        ld (ix+A_VX),e
        ld (ix+A_VX+1),d
        jr nz,.y
        ld a,(ix+A_HOMEX)       ; there: on it
        ld (ix+A_X),a
        ld a,(ix+A_HOMEX+1)
        ld (ix+A_X+1),a
        ld (ix+A_XF),0
        inc b
.y:     ld l,(ix+A_HOMEY)
        ld h,(ix+A_HOMEY+1)
        ld e,(ix+A_Y)
        ld d,(ix+A_Y+1)
        call .axis
        ld (ix+A_VY),e
        ld (ix+A_VY+1),d
        jr nz,.go
        ld a,(ix+A_HOMEY)
        ld (ix+A_Y),a
        ld a,(ix+A_HOMEY+1)
        ld (ix+A_Y+1),a
        ld (ix+A_YF),0
        inc b
.go:    push bc
        call act2_move
        pop bc
        ld a,b
        cp 2
        jr z,.home
        dec (ix+A_TIME)
        ret
.home:  ld (ix+A_TIME),0
        ld a,ACT_EV_HOME
        jp act2_tell
; .axis: HL = home, DE = position: Z if within C pixels (DE = 0), else
; DE = the velocity towards home (speed x 16).
.axis:  or a
        sbc hl,de               ; d = home - position
        bit 7,h
        jr nz,.neg
        ld a,h
        or a
        jr nz,.pos
        ld a,c
        cp l
        jr nc,.near             ; d <= reach
.pos:   ld a,(ix+A_ARG)
        call .v16
        or 1                    ; NZ
        ret
.neg:   ld a,h
        inc a
        jr nz,.negf
        xor a
        sub l                   ; -d
        jr z,.negf              ; (-256)
        cp c
        jr z,.near
        jr c,.near
.negf:  ld a,(ix+A_ARG)
        neg
        call .v16
        or 1
        ret
.near:  ld de,0
        xor a                   ; Z
        ret
.v16:   ld e,a                  ; DE = A (i8) x 16
        rla
        sbc a,a
        ld d,a
        ex de,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ex de,hl
        ret

; act2_aim (internal): actor IX's velocity points at act_target (8
; directions) at speed A_ARG / 16 pixels a frame.
;@ act2_aim(IX=actor_ptr:ptr<actor>)
;@   clobbers AF BC DE HL
;@   stack 4
;@   internal
act2_aim:
        ld hl,(act_target_x)    ; dx
        ld e,(ix+A_X)
        ld d,(ix+A_X+1)
        or a
        sbc hl,de
        push hl
        ld hl,(act_target_y)    ; dy
        ld e,(ix+A_Y)
        ld d,(ix+A_Y+1)
        or a
        sbc hl,de
        ex de,hl                ; DE = dy
        pop hl                  ; HL = dx
        ld a,d                  ; B bit 7: dx < 0, bit 6: dy < 0
        rrca
        and $40
        ld b,a
        ld a,h
        and $80
        or b
        ld b,a
        call .abs
        push hl                 ; |dx|
        ex de,hl
        call .abs
        ex de,hl                ; DE = |dy|
        pop hl
        ld c,0                  ; C bit 0: x moves, bit 1: y moves
        push hl
        add hl,hl               ; 2 |dx| < |dy|: no x
        or a
        sbc hl,de
        pop hl
        jr c,.ny
        set 0,c
.ny:    ex de,hl                ; 2 |dy| < |dx|: no y
        add hl,hl
        or a
        sbc hl,de
        jr c,.v
        set 1,c
.v:     ld a,(ix+A_ARG)         ; the speed: diagonal x 11/16
        ld e,a
        ld a,c
        cp 3
        ld a,e
        jr nz,.sp
        srl a
        ld e,a
        srl a
        srl a
        add a,e
        ld e,a
        srl a
        srl a
        srl a
        add a,e                 ; ~ speed x 0.69
.sp:    ld e,a
        ld hl,0                 ; vx
        bit 0,c
        jr z,.vx
        ld a,e
        bit 7,b
        jr z,.vx1
        neg
.vx1:   call act2_x16
.vx:    ld (ix+A_VX),l
        ld (ix+A_VX+1),h
        ld hl,0
        bit 1,c
        jr z,.vy
        ld a,e
        bit 6,b
        jr z,.vy1
        neg
.vy1:   call act2_x16
.vy:    ld (ix+A_VY),l
        ld (ix+A_VY+1),h
        ret
.abs:   bit 7,h                 ; HL = |HL|
        ret z
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        ret
