; =====================================================================
; Glimmerwood: the creatures of the night, and the demo's autopilot.
;   Duskmoth  - flutters to the nearest lit lantern and snuffs it out;
;               harmless to Pip, who shoos it away by touching it.
;   Gloom     - drifts after Pip but cannot enter strong light.
;   Flitter   - a bat that ricochets off hedges and walls.
;   Thornspider - drops from the top when Pip passes below; flares
;               only scare it back up.
;   Wraith    - drifts through walls and light alike.
; =====================================================================
X_MIN   equ 8
X_MAX   equ 232
Y_MIN   equ 24
Y_MAX   equ 168

; enemy_spawn: start entity IX at its home position.
enemy_spawn:
        ld a,(ix+E_HX)
        ld (ix+E_X),a
        ld a,(ix+E_HY)
        ld (ix+E_Y),a
        xor a
        ld (ix+E_XF),a
        ld (ix+E_YF),a
        ld (ix+E_ST),a          ; ES_LIVE
        ld (ix+E_VX),a
        ld (ix+E_VY),a
        ld (ix+E_T),a
        ld (ix+E_TG),$FF
        call rand
        ld (ix+E_P),a
        ld (ix+E_A),a
        call ent_paint
        ld a,(ix+E_TYPE)
        cp ET_BAT
        ret nz
        ld a,(g_speed)
        add a,a
        add a,a
        add a,34                ; about 1.1 px/frame, faster each night
        ld (ix+E_VX),a
        ld (ix+E_VY),a
        call rand
        rrca
        jr nc,.v
        ld a,(ix+E_VX)
        neg
        ld (ix+E_VX),a
.v:     rrca
        ret nc
        ld a,(ix+E_VY)
        neg
        ld (ix+E_VY),a
        ret

; enemies_update: run every enemy's behaviour.
enemies_update:
        ld ix,ENT+ESIZE
        ld b,5
.e:     push bc
        ld a,(ix+E_TYPE)
        or a
        jr z,.n
        inc (ix+E_A)
        ld a,(ix+E_ST)
        cp ES_DYING
        jr z,.dying
        cp ES_DEAD
        jr z,.dead
        ld a,(ix+E_TYPE)
        dec a
        add a,a
        ld l,a
        ld h,0
        ld de,.jump
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ld de,.n
        push de
        jp (hl)
.dying: dec (ix+E_T)
        jr nz,.n
        ld (ix+E_ST),ES_DEAD
        ld a,(ix+E_TYPE)
        call respawn_delay
        ld (ix+E_T),a
        jr .n
.dead:  ld a,(g_state)
        cp ST_DAWN
        jr z,.n                 ; nothing comes back at dawn
        dec (ix+E_T)
        jr nz,.n
        call enemy_spawn
.n:     ld de,ESIZE
        add ix,de
        pop bc
        djnz .e
        ret
.jump:  dw moth_update,gloom_update,bat_update,spider_update,wraith_update

; respawn_delay: A = type -> A = frames.
respawn_delay:
        cp ET_MOTH
        ld a,150
        ret z
        ld a,240
        ret

; enemies_reset: after Pip dies, the dangerous ones go home.
enemies_reset:
        ld ix,ENT+ESIZE
        ld b,5
.e:     push bc
        ld a,(ix+E_TYPE)
        or a
        jr z,.n
        cp ET_MOTH
        jr z,.n
        cp ET_DEW
        jr z,.n
        call enemy_spawn
.n:     ld de,ESIZE
        add ix,de
        pop bc
        djnz .e
        ret

; enemies_vanish: dawn: the creatures of the night flee (vanish).
enemies_vanish:
        ld ix,ENT+ESIZE
        ld b,SPR_SLOTS-1
.e:     ld a,(ix+E_TYPE)
        or a
        jr z,.n
        ld (ix+E_ST),ES_DEAD
        ld (ix+E_T),255
.n:     ld de,ESIZE
        add ix,de
        djnz .e
        ret

; enemy_flared: the flare reached IX.
enemy_flared:
        ld a,(ix+E_TYPE)
        cp ET_SPIDER
        jr nz,.burst
        ld a,(ix+E_ST)
        cp ES_DROP
        ret c                   ; hanging: not bothered
        ld (ix+E_ST),ES_CLIMB
        ret
.burst: ld (ix+E_ST),ES_DYING
        ld (ix+E_T),16
        call ent_paint
        ld a,(ix+E_TYPE)
        dec a
        add a,a
        ld l,a
        ld h,0
        ld de,flare_points
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        call score_add
        ld hl,g_kills
        inc (hl)
        ld hl,sfx_pop
        ld a,7
        jp sfx_play
flare_points:
        dw $0150,$0200,$0100,$0000,$0300

; moth_shoo: Pip bumped moth IX: it flees.
moth_shoo:
        ld a,(ix+E_ST)
        cp ES_FLEE
        ret nc                  ; already fleeing (or dying)
        ld (ix+E_ST),ES_FLEE
        ld (ix+E_T),60
        ld a,(ix+E_X)
        ld hl,ENT+E_X
        cp (hl)
        ld a,56
        jr nc,.x
        neg
.x:     ld (ix+E_VX),a
        ld a,(ix+E_Y)
        ld hl,ENT+E_Y
        cp (hl)
        ld a,40
        jr nc,.y
        neg
.y:     ld (ix+E_VY),a
        ld de,$0010
        call score_add
        ld hl,sfx_chirp
        ld a,2
        jp sfx_play

; ---------------------------------------------------------------------
; Duskmoth
; ---------------------------------------------------------------------
moth_update:
        ld a,(ix+E_ST)
        cp ES_SNUFF
        jp z,.snuff
        cp ES_FLEE
        jp z,.flee
        ; seek: (re)choose a lantern every 32 frames or when it went out
        ld a,(ix+E_A)
        and 31
        jr z,.pick
        ld a,(ix+E_TG)
        cp $FF
        jr z,.pick
        call lant_iy
        ld a,(iy+L_TGT)
        or a
        jr nz,.go
.pick:  call nearest_lit        ; A = lantern or $FF
        ld (ix+E_TG),a
.go:    ld a,(ix+E_TG)
        cp $FF
        jr z,.pip
        call lant_iy
        call lamp_perch         ; B, C = where to sit
        jr .steer
.pip:   ld a,(ENT+E_X)          ; no light: circle Pip's glow
        ld b,a
        ld a,(ENT+E_Y)
        sub 20
        cp Y_MIN
        jr nc,.py
        ld a,Y_MIN
.py:    ld c,a
.steer: push bc
        ld a,(g_speed)
        add a,a
        add a,a
        add a,22
        ld e,a                  ; top speed
        ld d,2                  ; acceleration
        call steer
        ; flutter
        ld a,(ix+E_P)
        add a,3
        ld (ix+E_P),a
        rrca
        rrca
        and 31
        ld hl,sine32
        add a,l
        ld l,a
        jr nc,.s
        inc h
.s:     ld a,(hl)
        add a,(ix+E_VY)
        ld (ix+E_VY),a
        call move_ent
        pop bc
        ld a,(ix+E_TG)
        cp $FF
        ret z
        ; arrived?
        ld a,(ix+E_X)
        sub b
        jr nc,.ax
        neg
.ax:    cp 5
        ret nc
        ld a,(ix+E_Y)
        sub c
        jr nc,.ay
        neg
.ay:    cp 5
        ret nc
        ld (ix+E_ST),ES_SNUFF
        ld (ix+E_X),b
        ld (ix+E_Y),c
        xor a
        ld (ix+E_VX),a
        ld (ix+E_VY),a
        ret
.snuff: ld a,(ix+E_TG)
        call lant_iy
        ld a,(iy+L_TGT)
        or a
        jr nz,.on
        ld (ix+E_ST),ES_LIVE    ; it is out: find another
        ret
.on:    ld a,(g_speed)          ; snuffing takes 4 s a step on the
        inc a                   ; first night, less later
        add a,(iy+L_SNUFF)
        ld (iy+L_SNUFF),a
        cp 200
        jr c,.bob
        ld (iy+L_SNUFF),0
        dec (iy+L_TGT)
        ld (iy+L_STEP),1
        ld hl,sfx_dim
        ld a,2
        call sfx_play
.bob:   ret
.flee:  call move_ent_bounce
        dec (ix+E_T)
        ret nz
        ld (ix+E_ST),ES_LIVE
        xor a
        ld (ix+E_VX),a
        ld (ix+E_VY),a
        ret

; lant_iy: A = lantern index -> IY. Keeps BC.
lant_iy:
        add a,a
        add a,a
        add a,a
        add a,LANT&255
        ld iyl,a
        ld a,LANT/256
        ld iyh,a
        ret

; lamp_perch: B, C = the sprite position on top of lantern IY.
lamp_perch:
        ld a,(iy+L_COL)
        add a,a
        add a,a
        add a,a
        ld b,a
        ld a,(iy+L_ROW)
        add a,a
        add a,a
        add a,a
        sub 9
        ld c,a
        ret

; nearest_lit: A = index of the lit lantern nearest entity IX ($FF none).
nearest_lit:
        ld iy,LANT
        ld a,(g_nlant)
        ld b,a
        ld c,0
        ld a,$FF
        ld (.best+1),a
        ld (.bd+1),a
.l:     ld a,(iy+L_TGT)
        or a
        jr z,.n
        ld a,(iy+L_COL)
        add a,a
        add a,a
        add a,a
        sub (ix+E_X)
        jr nc,.dx
        neg
.dx:    ld e,a
        ld a,(iy+L_ROW)
        add a,a
        add a,a
        add a,a
        sub (ix+E_Y)
        jr nc,.dy
        neg
.dy:    srl a
        srl e
        add a,e                 ; (|dx| + |dy|) / 2
.bd:    cp $FF
        jr nc,.n
        ld (.bd+1),a
        ld a,c
        ld (.best+1),a
.n:     ld de,LSIZE
        add iy,de
        inc c
        djnz .l
.best:  ld a,$FF
        ret

; ---------------------------------------------------------------------
; Gloom: towards Pip, but never into light level 2 or more.
; ---------------------------------------------------------------------
gloom_update:
        ; caught in strong light (a lantern lit next to it): it bursts
        ld a,(ix+E_X)
        add a,8
        ld b,a
        ld a,(ix+E_Y)
        add a,8
        ld c,a
        call light_at
        cp 2
        jp nc,enemy_flared
        ld a,(ix+E_A)
        and 1
        ret nz                  ; moves every other frame
        ld a,(g_speed)
        add a,a
        add a,a
        add a,24                ; 0.75 px per move
        ld d,a
        ; x
        ld a,(ENT+E_X)
        cp (ix+E_X)
        jr z,.y
        ld a,d
        jr nc,.xr
        neg
.xr:    ld l,(ix+E_XF)
        ld h,(ix+E_X)
        push de
        call add_vel
        pop de
        ld a,h
        add a,8
        ld b,a
        ld a,(ix+E_Y)
        add a,8
        ld c,a
        push hl
        call light_at
        pop hl
        cp 2
        jr nc,.y                ; light: no
        ld (ix+E_XF),l
        ld (ix+E_X),h
.y:     ld a,(ENT+E_Y)
        cp (ix+E_Y)
        ret z
        ld a,d
        jr nc,.yd
        neg
.yd:    ld l,(ix+E_YF)
        ld h,(ix+E_Y)
        call add_vel
        ld a,(ix+E_X)
        add a,8
        ld b,a
        ld a,h
        add a,8
        ld c,a
        push hl
        call light_at
        pop hl
        cp 2
        ret nc
        ld (ix+E_YF),l
        ld (ix+E_Y),h
        ret

; ---------------------------------------------------------------------
; Flitter: straight lines, bouncing off solid cells and the edges.
; ---------------------------------------------------------------------
bat_update:
        ld l,(ix+E_XF)
        ld h,(ix+E_X)
        ld a,(ix+E_VX)
        call add_vel
        ld a,h
        cp X_MIN
        jr c,.bx
        cp X_MAX+1
        jr nc,.bx
        add a,8
        ld b,a
        ld a,(ix+E_Y)
        add a,8
        ld c,a
        push hl
        call solid_at
        pop hl
        jr nz,.bx
        ld (ix+E_XF),l
        ld (ix+E_X),h
        jr .y
.bx:    ld a,(ix+E_VX)
        neg
        ld (ix+E_VX),a
.y:     ld l,(ix+E_YF)
        ld h,(ix+E_Y)
        ld a,(ix+E_VY)
        call add_vel
        ld a,h
        cp Y_MIN
        jr c,.by
        cp Y_MAX+1
        jr nc,.by
        add a,8
        ld c,a
        ld a,(ix+E_X)
        add a,8
        ld b,a
        push hl
        call solid_at
        pop hl
        jr nz,.by
        ld (ix+E_YF),l
        ld (ix+E_Y),h
        ret
.by:    ld a,(ix+E_VY)
        neg
        ld (ix+E_VY),a
        ret

; ---------------------------------------------------------------------
; Thornspider: hang, drop when Pip passes below, wait, climb back.
; ---------------------------------------------------------------------
spider_update:
        ld a,(ix+E_ST)
        cp ES_DROP
        jr z,.drop
        cp ES_WAIT
        jr z,.wait
        cp ES_CLIMB
        jr z,.climb
        ld a,(ix+E_T)           ; hanging (cooling down)
        or a
        jr z,.look
        dec (ix+E_T)
        ret
.look:  ld a,(ENT+E_Y)
        cp (ix+E_Y)
        ret c                   ; Pip is above
        ld a,(ENT+E_X)
        sub (ix+E_X)
        jr nc,.d
        neg
.d:     cp 14
        ret nc
        ld (ix+E_ST),ES_DROP
        ld hl,sfx_drop
        ld a,1
        jp sfx_play
.drop:  ld a,(g_speed)
        rrca
        and 1
        add a,3
        add a,(ix+E_Y)
        ld (ix+E_Y),a
        cp Y_MAX
        jr nc,.stop
        sub (ix+E_HY)
        cp 100
        jr nc,.stop
        ld a,(ix+E_X)
        add a,8
        ld b,a
        ld a,(ix+E_Y)
        add a,15
        ld c,a
        call solid_at
        ret z
.stop:  ld (ix+E_ST),ES_WAIT
        ld (ix+E_T),30
        ret
.wait:  dec (ix+E_T)
        ret nz
        ld (ix+E_ST),ES_CLIMB
        ret
.climb: ld a,(ix+E_Y)
        dec a
        cp (ix+E_HY)
        jr z,.home
        jr c,.home
        ld (ix+E_Y),a
        ret
.home:  ld a,(ix+E_HY)
        ld (ix+E_Y),a
        ld (ix+E_ST),ES_LIVE
        ld (ix+E_T),60
        ret

; ---------------------------------------------------------------------
; Wraith: slow, through everything.
; ---------------------------------------------------------------------
wraith_update:
        ld a,(g_speed)
        add a,a
        add a,14
        ld e,a
        ld d,1
        ld a,(ENT+E_X)
        ld b,a
        ld a,(ENT+E_Y)
        ld c,a
        call steer
        jp move_ent

; ---------------------------------------------------------------------
; Movement helpers.
; steer: accelerate IX by D towards B, C (top speed E).
; ---------------------------------------------------------------------
steer:
        ld a,(ix+E_X)
        cp b
        ld a,(ix+E_VX)
        jr z,.x0
        jr c,.xr
        sub d
        jr .xc
.xr:    add a,d
        jr .xc
.x0:    call damp
.xc:    call clamp_e
        ld (ix+E_VX),a
        ld a,(ix+E_Y)
        cp c
        ld a,(ix+E_VY)
        jr z,.y0
        jr c,.yd
        sub d
        jr .yc
.yd:    add a,d
        jr .yc
.y0:    call damp
.yc:    call clamp_e
        ld (ix+E_VY),a
        ret
damp:   or a
        ret z
        jp m,.n
        dec a
        ret
.n:     inc a
        ret
; clamp_e: A = velocity limited to +-E.
clamp_e:
        bit 7,a
        jr nz,.neg
        cp e
        ret c
        ld a,e
        ret
.neg:   neg
        cp e
        jr c,.ok
        ld a,e
.ok:    neg
        ret

; move_ent: apply IX's velocity, staying inside the playfield.
move_ent:
        ld l,(ix+E_XF)
        ld h,(ix+E_X)
        ld a,(ix+E_VX)
        call add_vel
        ld a,h
        cp X_MIN
        jr nc,.x1
        ld h,X_MIN
.x1:    cp X_MAX+1
        jr c,.x2
        ld h,X_MAX
.x2:    ld (ix+E_XF),l
        ld (ix+E_X),h
        ld l,(ix+E_YF)
        ld h,(ix+E_Y)
        ld a,(ix+E_VY)
        call add_vel
        ld a,h
        cp Y_MIN
        jr nc,.y1
        ld h,Y_MIN
.y1:    cp Y_MAX+1
        jr c,.y2
        ld h,Y_MAX
.y2:    ld (ix+E_YF),l
        ld (ix+E_Y),h
        ret

; move_ent_bounce: like move_ent, reversing at the edges.
move_ent_bounce:
        ld a,(ix+E_X)
        cp X_MIN+2
        jr c,.fx
        cp X_MAX-2
        jr c,.y
.fx:    ld a,(ix+E_VX)
        neg
        ld (ix+E_VX),a
.y:     ld a,(ix+E_Y)
        cp Y_MIN+2
        jr c,.fy
        cp Y_MAX-2
        jr c,move_ent
.fy:    ld a,(ix+E_VY)
        neg
        ld (ix+E_VY),a
        jr move_ent

; ---------------------------------------------------------------------
; autopilot: A = input bits for Pip (attract mode, tests).
; Follow the path-finder's distances (path.asm) to the nearest lantern
; to light (or to recharge at, with the glow low); flare danger and moths
; on lanterns, flee when it cannot flare, wriggle free when stuck. Until a
; search is done it heads straight for the lantern.
; ---------------------------------------------------------------------
autopilot:
        ld a,1
        ld (pf_on),a
        ld a,(g_tick)           ; decide every 8th frame (the searches cost
        and 7                   ; ~1500 T); in between keep following the
        jr z,.full              ; path, or keep the last decision
        ld a,(g_auto+1)
        or a
        jr z,.hold
        ld a,(pf_steer)
        cp $FE
        ret c
.hold:  ld a,(g_auto)
        and ~IN_FIRE
        ret
.full:  xor a
        ld (g_auto+1),a
        call .decide
        ld (g_auto),a
        ret
.decide:
        ld ix,ENT
        ; stuck? wander a while
        ld a,(g_wander)
        or a
        jr z,.nw
        dec a
        ld (g_wander),a
        ld a,(g_wdir)
        ret
.nw:    ld a,(g_tick)
        and 15
        jr nz,.ns
        ld a,(ix+E_X)
        ld hl,g_lastx
        sub (hl)
        jr nc,.sx
        neg
.sx:    ld b,a
        ld a,(ix+E_Y)
        ld hl,g_lasty
        sub (hl)
        jr nc,.sy
        neg
.sy:    add a,b
        cp 3
        ld a,(ix+E_X)
        ld (g_lastx),a
        ld a,(ix+E_Y)
        ld (g_lasty),a
        jr nc,.moving
        ld hl,g_stuck
        inc (hl)
        ld a,(hl)
        cp 2
        jr c,.ns
        ld (hl),0
        ld a,4                  ; half a second one way
        ld (g_wander),a
        call rand
        and 3
        ld b,a
        inc b
        xor a
        scf
.wd:    rla                     ; 1, 2, 4 or 8
        djnz .wd
        ld (g_wdir),a
        ret
.moving:
        xor a
        ld (g_stuck),a
.ns:    ; danger: a deadly enemy close by (ignored when invulnerable)
        ld a,(g_cheat)
        rrca
        jr c,.calm
        call danger_near        ; NZ if close, B, C = its position
        jr z,.calm
        ld a,(g_glow)
        cp FLARE_COST+8
        jr c,.flee
        ld a,(g_flare)
        or a
        jr nz,.flee
        ld a,(in_now)
        and IN_FIRE
        ld a,IN_FIRE
        ret z                   ; press fire (a new press each time)
.flee:  ; head away from it
        ld a,(ix+E_X)
        cp b
        ld b,250
        jr nc,.fx               ; it is to the left: go right
        ld b,0
.fx:    ld a,(ix+E_Y)
        cp c
        ld c,250
        jp nc,.goto
        ld c,0
        jp .goto
.calm:  ; where to: the path-finder's goals
        call auto_goals
        ld (pf_want),a
        or a
        jp z,.moth              ; all lit: chase a moth
        ; a moth snuffing a lantern close by: flare it
        call snuffer
        ld (g_auto+3),a         ; (kept for .direct: NZ, B, C)
        ld (g_auto+4),bc
        jr z,.path
        call .near              ; within a flare's reach?
        jr nc,.path
        ld a,(g_glow)
        cp FLARE_COST+24
        jr c,.path
        ld a,(g_flare)
        or a
        jr nz,.path
        ld a,(in_now)
        and IN_FIRE
        ld a,IN_FIRE
        ret z
.path:  ld a,(pf_want)          ; the path, when it is for these goals
        ld hl,pf_job
        cp (hl)
        jr nz,.keep             ; still searching: keep going as before
        ld a,(pf_steer)
        cp $FE
        jr z,.direct            ; there: the last bit straight
        jr nc,.keep             ; (not known this frame)
        ld hl,g_auto+1          ; follow it, frame by frame
        ld (hl),1
        ret
.keep:  ld a,(g_auto)
        and ~IN_FIRE
        ret
.direct:
        ld a,(pf_want)          ; recharging: the nearest bright lantern
        rla
        jr nc,.lamp
        call nearest_lit_full
        cp $FF
        jr z,.lamp
        call lant_iy
        call lamp_centre
        jr .goto
.lamp:  ld a,(g_auto+3)         ; a moth on this lantern, else the lantern
        ld bc,(g_auto+4)
        or a
        jr z,.lamp2
        call .near
        jr c,.goto
.lamp2: call nearest_unlit
        cp $FF
        jr z,.moth
        call lant_iy
        call lamp_centre
        jr .goto
.moth:  ; all lit: chase a moth off its lantern
        ld iy,ENT+ESIZE
        ld b,5
.m:     ld a,(iy+E_TYPE)
        cp ET_MOTH
        jr nz,.mn
        ld a,(iy+E_ST)
        cp ES_SNUFF
        jr nz,.mn
        ld b,(iy+E_X)
        ld c,(iy+E_Y)
        jr .goto
.mn:    ld de,ESIZE
        add iy,de
        djnz .m
        xor a
        ret
; .near: C if B, C is within 40 pixels of Pip (IX) both ways.
.near:  ld a,(ix+E_X)
        sub b
        jr nc,.nx
        neg
.nx:    cp 40
        ret nc
        ld a,(ix+E_Y)
        sub c
        jr nc,.ny
        neg
.ny:    cp 40
        ret
; steer the controls from Pip towards B, C (sprite positions)
.goto:  ld e,0
        ld a,(ix+E_X)
        sub b
        jr z,.gy
        jr nc,.gl
        cp -2
        jr nc,.gy
        ld e,IN_RIGHT
        jr .gy
.gl:    cp 3
        jr c,.gy
        ld e,IN_LEFT
.gy:    ld a,(ix+E_Y)
        sub c
        jr z,.gd
        jr nc,.gu
        cp -2
        jr nc,.gd
        ld a,e
        or IN_DOWN
        ld e,a
        jr .gd
.gu:    cp 3
        jr c,.gd
        ld a,e
        or IN_UP
        ld e,a
.gd:    ld a,e
        ret

; snuffer: NZ and B, C = position of a moth snuffing a lantern.
snuffer:
        ld iy,ENT+ESIZE
        ld e,5
.m:     ld a,(iy+E_TYPE)
        cp ET_MOTH
        jr nz,.n
        ld a,(iy+E_ST)
        cp ES_SNUFF
        jr nz,.n
        ld b,(iy+E_X)
        ld c,(iy+E_Y)
        or 1
        ret
.n:     push de
        ld de,ESIZE
        add iy,de
        pop de
        dec e
        jr nz,.m
        xor a
        ret

; lamp_centre: B, C = sprite position centred on lantern IY.
lamp_centre:
        ld a,(iy+L_COL)
        add a,a
        add a,a
        add a,a
        ld b,a
        ld a,(iy+L_ROW)
        add a,a
        add a,a
        add a,a
        ld c,a
        ret

; nearest_unlit: A = the nearest lantern not at full strength ($FF none).
nearest_unlit:
        ld e,3
        jr nearest_cond
; nearest_lit_full: A = the nearest lantern lit at strength >= 2.
nearest_lit_full:
        ld e,$82
nearest_cond:
        ld a,e
        ld (.cond+1),a
        ld iy,LANT
        ld a,(g_nlant)
        ld b,a
        ld c,0
        ld a,$FF
        ld (.best+1),a
        ld (.bd+1),a
.l:
.cond:  ld e,0
        ld a,(iy+L_TGT)
        bit 7,e
        jr nz,.lit
        cp e
        jr z,.n                 ; full: not wanted
        jr .ok
.lit:   ld a,(iy+L_STR)
        cp 2
        jr c,.n
.ok:    ld a,(iy+L_COL)
        add a,a
        add a,a
        add a,a
        sub (ix+E_X)
        jr nc,.dx
        neg
.dx:    ld e,a
        ld a,(iy+L_ROW)
        add a,a
        add a,a
        add a,a
        sub (ix+E_Y)
        jr nc,.dy
        neg
.dy:    srl a
        srl e
        add a,e
.bd:    cp $FF
        jr nc,.n
        ld (.bd+1),a
        ld a,c
        ld (.best+1),a
.n:     ld de,LSIZE
        add iy,de
        inc c
        djnz .l
.best:  ld a,$FF
        ret

; danger_near: NZ if a deadly creature is within 30 pixels of Pip;
; B, C = its position.
danger_near:
        ld iy,ENT+ESIZE
        ld e,5
.e:     ld a,(iy+E_TYPE)
        or a
        jr z,.n
        cp ET_MOTH
        jr z,.n
        cp ET_DEW
        jr z,.n
        ld a,(iy+E_ST)
        cp ES_DYING
        jr nc,.n
        ld a,(iy+E_X)
        sub (ix+E_X)
        jr nc,.x
        neg
.x:     cp 30
        jr nc,.n
        ld a,(iy+E_Y)
        sub (ix+E_Y)
        jr nc,.y
        neg
.y:     cp 30
        jr nc,.n
        ld b,(iy+E_X)
        ld c,(iy+E_Y)
        or 1
        ret
.n:     push de
        ld de,ESIZE
        add iy,de
        pop de
        dec e
        jr nz,.e
        xor a
        ret
