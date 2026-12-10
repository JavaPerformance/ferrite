; =====================================================================
; Ferrite Game Kit - flight (fl_): a fixed-step flight model for
; fixed-wing aircraft, key-friendly controls, the camera (sd_horizon's
; horizon and ground bands, the basis world.asm projects with) and the
; landing judgement (docs/kit/FLIGHT.md section 4.5).
;
;       ld ix,plane             ; a fl_state
;       ld hl,craft             ; its fl_craft (constants)
;       call fl_init            ; on the ground, engine idle
;   loop:
;       call fr_update          ; A = elapsed frames
;       push af
;       ld a,(in_now)
;       ld e,a
;       ld a,(in_new)
;       ex de,hl... (fl_controls: A = now, E = new)
;       pop af
;       call fl_run             ; 25 Hz steps for the frames: A = events
;       ld hl,hz
;       ld de,view              ; a fl_view: band spacing and patterns
;       call fl_camera          ; sd_hz for sd_horizon, the basis for wd_
;
; The step (1/25 s, fixed point, the same at any frame rate: fl_run
; takes 2 frames a step and carries an odd one):
;   alpha = the - gam; CL = cl0 + cla alpha (beyond a_stall it falls);
;   qk = kl (V/16)^2; n = qk CL; D/W = qk (cd0 + k CL^2) / 16;
;   T/W = thr (tw0 - tw1 V/16); V += g dt (T/W - D/W - sin gam - mu);
;   gam += K (n cos phi - cos gam), psi += K n sin phi, K = g dt / V
;   (in angle units); x, y, h by V dt; on the ground gam >= 0 and the
;   roll keys steer. Attitude-command keys: left/right bank to the
;   craft's bank angle (released: wings level, exactly 0), up/down pitch
;   the nose (up: nose down), fire with up/down the throttle (8 a call), fire
;   alone the brakes.
;
; Units: positions 16.8 m (24 bits: x east, y north, h up), V 8.8 m/s,
; angles 65536 a turn (psi from north clockwise, phi right wing down,
; the and gam nose up), n 8.8 g, factors 8.8 (fx88).
;
; f64 reference: crates/ferrite-games/tests/flight_kit.rs (S3).
;
;@ module flight uses core maths
;@ reserve FL_VARS 64 fast
;@ struct fl_craft 18
;@   field kind:u8 @0
;@   field kl:u8 @1
;@   field cl0:u8 @2
;@   field cla:u8 @3
;@   field a_stall:u8 @4
;@   field cd0:u8 @5
;@   field k:u8 @6
;@   field tw0:u8 @7
;@   field tw1:u8 @8
;@   field p_rate:u8 @9
;@   field r_rate:u8 @10
;@   field bank:u8 @11
;@   field mu_roll:u8 @12
;@   field mu_brake:u8 @13
;@   field v_rot:u8 @14
;@   field land_vs:u8 @15
;@   field land_bank:u8 @16
;@   field eye:u8 @17
;@ struct fl_state 48
;@   field x:u8[3] @0
;@   field y:u8[3] @3
;@   field h:u8[3] @6
;@   field v:u16 @9
;@   field gam:i16 @11
;@   field psi:u16 @13
;@   field phi:i16 @15
;@   field the:i16 @17
;@   field alpha:i16 @19
;@   field n:i16 @21
;@   field vs:i16 @23
;@   field thr:u8 @25
;@   field flaps:u8 @26
;@   field gear:u8 @27
;@   field brakes:u8 @28
;@   field stick_p:i8 @29
;@   field stick_r:i8 @30
;@   field flags:u8 @31
;@   field steps:u16 @32
;@   field frac:u8 @34
;@   field craft:ptr<fl_craft> @35
;@   field td_vs:i16 @37
;@   field td_phi:i8 @39
;@   field td_the:i8 @40
;@   field trip:u8[3] @41
;@   field events:u8 @44
;@   field input:u8 @45
;@   field vf:u8 @46
;@ struct fl_view 6
;@   field shift:u8 @0
;@   field count:u8 @1
;@   field pat_a:u8 @2
;@   field pat_b:u8 @3
;@   field sky:u8 @4
;@   field flags:u8 @5
;@ const FL_GROUND 1
;@ const FL_STALL 2
;@ const FL_CRASH 4
;@ const FL_EV_TOUCH 1
;@ const FL_EV_LIFT 2
;@ const FL_EV_STALL 4
;@ const FL_EV_CRASH 8
;@ const FL_FOCAL 160
; fl_craft: kl = 256 x (rho S / 2 m g) x 256 (so qk = kl (V/16)^2 / 256),
; cl0 and cla (per 360/256 deg of alpha) 8.8, a_stall in those units,
; cd0 and k 8.8 x 16, tw0 and tw1 (per 16 m/s) 8.8, p_rate and r_rate
; in 4 angle units a step, bank the commanded bank (256 a turn), mu 8.8
; (rolling, braking), land_vs the most sink for a good landing (1/16
; m/s), land_bank (256 a turn), eye the eye's height over the wheels (m).
; fl_view: bands 2^shift m apart (shift 0-8), count of them (0-5),
; their two patterns (alternating, fixed to the ground), the sky's
; pattern and sd_hz's flags. FL_FOCAL: the projection's focal length
; (px; the view 256 x 128).
; =====================================================================

FL_GROUND   equ 1
FL_STALL    equ 2
FL_CRASH    equ 4
FL_EV_TOUCH equ 1
FL_EV_LIFT  equ 2
FL_EV_STALL equ 4
FL_EV_CRASH equ 8
FL_FOCAL    equ 160

FC_KIND     equ 0
FC_KL       equ 1
FC_CL0      equ 2
FC_CLA      equ 3
FC_ASTALL   equ 4
FC_CD0      equ 5
FC_K        equ 6
FC_TW0      equ 7
FC_TW1      equ 8
FC_PRATE    equ 9
FC_RRATE    equ 10
FC_BANK     equ 11
FC_MUR      equ 12
FC_MUB      equ 13
FC_VROT     equ 14
FC_LVS      equ 15
FC_LBANK    equ 16
FC_EYE      equ 17

FS_X        equ 0
FS_Y        equ 3
FS_H        equ 6
FS_V        equ 9
FS_GAM      equ 11
FS_PSI      equ 13
FS_PHI      equ 15
FS_THE      equ 17
FS_ALPHA    equ 19
FS_N        equ 21
FS_VS       equ 23
FS_THR      equ 25
FS_FLAPS    equ 26
FS_GEAR     equ 27
FS_BRAKES   equ 28
FS_SP       equ 29
FS_SR       equ 30
FS_FLAGS    equ 31
FS_STEPS    equ 32
FS_FRAC     equ 34
FS_CRAFT    equ 35
FS_TDVS     equ 37
FS_TDPHI    equ 39
FS_TDTHE    equ 40
FS_TRIP     equ 41
FS_EVENTS   equ 44
FS_IN       equ 45
FS_VF       equ 46
FS_SIZE     equ 48

fl_qk       equ FL_VARS+0       ; the step's: kl (V/16)^2, CL, the
fl_cl       equ FL_VARS+2       ; sines and cosines of gam and phi (8.8),
fl_sg       equ FL_VARS+4       ; K, the distance, its horizontal part,
fl_cg       equ FL_VARS+6       ; V/16, a word, the events
fl_sp       equ FL_VARS+8
fl_cp       equ FL_VARS+10
fl_k        equ FL_VARS+12
fl_dist     equ FL_VARS+14
fl_hor      equ FL_VARS+16
fl_vs16     equ FL_VARS+18
fl_t        equ FL_VARS+20
fl_ev       equ FL_VARS+22
fl_tb       equ FL_VARS+23      ; fl_camera: the bands' trip (1/16 m), h (1/16 m)
fl_hb       equ FL_VARS+25
fl_vw       equ FL_VARS+27      ; the view
fl_hzp      equ FL_VARS+29      ; the sd_hz
;@ var fl_m:i8[9] readonly by fl_camera
;@ var fl_cam:u16[3] readonly by fl_camera
fl_m        equ FL_VARS+32      ; the camera's basis (s0.7): forward, right, up
fl_cam      equ FL_VARS+42      ; the eye: x, y, h (1/4 m)
fl_trig     equ FL_VARS+48      ; sin, cos of psi, the, phi (s0.7)

; ---------------------------------------------------------------------
; fl_init: IX = the state, HL = the craft: cleared, on the ground.
;@ fl_init(IX=state:ptr<fl_state>, HL=craft:ptr<fl_craft>)
;@   clobbers AF B HL
;@   cost 900
; ---------------------------------------------------------------------
fl_init:
        push hl
        push ix
        pop hl
        ld b,FS_SIZE
        xor a
.z:     ld (hl),a
        inc hl
        djnz .z
        pop hl
        ld (ix+FS_CRAFT),l
        ld (ix+FS_CRAFT+1),h
        ld (ix+FS_FLAGS),FL_GROUND
        ret

; ---------------------------------------------------------------------
; fl_controls: the Kit's input bits (A = held, E = new) to the controls
; (attitude-command: section 3.2), latched until the next call.
;@ fl_controls(IX=state:ptr<fl_state>, A=now:u8, E=new:u8)
;@   clobbers AF C
;@   cost 120..200
; ---------------------------------------------------------------------
fl_controls:
        ld c,a
        ld (ix+FS_IN),a
        xor a
        bit 0,c                 ; right
        jr z,$+3
        inc a
        bit 1,c                 ; left
        jr z,$+3
        dec a
        ld (ix+FS_SR),a
        xor a
        ld (ix+FS_SP),a
        ld (ix+FS_BRAKES),a
        bit 4,c                 ; fire: the throttle, or the brakes
        jr z,.pitch
        ld a,(ix+FS_THR)
        bit 3,c
        jr z,.t1
        add a,8
        jr nc,.t1
        ld a,255
.t1:    bit 2,c
        jr z,.t2
        sub 8
        jr nc,.t2
        xor a
.t2:    ld (ix+FS_THR),a
        ld a,c
        and $0C
        ret nz
        ld (ix+FS_BRAKES),1
        ret
.pitch: xor a
        bit 3,c                 ; up: nose down
        jr z,$+3
        dec a
        bit 2,c                 ; down: nose up
        jr z,$+3
        inc a
        ld (ix+FS_SP),a
        ret

; ---------------------------------------------------------------------
; fl_run: A = the frames since the last call: a step for every 2 (an
; odd frame carried). Returns the steps' events (FL_EV_ bits).
;@ fl_run(IX=state:ptr<fl_state>, A=elapsed:u8) -> A=events:u8
;@   clobbers AF BC DE HL IY
;@   cost 60 + 14000..18000 per step
;@   stack 14
; ---------------------------------------------------------------------
fl_run:
        add a,(ix+FS_FRAC)
        ld b,0
.l:     cp 2
        jr c,.d
        sub 2
        push af
        push bc
        call fl_step
        pop bc
        or b
        ld b,a
        pop af
        jr .l
.d:     ld (ix+FS_FRAC),a
        ld a,b
        ret

; ---------------------------------------------------------------------
; fl_step: one 1/25 s step. Returns its events (also in the state).
;@ fl_step(IX=state:ptr<fl_state>) -> A=events:u8
;@   clobbers AF BC DE HL IY
;@   cost 14000..18000
;@   stack 10
; ---------------------------------------------------------------------
fl_step:
        ld l,(ix+FS_CRAFT)
        ld h,(ix+FS_CRAFT+1)
        push hl
        pop iy
        xor a
        ld (fl_ev),a
        ; attitude: the bank towards the command (none on the ground,
        ; where the roll keys steer)
        ld a,(ix+FS_SR)
        bit 0,(ix+FS_FLAGS)
        jr z,.air
        or a
        jr z,.gr0
        ld e,(iy+FC_RRATE)
        ld d,0
        sla e
        rl d
        bit 7,a
        jr z,.gr1
        xor a
        sub e
        ld e,a
        sbc a,a
        sub d
        ld d,a
.gr1:   ld a,(ix+FS_V+1)        ; (rolling: 2 m/s or more)
        cp 2
        jr c,.gr0
        ld l,(ix+FS_PSI)
        ld h,(ix+FS_PSI+1)
        add hl,de
        ld (ix+FS_PSI),l
        ld (ix+FS_PSI+1),h
.gr0:   ld de,0
        jr .roll
.air:   ld de,0
        or a
        jr z,.roll
        ld d,(iy+FC_BANK)
        bit 7,a
        jr z,.roll
        xor a
        sub d
        ld d,a
.roll:  ld l,(ix+FS_PHI)
        ld h,(ix+FS_PHI+1)
        ld c,(iy+FC_RRATE)
        ld b,0
        sla c
        rl b
        sla c
        rl b
        call fl2_toward
        ld (ix+FS_PHI),l
        ld (ix+FS_PHI+1),h
        ; the nose: +-30 deg (0..15 on the ground)
        ld e,(iy+FC_PRATE)
        ld d,0
        sla e
        rl d
        sla e
        rl d
        ld l,(ix+FS_THE)
        ld h,(ix+FS_THE+1)
        ld a,(ix+FS_SP)
        or a
        jr z,.p2
        bit 7,a
        jr nz,.p1
        add hl,de
        jr .p2
.p1:    or a
        sbc hl,de
.p2:    ld de,-5461
        bit 0,(ix+FS_FLAGS)
        jr z,.p3
        ld de,0
.p3:    call fl2_max
        ld de,5461
        bit 0,(ix+FS_FLAGS)
        jr z,.p4
        ld de,2731
.p4:    call fl2_min
        ld (ix+FS_THE),l
        ld (ix+FS_THE+1),h
        ; alpha and CL (beyond the stall CL falls as fast as it rose)
        ld e,(ix+FS_GAM)
        ld d,(ix+FS_GAM+1)
        or a
        sbc hl,de
        ld de,-3641
        call fl2_max
        ld de,5461
        call fl2_min
        ld (ix+FS_ALPHA),l
        ld (ix+FS_ALPHA+1),h
        push hl
        ld d,(iy+FC_ASTALL)
        ld e,0
        or a
        sbc hl,de
        jp m,.unst
        jr z,.unst
        ex de,hl
        pop hl
        or a
        sbc hl,de
        or a
        sbc hl,de
        push hl
        bit 1,(ix+FS_FLAGS)
        jr nz,.cl
        set 1,(ix+FS_FLAGS)
        ld a,FL_EV_STALL
        ld (fl_ev),a
        jr .cl
.unst:  res 1,(ix+FS_FLAGS)
.cl:    pop hl
        ld e,(iy+FC_CLA)
        ld d,0
        call mx_mulfx
        ld e,(iy+FC_CL0)
        ld d,0
        add hl,de
        ld (fl_cl),hl
        ; qk = kl (V/16)^2 (V at most 160 m/s), n = qk CL
        ld l,(ix+FS_V)
        ld h,(ix+FS_V+1)
        ld a,h
        cp 160
        jr c,.v1
        ld hl,160*256-1
        ld (ix+FS_V),l
        ld (ix+FS_V+1),h
        ld (ix+FS_VF),0
.v1:    srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        ld (fl_vs16),hl
        ld d,h
        ld e,l
        call mx_mulfx
        ld e,(iy+FC_KL)
        ld d,0
        call mx_mulfx
        ld (fl_qk),hl
        ld de,(fl_cl)
        call mx_mulfx
        ld (ix+FS_N),l
        ld (ix+FS_N+1),h
        ; D/W = qk (cd0 + k CL^2) / 16
        ld hl,(fl_cl)
        ld d,h
        ld e,l
        call mx_mulfx
        ld e,(iy+FC_K)
        ld d,0
        call mx_mulfx
        ld e,(iy+FC_CD0)
        ld d,0
        add hl,de
        ld de,(fl_qk)
        call mx_mul16           ; DEHL = qk cd: >> 12
        ld l,h
        ld h,e
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        ld (fl_t),hl
        ; T/W = thr (tw0 - tw1 V/16), not below 0
        ld hl,(fl_vs16)
        ld e,(iy+FC_TW1)
        ld d,0
        call mx_mulfx
        ex de,hl
        ld l,(iy+FC_TW0)
        ld h,0
        or a
        sbc hl,de
        jr nc,.tw
        ld hl,0
.tw:    ld e,(ix+FS_THR)
        ld d,0
        call mx_mulfx
        ld de,(fl_t)
        or a
        sbc hl,de
        ld (fl_t),hl            ; T/W - D/W
        ; the sines and cosines
        ld l,(ix+FS_GAM)
        ld h,(ix+FS_GAM+1)
        call mx_sin16
        call fl2_s6
        ld (fl_sg),hl
        ld l,(ix+FS_GAM)
        ld h,(ix+FS_GAM+1)
        call mx_cos16
        call fl2_s6
        ld (fl_cg),hl
        ld a,(ix+FS_PHI+1)
        call mx_sin14
        call fl2_s6
        ld (fl_sp),hl
        ld a,(ix+FS_PHI+1)
        call mx_cos14
        call fl2_s6
        ld (fl_cp),hl
        ; V += 0.3924 (T/W - D/W - sin gam - mu), not below 0
        ld hl,(fl_t)
        ld de,(fl_sg)
        or a
        sbc hl,de
        bit 0,(ix+FS_FLAGS)
        jr z,.dv
        ld e,(iy+FC_MUR)
        ld a,(ix+FS_BRAKES)
        or a
        jr z,.dv0
        ld e,(iy+FC_MUB)
.dv0:   ld d,0
        or a
        sbc hl,de
.dv:    ld a,h                  ; (|f| x 25717 / 256: 1/65536 m/s, V
        push af                 ; kept to that with vf)
        bit 7,h
        jr z,.dv1
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.dv1:   ld de,25717
        call mx_mul16
        pop af
        bit 7,a
        jr nz,.dvn
        ld a,(ix+FS_VF)
        add a,h
        ld (ix+FS_VF),a
        ld a,(ix+FS_V)
        adc a,e
        ld (ix+FS_V),a
        ld a,(ix+FS_V+1)
        adc a,d
        ld (ix+FS_V+1),a
        jr .vok
.dvn:   ld a,(ix+FS_VF)
        sub h
        ld (ix+FS_VF),a
        ld a,(ix+FS_V)
        sbc a,e
        ld (ix+FS_V),a
        ld a,(ix+FS_V+1)
        sbc a,d
        ld (ix+FS_V+1),a
        jr nc,.vok
        xor a
        ld (ix+FS_VF),a
        ld (ix+FS_V),a
        ld (ix+FS_V+1),a
.vok:   ld l,(ix+FS_V)
        ld h,(ix+FS_V+1)
        ; K = g dt / V in angle units (V at least 4 m/s)
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        ld a,h
        or a
        jr nz,.k1
        ld a,l
        cp 64
        jr nc,.k1
        ld l,64
.k1:    ex de,hl
        ld hl,65488
        call mx_div16
        ld (fl_k),hl
        ; gam += K (n cos phi - cos gam): +-80 deg, 0 or more on the ground
        ld l,(ix+FS_N)
        ld h,(ix+FS_N+1)
        ld de,(fl_cp)
        call mx_mulfx
        ld de,(fl_cg)
        or a
        sbc hl,de
        ex de,hl
        ld hl,(fl_k)
        call mx_mulfx
        ld e,(ix+FS_GAM)
        ld d,(ix+FS_GAM+1)
        add hl,de
        ld de,-14563
        bit 0,(ix+FS_FLAGS)
        jr z,.g1
        ld de,0
.g1:    call fl2_max
        ld de,14563
        call fl2_min
        ld (ix+FS_GAM),l
        ld (ix+FS_GAM+1),h
        ; psi += K n sin phi
        ld l,(ix+FS_N)
        ld h,(ix+FS_N+1)
        ld de,(fl_sp)
        call mx_mulfx
        ex de,hl
        ld hl,(fl_k)
        call mx_mulfx
        ld e,(ix+FS_PSI)
        ld d,(ix+FS_PSI+1)
        add hl,de
        ld (ix+FS_PSI),l
        ld (ix+FS_PSI+1),h
        ; the distance: V / 25 (x 41 / 1024), horizontal and vertical
        ld c,(ix+FS_V)
        ld b,(ix+FS_V+1)
        ld a,41
        call mx_mul16x8u
        ld l,h
        ld h,a
        srl h
        rr l
        srl h
        rr l
        ld (fl_dist),hl
        ld de,(fl_cg)
        call mx_mulfx
        ld (fl_hor),hl
        ld a,FS_TRIP
        call fl2_add24ix
        ld hl,(fl_dist)
        ld de,(fl_sg)
        call mx_mulfx
        push hl
        ld a,FS_H
        call fl2_add24ix
        pop hl
        ld de,25*256
        call mx_mulfx
        ld (ix+FS_VS),l
        ld (ix+FS_VS+1),h
        ld a,(ix+FS_PSI+1)
        call mx_sin14
        call fl2_s6
        ex de,hl
        ld hl,(fl_hor)
        call mx_mulfx
        ld a,FS_X
        call fl2_add24ix
        ld a,(ix+FS_PSI+1)
        call mx_cos14
        call fl2_s6
        ex de,hl
        ld hl,(fl_hor)
        call mx_mulfx
        ld a,FS_Y
        call fl2_add24ix
        ; the ground (the sea's level: h = 0)
        bit 7,(ix+FS_H+2)
        jr z,.above
        xor a
        ld (ix+FS_H),a
        ld (ix+FS_H+1),a
        ld (ix+FS_H+2),a
        bit 0,(ix+FS_FLAGS)
        jr nz,.on
        set 0,(ix+FS_FLAGS)     ; touchdown: what the judgement wants
        ld l,(ix+FS_VS)
        ld h,(ix+FS_VS+1)
        ld (ix+FS_TDVS),l
        ld (ix+FS_TDVS+1),h
        ld a,(ix+FS_PHI+1)
        ld (ix+FS_TDPHI),a
        ld a,(ix+FS_THE+1)
        ld (ix+FS_TDTHE),a
        ld a,(fl_ev)
        or FL_EV_TOUCH
        ld (fl_ev),a
        ld de,-1536             ; a crash: sinking 6 m/s or faster, or
        call fl2_lt             ; banked beyond 30 deg
        jr c,.crash
        ld a,(ix+FS_PHI+1)
        add a,21
        cp 43
        jr c,.on
.crash: set 2,(ix+FS_FLAGS)
        ld a,(fl_ev)
        or FL_EV_CRASH
        ld (fl_ev),a
        xor a
        ld (ix+FS_V),a
        ld (ix+FS_V+1),a
.on:    bit 7,(ix+FS_GAM+1)
        jr z,.g2
        xor a
        ld (ix+FS_GAM),a
        ld (ix+FS_GAM+1),a
.g2:    xor a
        ld (ix+FS_VS),a
        ld (ix+FS_VS+1),a
        jr .done
.above: bit 0,(ix+FS_FLAGS)     ; lift-off
        jr z,.done
        ld a,(ix+FS_H)
        or (ix+FS_H+1)
        or (ix+FS_H+2)
        jr z,.done
        res 0,(ix+FS_FLAGS)
        ld a,(fl_ev)
        or FL_EV_LIFT
        ld (fl_ev),a
.done:  ld l,(ix+FS_STEPS)
        ld h,(ix+FS_STEPS+1)
        inc hl
        ld (ix+FS_STEPS),l
        ld (ix+FS_STEPS+1),h
        ld a,(fl_ev)
        ld (ix+FS_EVENTS),a
        ret

; fl2_toward (internal): HL towards DE by at most BC (signed).
;@ fl2_toward(HL=v:i16, DE=target:i16, BC=rate:u16) -> HL=v:i16
;@   clobbers AF DE
;@   cost 60..90
;@   internal
fl2_toward:
        push hl
        or a
        sbc hl,de
        jr z,.at
        bit 7,h
        jr nz,.below
        or a
        sbc hl,bc
        jr c,.at
        jr z,.at
        pop hl
        or a
        sbc hl,bc
        ret
.below: add hl,bc
        bit 7,h
        jr z,.at
        pop hl
        add hl,bc
        ret
.at:    pop hl
        ex de,hl
        ret

; fl2_max / fl2_min (internal): HL = max / min of HL and DE (signed).
;@ fl2_max(HL=a:i16, DE=b:i16) -> HL=larger:i16
;@   clobbers AF B DE
;@   cost 40..60
;@   internal
fl2_max:
        ld a,h
        xor $80
        ld b,a
        ld a,d
        xor $80
        cp b
        ret c
        jr nz,.de
        ld a,e
        cp l
        ret c
.de:    ex de,hl
        ret
;@ fl2_min(HL=a:i16, DE=b:i16) -> HL=smaller:i16
;@   clobbers AF B DE
;@   cost 40..60
;@   internal
fl2_min:
        ld a,h
        xor $80
        ld b,a
        ld a,d
        xor $80
        cp b
        jr c,.de
        ret nz
        ld a,e
        cp l
        ret nc
.de:    ex de,hl
        ret

; fl2_lt (internal): Carry if HL < DE (signed).
;@ fl2_lt(HL=a:i16, DE=b:i16) -> C=less:bool
;@   clobbers AF B
;@   cost 40..50
;@   internal
fl2_lt:
        ld a,d
        xor $80
        ld b,a
        ld a,h
        xor $80
        cp b
        ret nz
        ld a,l
        cp e
        ret

; fl2_s6 (internal): HL = HL / 64 (signed: fx14 to fx88).
;@ fl2_s6(HL=v:i16) -> HL=v:i16
;@   clobbers F
;@   cost 100
;@   internal
fl2_s6:
        sra h
        rr l
        sra h
        rr l
        sra h
        rr l
        sra h
        rr l
        sra h
        rr l
        sra h
        rr l
        ret

; fl2_add24ix (internal): the 24 bits at IX + A += HL (signed).
;@ fl2_add24ix(A=offset:u8, HL=delta:i16)
;@   clobbers AF C DE
;@   cost 130
;@   internal
fl2_add24ix:
        push hl
        push ix
        pop hl
        add a,l
        ld e,a
        adc a,h
        sub e
        ld d,a
        pop hl
        ld a,h
        rla
        sbc a,a
        ld c,a
        ld a,(de)
        add a,l
        ld (de),a
        inc de
        ld a,(de)
        adc a,h
        ld (de),a
        inc de
        ld a,(de)
        adc a,c
        ld (de),a
        ret

; ---------------------------------------------------------------------
; fl_judge: the last touchdown: A = a score (0-100), E = the reason it
; was not perfect (0 good, 1 hard: sinking faster than the craft's
; land_vs, 2 banked beyond land_bank, 3 nose first).
;@ fl_judge(IX=state:ptr<fl_state>) -> A=score:u8, E=reason:u8
;@   clobbers AF BC DE HL IY
;@   cost 300..400
; ---------------------------------------------------------------------
fl_judge:
        ld l,(ix+FS_CRAFT)
        ld h,(ix+FS_CRAFT+1)
        push hl
        pop iy
        ld c,0                  ; C = the reason
        ld b,100                ; B = the score
        ; sink in 1/16 m/s: -td_vs / 16
        ld l,(ix+FS_TDVS)
        ld h,(ix+FS_TDVS+1)
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        bit 7,h
        jr z,.s1
        ld hl,0
.s1:    ld a,4
.s2:    srl h
        rr l
        dec a
        jr nz,.s2
        ld a,h
        or a
        jr z,.s3
        ld l,255
.s3:    ld a,l
        cp (iy+FC_LVS)
        jr c,.s4
        jr z,.s4
        ld c,1
.s4:    srl a                   ; - sink / 2 (1/16 m/s)
        call .sub
        ld a,(ix+FS_TDPHI)      ; - 2 |bank|
        bit 7,a
        jr z,.b1
        neg
.b1:    cp (iy+FC_LBANK)
        jr c,.b2
        jr z,.b2
        inc c
        dec c
        jr nz,.b2
        ld c,2
.b2:    add a,a
        call .sub
        ld a,(ix+FS_TDTHE)      ; nose first: - 30
        bit 7,a
        jr z,.p1
        inc c
        dec c
        jr nz,.p0
        ld c,3
.p0:    ld a,30
        call .sub
.p1:    ld a,b
        ld e,c
        ret
.sub:   ld d,a
        ld a,b
        sub d
        jr nc,$+3
        xor a
        ld b,a
        ret

; ---------------------------------------------------------------------
; fl_camera: the view from the cockpit. HL = the sd_hz to fill (the
; horizon: roll, offset; the bands fixed to the ground, 2^shift m apart,
; FL_FOCAL h / d px below it), DE = a fl_view. Also the basis and eye
; (fl_m, fl_cam) that world.asm projects the ground with.
;@ fl_camera(IX=state:ptr<fl_state>, HL=hz:ptr<sd_hz>, DE=view:ptr<fl_view>)
;@   clobbers AF BC DE HL BC' HL' IY
;@   cost 6000..20000
;@   stack 12
; ---------------------------------------------------------------------
fl_camera:
        ld (fl_hzp),hl
        ld (fl_vw),de
        push hl
        pop iy
        ld a,(ix+FS_PHI+1)
        ld (iy+0),a             ; roll
        ld a,(de)
        inc de
        inc de
        inc de
        inc de
        ld a,(de)
        ld (iy+4),a             ; sky
        inc de
        ld a,(de)
        ld (iy+3),a             ; flags
        ; cy = 16 FL_FOCAL tan(the)
        ld l,(ix+FS_THE)
        ld h,(ix+FS_THE+1)
        call mx_cos16
        push hl
        ld l,(ix+FS_THE)
        ld h,(ix+FS_THE+1)
        call mx_sin16
        ld a,h
        push af
        bit 7,h
        jr z,.c1
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.c1:    ld de,16*FL_FOCAL
        call mx_mul16
        pop af
        pop bc
        push af
        call mx_div32_16
        pop af
        bit 7,a
        jr z,.c2
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.c2:    ld iy,(fl_hzp)
        ld (iy+1),l
        ld (iy+2),h
        ; the eye (1/4 m) and the bands' distances (1/16 m)
        ld l,(ix+FS_X)
        ld h,(ix+FS_X+1)
        ld a,(ix+FS_X+2)
        call .q
        ld (fl_cam),hl
        ld l,(ix+FS_Y)
        ld h,(ix+FS_Y+1)
        ld a,(ix+FS_Y+2)
        call .q
        ld (fl_cam+2),hl
        ld l,(ix+FS_CRAFT)
        ld h,(ix+FS_CRAFT+1)
        ld de,FC_EYE
        add hl,de
        ld e,(hl)               ; eye height, m
        ld d,0
        ld l,(ix+FS_H)
        ld h,(ix+FS_H+1)
        ld a,(ix+FS_H+2)
        push de
        call .q                 ; h in 1/4 m (at most 16383 m)
        pop de
        ex de,hl
        add hl,hl
        add hl,hl
        add hl,de
        ld (fl_cam+4),hl
        add hl,hl
        add hl,hl
        ld (fl_hb),hl           ; 1/16 m (at most 4095 m)
        ld l,(ix+FS_TRIP)
        ld h,(ix+FS_TRIP+1)
        ld a,(ix+FS_TRIP+2)
        rept 4
        rra                     ; (carry: don't care, masked below)
        rr h
        rr l
        endr
        ld (fl_tb),hl           ; trip, 1/16 m (wraps)
        call .basis
        ; the bands: d_j = j 2^shift - (trip mod 2^shift), j = count .. 1
        ld de,(fl_vw)
        ld a,(de)               ; shift
        add a,4
        ld b,a
        ld hl,1
.sh:    add hl,hl
        djnz .sh                ; HL = spacing, 1/16 m
        ld (fl_t),hl
        dec hl
        ld a,(fl_tb)
        and l
        ld c,a
        ld a,(fl_tb+1)
        and h
        ld b,a                  ; BC = phase
        inc de
        ld a,(de)               ; count
        ld iy,(fl_hzp)
        ld (iy+6),a
        or a
        jr z,.nob
        push bc
        ld b,a
        ld hl,0                 ; d = count x spacing - phase
.m:     ld de,(fl_t)
        add hl,de
        djnz .m
        pop bc
        or a
        sbc hl,bc
        ld (fl_sg),hl           ; d (the farthest band's)
        ld a,(iy+6)
        ld (fl_cg),a            ; j
        ld de,7
        add iy,de               ; the bands, farthest first
.bl:    push iy
        ld hl,(fl_hb)           ; px = FOCAL h / d (at most 255)
        ld de,FL_FOCAL
        call mx_mul16
        ld bc,(fl_sg)
        ld a,b
        or c
        jr nz,.b0
        inc c
.b0:    call mx_div32_16
        ld a,d                  ; (beyond 255: 255)
        or e
        or h
        ld a,l
        jr z,.bp
        ld a,255
.bp:    pop iy
        ld (iy+0),a
        call .pat               ; the pattern nearer than band j
        ld (iy+1),a
        inc iy
        inc iy
        ld hl,(fl_sg)           ; d -= spacing
        ld de,(fl_t)
        or a
        sbc hl,de
        ld (fl_sg),hl
        ld hl,fl_cg
        dec (hl)
        jr nz,.bl
.nob:   ld iy,(fl_hzp)          ; region 1 (beyond the farthest): j = count + 1
        ld a,(iy+6)
        inc a
        ld (fl_cg),a
        call .pat
        ld (iy+5),a
        ret
; .pat: A = pat_a or pat_b by the parity of j + the cycles flown
.pat:   ld de,(fl_vw)
        ld a,(de)
        add a,4
        ld b,a
        ld hl,(fl_tb)
.pc:    srl h
        rr l
        djnz .pc
        ld a,(fl_cg)
        add a,l
        and 1
        inc de
        inc de
        add a,e
        ld e,a
        adc a,d
        sub e
        ld d,a
        ld a,(de)
        ret
; .q: AHL (16.8 m) to 1/4 m: >> 6
.q:     add hl,hl
        rla
        add hl,hl
        rla
        ld l,h
        ld h,a
        ret
; .basis: the camera's axes in the world (s0.7), from psi, the, phi:
;   forward (sp ct, cp ct, st), right (cf cp + sf st sp, -cf sp + sf st cp,
;   -sf ct), up (sf cp - cf st sp, -sf sp - cf st cp, cf ct)
.basis: ld hl,fl_trig
        ld a,(ix+FS_PSI+1)
        call .sc
        ld a,(ix+FS_THE+1)
        call .sc
        ld a,(ix+FS_PHI+1)
        call .sc
        ld iy,fl_trig           ; +0 sp +1 cp +2 st +3 ct +4 sf +5 cf
        ld a,(iy+0)
        ld e,(iy+3)
        call fl2_m7
        ld (fl_m+0),a           ; Fx
        ld a,(iy+1)
        ld e,(iy+3)
        call fl2_m7
        ld (fl_m+1),a           ; Fy
        ld a,(iy+2)
        ld (fl_m+2),a           ; Fz
        ld a,(iy+2)             ; st sp, st cp
        ld e,(iy+0)
        call fl2_m7
        ld (fl_t),a
        ld a,(iy+2)
        ld e,(iy+1)
        call fl2_m7
        ld (fl_t+1),a
        ld a,(iy+5)             ; Rx = cf cp + sf (st sp)
        ld e,(iy+1)
        call fl2_m7
        ld b,a
        ld a,(fl_t)
        ld e,(iy+4)
        call fl2_m7
        add a,b
        ld (fl_m+3),a
        ld a,(iy+5)             ; Ry = sf (st cp) - cf sp
        ld e,(iy+0)
        call fl2_m7
        ld b,a
        ld a,(fl_t+1)
        ld e,(iy+4)
        call fl2_m7
        sub b
        ld (fl_m+4),a
        ld a,(iy+4)             ; Rz = -sf ct
        ld e,(iy+3)
        call fl2_m7
        neg
        ld (fl_m+5),a
        ld a,(iy+5)             ; Ux = sf cp - cf (st sp)
        ld e,a
        ld a,(fl_t)
        call fl2_m7
        ld b,a
        ld a,(iy+4)
        ld e,(iy+1)
        call fl2_m7
        sub b
        ld (fl_m+6),a
        ld a,(iy+5)             ; Uy = -sf sp - cf (st cp)
        ld e,a
        ld a,(fl_t+1)
        call fl2_m7
        ld b,a
        ld a,(iy+4)
        ld e,(iy+0)
        call fl2_m7
        add a,b
        neg
        ld (fl_m+7),a
        ld a,(iy+5)             ; Uz = cf ct
        ld e,(iy+3)
        call fl2_m7
        ld (fl_m+8),a
        ret
.sc:    push hl
        push af
        call mx_sin
        pop bc
        pop hl
        ld (hl),a
        inc hl
        push hl
        ld a,b
        call mx_cos
        pop hl
        ld (hl),a
        inc hl
        ret

; fl2_m7 (internal): A = A x E / 128 (s0.7).
;@ fl2_m7(A=a:i8, E=b:i8) -> A=product:i8
;@   clobbers F C DE HL
;@   cost 180
;@   internal
fl2_m7:
        call mx_mul8s
        add hl,hl
        ld a,h
        ret
