; =====================================================================
; Ferrite Game Kit 2 - the world (wd_): ground polygons (islands,
; fields, runways) seen from fl_camera's eye, clipped at the near plane
; and drawn by sd_poly; runways' frames for the landing (FLIGHT.md
; section 4.4; sectors, objects and navigation come later).
;
;       call fl_camera          ; the basis and the eye (flight.asm)
;       ld hl,island            ; a wd_poly: n, pattern, circle, n (x, y) in m
;       call wd_ground          ; NZ: some of it drawn
;       ld ix,plane
;       ld hl,runway            ; a wd_rwy
;       call wd_runway          ; BC = along it, DE = across (m)
;
; World coordinates are metres (0-16383, the sea's level), the camera's
; space 1/4 m (forward, right, up), ground polygons convex, within 3 km
; of the eye (farther: not drawn), at most 6 vertices.
;
;@ module world uses core maths solid cells flight
;@ reserve WD_VARS 256 page fast
;@ struct wd_poly 32
;@   field n:u8 @0
;@   field pattern:u8 @1
;@   field cx:u16 @2
;@   field cy:u16 @4
;@   field r:u16 @6
;@   field xy:u16[12] @8
;@ struct wd_rwy 8
;@   field x:u16 @0
;@   field y:u16 @2
;@   field heading:u8 @4
;@   field width:u8 @5
;@   field length:u16 @6
;@ struct wd_mark 7
;@   field x:u16 @0
;@   field y:u16 @2
;@   field h:u8 @4
;@   field w:u8 @5
;@   field pattern:u8 @6
;@ const WD_NEAR 12
; wd_poly: n vertices, the pattern, a circle round it (centre, radius:
; m) for the quick tests, the vertices (m). The pattern: 0-15 a pixel
; pattern (sd_poly), $80 + an attribute (no FLASH): the polygon in whole
; cells of that attribute (sd_cpoly, on a view drawn by sd_cells).
; wd_rwy: the threshold's centre, the heading of the landing direction
; (256 a turn), the width and the length (m). wd_mark: a landmark, an
; upright post (wd_post draws it): its foot (m), its height (m), width
; (1/4 m) and pattern.
; =====================================================================

WD_NEAR     equ 12              ; the near plane: 3 m

wd_cv       equ WD_VARS         ; the vertices in the camera's space (x, y, z)
wd_cl       equ WD_VARS+$30     ; clipped
wd_out      equ WD_VARS+$60     ; the sd_shape for sd_poly
wd_zf       equ WD_VARS+$90     ; the eye's height through the basis
wd_zr       equ WD_VARS+$92
wd_zu       equ WD_VARS+$94
wd_n        equ WD_VARS+$96
wd_m        equ WD_VARS+$97
wd_ox       equ WD_VARS+$98     ; the view's centre
wd_oy       equ WD_VARS+$9A
wd_t        equ WD_VARS+$9C     ; (10 bytes)
wd_dx       equ WD_VARS+$A6
wd_dy       equ WD_VARS+$A8
wd_src      equ WD_VARS+$AA
wd_b        equ WD_VARS+$AC     ; (6 bytes)
wd_rz       equ WD_VARS+$B2     ; 4096 F / z
wd_fc       equ WD_VARS+$B4     ; the circle's centre in the camera's space
wd_rc       equ WD_VARS+$B6     ; (forward, right, up), the centre (m), r
wd_uc       equ WD_VARS+$B8
wd_pcx      equ WD_VARS+$BA
wd_pcy      equ WD_VARS+$BC
wd_pr       equ WD_VARS+$BE
wd_o        equ WD_VARS+$C0     ; a vertex's offset from it (4 m, i8)
wd_fast     equ WD_VARS+$C2     ; 1: the vertices from the centre (far)
wd_eyek     equ WD_VARS+$F0     ; wd2_eye's: the h and z column they are of (5)

; ---------------------------------------------------------------------
; wd_ground: HL = a wd_poly on the ground, drawn in its pattern into the
; solid view from the eye of the last fl_camera. NZ if any of it was.
;@ wd_ground(HL=poly:ptr<wd_poly>) -> NZ=drawn:bool
;@   clobbers AF AF' BC DE HL BC' DE' HL' IX IY
;@   cost 1500..4000 + 2500..9000 per vertex
;@   stack 16
; ---------------------------------------------------------------------
wd_ground:
        ld a,(hl)
        ld (wd_n),a
        inc hl
        ld a,(hl)
        ld (wd_out+1),a
        inc hl
        ld e,(hl)               ; the circle: within 3 km, not behind the eye
        inc hl
        ld d,(hl)
        inc hl
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
        ld (wd_pcx),de
        ld (wd_pcy),bc
        push hl
        ex de,hl
        add hl,hl
        add hl,hl
        ld de,(fl_cam)
        or a
        sbc hl,de
        ld (wd_dx),hl
        call .far
        jp c,.cul0
        ld h,b
        ld l,c
        add hl,hl
        add hl,hl
        ld de,(fl_cam+2)
        or a
        sbc hl,de
        ld (wd_dy),hl
        call .far
        jp c,.cul0
        ld de,fl_m+0            ; forward distance + r >= 0 (1/4 m)
        call .dot
        ld (wd_fc),hl
        pop de
        push de
        ex de,hl
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
        ld (wd_src),hl
        ld (wd_pr),bc
        ex de,hl
        sla c
        rl b
        sla c
        rl b
        add hl,bc
        bit 7,h
        jp nz,.cul0
        ; under a quarter pixel: every point of the circle farther than
        ; 640 h (eye heights; forward - r <= the distance), so all of it
        ; within F h / d < 1/4 px of the horizon (low over the sea: the
        ; far islands as slivers that draw nothing)
        ld de,(fl_cam+4)
        ld a,d
        or a
        jr nz,.vis
        ld a,e
        cp 51                   ; (640 h < 32768)
        jr nc,.vis
        push hl
        ex de,hl
        add hl,hl               ; 128 h + 512 h
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld d,h
        ld e,l
        add hl,hl
        add hl,hl
        add hl,de
        ex de,hl                ; DE = 640 h
        ld hl,(wd_fc)
        or a
        sbc hl,bc               ; forward - r
        jp m,.vis0
        sbc hl,de
        jr z,.vis0
        jr c,.vis0
        pop hl
        jp .cul0
.vis0:  pop hl
.vis:   push hl                 ; off the view's side: the circle beyond
        push bc                 ; the plane |right| = 0.8 forward:
        call wd2_eye            ; |right| - 0.8125 f > 1.28 r (f = forward)
        ld de,fl_m+3
        call .dot
        ld de,(wd_zr)
        add hl,de
        ld (wd_rc),hl
        bit 7,h
        call nz,wd2_neg
        ld (wd_t),hl            ; |right|
        pop bc                  ; r (1/4 m)
        pop hl                  ; f + r
        or a
        sbc hl,bc
        ld d,h
        ld e,l
        sra d
        rr e
        sra d
        rr e
        or a
        sbc hl,de               ; 0.75 f
        sra d
        rr e
        sra d
        rr e
        add hl,de               ; 0.8125 f
        add hl,bc
        ld d,b
        ld e,c
        srl d
        rr e
        srl d
        rr e
        add hl,de
        srl d
        rr e
        srl d
        rr e
        srl d
        rr e
        add hl,de               ; + 1.28 r
        ld de,(wd_t)
        or a
        sbc hl,de
        jp m,.cul0
.lin:   pop hl                  ; (wd_zf, wd_zr, wd_zu: wd2_eye's)
        ; within 508 m of its centre: each vertex 128 m ahead or more
        ; from the centre's camera space and its offset in 4 m (8-bit
        ; products: 2.9 m or less off, so 3.5 px or less anywhere on its
        ; edges, clipped or not); nearer ones exactly
        xor a
        ld (wd_fast),a
        ld hl,(wd_pr)
        ld de,509
        sbc hl,de
        jr nc,.slow
        ld hl,(wd_fc)
        ld de,(wd_zf)
        add hl,de
        ld (wd_fc),hl
        ld de,fl_m+6
        call .dot
        ld de,(wd_zu)
        add hl,de
        ld (wd_uc),hl
        ld a,1
        ld (wd_fast),a
.slow:  ld iy,wd_cv             ; the vertices into the camera's space
        ld a,(wd_n)
        ld b,a
.v:     push bc
        ld a,(wd_fast)
        or a
        jp nz,wd2_vfar
.vx:    ld hl,(wd_src)
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
        ld (wd_src),hl
        ex de,hl
        add hl,hl
        add hl,hl
        ld de,(fl_cam)
        or a
        sbc hl,de
        ld (wd_dx),hl
        call .far
        jp c,.cull
        ld h,b
        ld l,c
        add hl,hl
        add hl,hl
        ld de,(fl_cam+2)
        or a
        sbc hl,de
        ld (wd_dy),hl
        call .far
        jp c,.cull
        ld de,fl_m+0
        call .dot
        ld de,(wd_zf)
        add hl,de
        ld (iy+4),l
        ld (iy+5),h
        ld de,fl_m+3
        call .dot
        ld de,(wd_zr)
        add hl,de
        ld (iy+0),l
        ld (iy+1),h
        ld de,fl_m+6
        call .dot
        ld de,(wd_zu)
        add hl,de
        ld (iy+2),l
        ld (iy+3),h
        ld de,6
        add iy,de
        pop bc
        djnz .v
.vd:    ; clipped at the near plane: wd_cv (n) to wd_cl (m)
        xor a
        ld (wd_m),a
        ld hl,wd_cl
        ld (wd_t),hl
        ld iy,wd_cv
        ld a,(wd_n)
        ld b,a
.c:     push bc
        ld a,b
        dec a
        jr nz,.c1
        ld hl,wd_cv
        jr .c2
.c1:    push iy
        pop hl
        ld de,6
        add hl,de
.c2:    ld (wd_t+2),hl          ; the next vertex
        ld l,(iy+4)
        ld h,(iy+5)
        call .inz
        ld (wd_t+4),a
        or a
        jr z,.c3
        push iy
        pop hl
        call .emit
.c3:    ld hl,(wd_t+2)
        ld de,4
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        ex de,hl
        call .inz
        ld hl,wd_t+4
        cp (hl)
        call nz,.cross
        ld de,6
        add iy,de
        pop bc
        djnz .c
        ld a,(wd_m)
        cp 3
        jr nc,.p0
        xor a
        ret
.p0:    ld (wd_out),a
        ld a,(sd_c0)            ; the view's centre: 8 c0 + 4 nc, y0 + nr / 2
        ld l,a
        ld h,0
        add hl,hl
        ld a,(sd_nc)
        ld e,a
        ld d,0
        add hl,de
        add hl,hl
        add hl,hl
        ld (wd_ox),hl
        ld a,(sd_nr)
        srl a
        ld l,a
        ld a,(sd_y0)
        add a,l
        ld l,a
        ld h,0
        ld (wd_oy),hl
        ld iy,wd_cl             ; projected: x = ox + F x / z, y = oy - F y / z
        ld hl,wd_out+2
        ld (wd_t),hl
        ld a,(wd_m)
        ld b,a
.pr:    push bc
        call .rz
        ld l,(iy+0)
        ld h,(iy+1)
        call .proj
        ld de,(wd_ox)
        add hl,de
        ex de,hl
        ld hl,(wd_t)
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld (wd_t),hl
        ld l,(iy+2)
        ld h,(iy+3)
        call .proj
        ex de,hl
        ld hl,(wd_oy)
        or a
        sbc hl,de
        ex de,hl
        ld hl,(wd_t)
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld (wd_t),hl
        ld de,6
        add iy,de
        pop bc
        djnz .pr
        ld hl,wd_out
        ld a,(wd_out+1)
        bit 7,a
        jp z,sd_poly
        and $7F
        jp sd_cpoly
.cull:  pop bc
        xor a
        ret
.cul0:  pop hl
        xor a
        ret
; .far: Carry if |HL| > 12000 (3 km)
.far:   bit 7,h
        call nz,wd2_neg
        ld de,12001
        or a
        sbc hl,de
        ccf
        ret
; .dot: HL = M[0] dx + M[1] dy (DE = &M[0])
.dot:   push de
        ld a,(de)
        ld e,a
        ld hl,(wd_dx)
        call mx_mul16s8
        pop de
        push hl
        inc de
        ld a,(de)
        ld e,a
        ld hl,(wd_dy)
        call mx_mul16s8
        pop de
        add hl,de
        ret
; .inz: A = 1 if z (HL) >= WD_NEAR, else 0
.inz:   bit 7,h
        jr nz,.out
        ld de,WD_NEAR
        or a
        sbc hl,de
        ld a,1
        ret nc
.out:   xor a
        ret
; .emit: the 6 bytes at HL to the clipped list
.emit:  ld de,(wd_t)
        ld bc,6
        ldir
        ld (wd_t),de
        ld hl,wd_m
        inc (hl)
        ret
; .cross: where the edge from IY to (wd_t+2) meets the near plane
.cross: ld hl,(wd_t+2)
        ld de,wd_b
        ld bc,6
        ldir
        ld hl,WD_NEAR
        ld e,(iy+4)
        ld d,(iy+5)
        or a
        sbc hl,de
        ld (wd_t+6),hl          ; num = NEAR - a.z
        ld hl,(wd_b+4)
        or a
        sbc hl,de               ; den = b.z - a.z
        bit 7,h
        jr z,.x1
        call wd2_neg
        push hl
        ld hl,(wd_t+6)
        call wd2_neg
        ld (wd_t+6),hl
        pop hl
.x1:    ld b,h                  ; t = num 2^15 / den (0..2^15: num <= den),
        ld c,l                  ; once for both coordinates
        ld hl,(wd_t+6)
        srl h
        rr l
        ex de,hl                ; DE = num >> 1, HL = (num & 1) << 15
        ld hl,0
        rr h
        call mx_div32_16
        ld (wd_t+8),hl
        ld hl,(wd_b+0)
        ld e,(iy+0)
        ld d,(iy+1)
        call .lerp
        push hl
        ld hl,(wd_b+2)
        ld e,(iy+2)
        ld d,(iy+3)
        call .lerp
        ex de,hl
        pop bc
        ld hl,(wd_t)
        ld (hl),c
        inc hl
        ld (hl),b
        inc hl
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld (hl),WD_NEAR
        inc hl
        ld (hl),0
        inc hl
        ld (wd_t),hl
        ld hl,wd_m
        inc (hl)
        ret
; .lerp: HL = b, DE = a: a + (b - a) t / 2^15 (t = num 2^15 / den)
.lerp:  push de
        or a
        sbc hl,de
        ld a,h
        push af
        bit 7,h
        call nz,wd2_neg
        ld de,(wd_t+8)
        call mx_mul16           ; DEHL = |b - a| t, then >> 15
        add hl,hl
        rl e
        rl d
        ex de,hl
        pop af
        bit 7,a
        call nz,wd2_neg
        pop de
        add hl,de
        ret
; .proj: HL = F HL / z, within +-12000, from wd_rz made by .rz for the
; vertex at IY
        IF MX_RECIP
        assert 4096*FL_FOCAL == 10*65536 ; (the 10 below)
; .rz: F / z = 10 r / 2^(A - 4) (1/z = r / 2^A, mx_recip) = m / 2^s,
; m 128..255 (rounded): wd_rz = m, wd_rz+1 = s (0..16). Within 0.6 %.
.rz:    ld l,(iy+4)
        ld h,(iy+5)
        call mx_recip
        ld b,a
        ld d,h
        ld e,l
        xor a
        add hl,hl
        rla
        add hl,hl
        rla
        add hl,de
        adc a,0
        add hl,hl
        rla                     ; A:HL = 10 r (327680..655350)
        ld l,h
        ld h,a                  ; HL = 10 r >> 8 (1280..2559)
        ld de,4
        add hl,de
        ld a,h
        cp 8
        jr nc,.r12
        add hl,hl               ; m = (10 r >> 8 + 4) >> 3: s = A - 15
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,b
        sub 15
        jr .rm
.r12:   inc hl                  ; m = (10 r >> 8 + 8) >> 4: s = A - 16
        inc hl
        inc hl
        inc hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,b
        sub 16
.rm:    ld l,h
        ld h,a
        ld (wd_rz),hl
        ret
.proj:  ld a,h
        push af
        bit 7,h
        call nz,wd2_neg
        ld b,h
        ld c,l
        ld a,(wd_rz)
        call mx_mul16x8u        ; A:HL = |c| m
        ld e,a
        ld a,(wd_rz+1)
        cp 8
        jr c,.ps
        sub 8                   ; (8 at once)
        ld l,h
        ld h,e
        ld e,0
.ps:    or a
        jr z,.pd
        ld b,a
.ps1:   srl e
        rr h
        rr l
        djnz .ps1
.pd:    ld a,e
        or a
        jr nz,.jc
        push hl
        ld de,12000
        or a
        sbc hl,de
        pop hl
        jr c,.j2
.jc:    ld hl,12000
.j2:    pop af
        bit 7,a
        ret z
        jp wd2_neg
        ELSE
.rz:    ld hl,0
        ld de,4096*FL_FOCAL/65536
        ld c,(iy+4)
        ld b,(iy+5)
        call mx_div32_16
        ld (wd_rz),hl
        ret
; (wd_rz = 4096 F / z)
.proj:  ld a,h
        push af
        bit 7,h
        call nz,wd2_neg
        ld de,(wd_rz)
        call mx_mul16           ; DEHL >> 12
        ld a,d
        or a
        jr nz,.jc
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
        push hl
        ld de,12000
        or a
        sbc hl,de
        pop hl
        jr c,.j2
.jc:    ld hl,12000
.j2:    pop af
        bit 7,a
        ret z
        jp wd2_neg
        ENDIF

; wd2_vfar (internal): wd_ground's vertex loop for a polygon within 508
; m of its centre (the vertex at wd_src to IY from the centre's camera
; space; B the vertices left, pushed); a vertex less than 128 m ahead
; goes back to wd_ground's exact loop.
;@ wd2_vfar(IY=vertex:ptr)
;@   clobbers AF BC DE HL
;@   cost 900..1100 per vertex
;@   internal
wd2_vfar:
        ld hl,(wd_src)
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
        ld (wd_src),hl
        ex de,hl
        ld de,(wd_pcx)
        call .o
        ld (wd_o),a
        ld h,b
        ld l,c
        ld de,(wd_pcy)
        call .o
        ld (wd_o+1),a
        ld hl,fl_m+0            ; forward, right, up: the centre's + M o / 8
        call .d8
        ld de,(wd_fc)
        add hl,de
        bit 7,h                 ; less than 128 m ahead: exactly
        jr nz,.ex
        ld a,h
        cp 2
        jr c,.ex
        ld (iy+4),l
        ld (iy+5),h
        ld hl,fl_m+3
        call .d8
        ld de,(wd_rc)
        add hl,de
        ld (iy+0),l
        ld (iy+1),h
        ld hl,fl_m+6
        call .d8
        ld de,(wd_uc)
        add hl,de
        ld (iy+2),l
        ld (iy+3),h
        ld de,6
        add iy,de
        pop bc
        dec b
        jp nz,wd_ground.v
        jp wd_ground.vd
.ex:    ld hl,(wd_src)
        ld de,-4
        add hl,de
        ld (wd_src),hl
        jp wd_ground.vx
; .o: A = (HL - DE + 2) / 4 (m to 4 m, rounded)
.o:     or a
        sbc hl,de
        inc hl
        inc hl
        sra h
        rr l
        sra h
        rr l
        ld a,l
        ret
; .d8: HL = (M[0] ox + M[1] oy) / 8 (HL = &M[0])
.d8:    ld e,(hl)
        inc hl
        ld d,(hl)
        push de
        ld a,(wd_o)
        call mx_mul8s
        pop de
        push hl
        ld e,d
        ld a,(wd_o+1)
        call mx_mul8s
        pop de
        add hl,de
        sra h
        rr l
        sra h
        rr l
        sra h
        rr l
        ret

; wd2_neg (internal): HL = -HL.
;@ wd2_neg(HL=v:i16) -> HL=v:i16
;@   clobbers AF
;@   cost 24
;@   internal
wd2_neg:
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        ret

; ---------------------------------------------------------------------
; wd_post: HL = a wd_mark: an upright post on the ground (a lighthouse,
; a mast, a hut's wall) at x, y (m), h m tall and w / 4 m wide, facing
; the eye, drawn in its pattern (as a wd_poly's): its foot and top
; projected (none if either is nearer than 3 m), 4 corners to sd_cpoly
; (or sd_poly). NZ: some of it was drawn.
;@ wd_post(HL=mark:ptr<wd_mark>) -> NZ=drawn:bool
;@   clobbers AF AF' BC DE HL BC' DE' HL' IX IY
;@   cost 300..40000
;@   stack 16
; ---------------------------------------------------------------------
wd_post:
        push hl
        pop ix
        ld a,(ix+6)
        ld (wd_out+1),a
        ld l,(ix+0)
        ld h,(ix+1)
        add hl,hl
        add hl,hl
        ld de,(fl_cam)
        or a
        sbc hl,de
        ld (wd_dx),hl
        call wd_ground.far
        jp c,.no
        ld l,(ix+2)
        ld h,(ix+3)
        add hl,hl
        add hl,hl
        ld de,(fl_cam+2)
        or a
        sbc hl,de
        ld (wd_dy),hl
        call wd_ground.far
        jp c,.no
        push ix
        call wd2_eye
        ld de,fl_m+0            ; the base: forward (behind: none)
        call wd_ground.dot
        ld de,(wd_zf)
        add hl,de
        bit 7,h
        jp nz,.no1
        ld (wd_cv+4),hl
        ld de,fl_m+3            ; right
        call wd_ground.dot
        ld de,(wd_zr)
        add hl,de
        ld (wd_t),hl
        ld de,fl_m+6            ; up
        call wd_ground.dot
        ld de,(wd_zu)
        add hl,de
        ld (wd_cv+2),hl
        pop ix
        ld l,(ix+4)             ; the top: + 4 h times the up column
        ld h,0
        add hl,hl
        add hl,hl
        ld (wd_t+2),hl
        ld a,(fl_m+2)
        ld e,a
        call mx_mul16s8
        ld de,(wd_cv+4)
        add hl,de
        ld (wd_cv+16),hl
        ld hl,(wd_t+2)
        ld a,(fl_m+8)
        ld e,a
        call mx_mul16s8
        ld de,(wd_cv+2)
        add hl,de
        ld (wd_cv+14),hl
        ld hl,(wd_t+2)
        ld a,(fl_m+5)
        ld e,a
        call mx_mul16s8
        ld de,(wd_t)
        add hl,de
        ld (wd_t+4),hl
        ld a,(ix+5)             ; half the width (1/4 m)
        srl a
        ld (wd_t+6),a
        ld hl,(wd_cv+4)         ; nearer than 3 m: none
        ld de,WD_NEAR
        or a
        sbc hl,de
        jp m,.no
        ld hl,(wd_cv+16)
        or a
        sbc hl,de
        jp m,.no
        call wd2_vctr           ; the view's centre
        ld iy,wd_cv             ; the foot: x -+ w / 2, y
        call wd_ground.rz
        ld hl,(wd_t)
        ld de,wd_out+2
        call .side
        ld hl,(wd_cv+2)
        call wd_ground.proj
        ex de,hl
        ld hl,(wd_oy)
        or a
        sbc hl,de
        ld (wd_out+4),hl
        ld (wd_out+8),hl
        ld iy,wd_cv+12          ; the top
        call wd_ground.rz
        ld hl,(wd_t+4)
        ld de,wd_out+10
        call .side
        ld hl,(wd_out+10)       ; (round: the top right first)
        ld de,(wd_out+14)
        ld (wd_out+10),de
        ld (wd_out+14),hl
        ld hl,(wd_cv+14)
        call wd_ground.proj
        ex de,hl
        ld hl,(wd_oy)
        or a
        sbc hl,de
        ld (wd_out+12),hl
        ld (wd_out+16),hl
        ld a,4
        ld (wd_out),a
        ld hl,wd_out
        ld a,(wd_out+1)
        bit 7,a
        jp z,sd_poly
        and $7F
        jp sd_cpoly
; .side: HL = right (1/4 m) at wd_rz: the x of its left and right sides
; to DE+0 and DE+4
.side:  push de
        call wd_ground.proj
        ld de,(wd_ox)
        add hl,de
        push hl
        ld a,(wd_t+6)
        ld l,a
        ld h,0
        call wd_ground.proj
        ld b,h
        ld c,l
        pop hl
        pop de
        or a
        sbc hl,bc
        ex de,hl
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        inc hl
        inc hl
        ex de,hl
        add hl,bc
        add hl,bc
        ex de,hl
        ld (hl),e
        inc hl
        ld (hl),d
        ret
.no1:   pop ix
.no:    xor a
        ret

; wd2_vctr (internal): the view's centre (wd_ox, wd_oy): 8 c0 + 4 nc,
; y0 + nr / 2, as wd_ground makes it.
;@ wd2_vctr()
;@   clobbers AF DE HL
;@   cost 200
;@   internal
wd2_vctr:
        ld a,(sd_c0)
        ld l,a
        ld h,0
        add hl,hl
        ld a,(sd_nc)
        ld e,a
        ld d,0
        add hl,de
        add hl,hl
        add hl,hl
        ld (wd_ox),hl
        ld a,(sd_nr)
        srl a
        ld l,a
        ld a,(sd_y0)
        add a,l
        ld l,a
        ld h,0
        ld (wd_oy),hl
        ret

; wd2_min (internal): HL = min(HL, DE), unsigned.
;@ wd2_min(HL=a:u16, DE=b:u16) -> HL=least:u16
;@   clobbers AF
;@   cost 40..50
;@   internal
wd2_min:
        or a
        sbc hl,de
        add hl,de
        ret c
        ex de,hl
        ret

; wd2_eye (internal): the eye's height through the basis (wd_zf, wd_zr,
; wd_zu: -h times the up column), for wd_ground, wd_post and wd_waves.
; Kept while the height and the basis's z column are those it was made
; from (wd_eyek: so once an update, not once a polygon).
;@ wd2_eye()
;@   clobbers AF BC DE HL
;@   cost 100..1700
;@   stack 6
;@   internal
wd2_eye:
        ld hl,(fl_cam+4)
        ld de,(wd_eyek)
        or a
        sbc hl,de
        ld hl,wd_eyek+2
        jr nz,.new
        ld a,(fl_m+2)
        cp (hl)
        jr nz,.new
        inc l
        ld a,(fl_m+5)
        cp (hl)
        jr nz,.new
        inc l
        ld a,(fl_m+8)
        cp (hl)
        ret z
.new:   ld hl,(fl_cam+4)
        ld (wd_eyek),hl
        ld a,(fl_m+2)
        ld (wd_eyek+2),a
        ld a,(fl_m+5)
        ld (wd_eyek+3),a
        ld a,(fl_m+8)
        ld (wd_eyek+4),a
        call wd2_neg
        push hl
        ld a,(fl_m+2)
        ld e,a
        call mx_mul16s8
        ld (wd_zf),hl
        pop hl
        push hl
        ld a,(fl_m+5)
        ld e,a
        call mx_mul16s8
        ld (wd_zr),hl
        pop hl
        ld a,(fl_m+8)
        ld e,a
        call mx_mul16s8
        ld (wd_zu),hl
        ret

; ---------------------------------------------------------------------
; wd_waves: wave crests on the sea, for the sense of speed: a lattice
; every 128 m (3 x 3 points, round a centre 300 m + twice the height
; ahead of the eye, at most 600 m); each point 20-600 m ahead and in the
; view is a crest of 6, 4 or 2 pixels
; (nearer than 100 m, 250 m, beyond) in the cell under it, if that cell
; is plain sea (attribute A): the cell gets attribute E and the crest
; (its other rows clear). Call it after the ground polygons.
;@ wd_waves(A=sea:u8, E=crest:u8)
;@   clobbers AF BC DE HL IY
;@   cost 6000..9000 + 300..700 per point + 1200..1600 per crest
;@   stack 12
; ---------------------------------------------------------------------
wd_waves:
        ld (wd_wsea),a
        ld a,e
        ld (wd_wcr),a
        call wd2_eye
        ld hl,(fl_cam+4)        ; the lattice: its first point (128 m
        ld de,600               ; steps) 64-192 m west and south of the
        call wd2_min            ; point 300 m + 2 h (at most 600 m)
        add hl,hl               ; ahead
        ld de,1200
        add hl,de
        ld (wd_t),hl
        ld a,(fl_m+0)
        ld e,a
        call mx_mul16s8
        ld de,(fl_cam)
        add hl,de
        ld a,h
        dec a
        and $FE
        ld h,a
        ld l,0
        or a
        sbc hl,de
        ld (wd_dx),hl
        ld hl,(wd_t)
        ld a,(fl_m+1)
        ld e,a
        call mx_mul16s8
        ld de,(fl_cam+2)
        add hl,de
        ld a,h
        dec a
        and $FE
        ld h,a
        ld l,0
        or a
        sbc hl,de
        ld (wd_dy),hl
        ld de,fl_m+0            ; it in the camera's space
        call wd_ground.dot
        ld de,(wd_zf)
        add hl,de
        ld (wd_wf),hl
        ld de,fl_m+3
        call wd_ground.dot
        ld de,(wd_zr)
        add hl,de
        ld (wd_wf+2),hl
        ld de,fl_m+6
        call wd_ground.dot
        ld de,(wd_zu)
        add hl,de
        ld (wd_wf+4),hl
        ld hl,wd_wsi            ; the steps east and north: 4 m (s0.7
        ld de,fl_m+0            ; times 512: 128 m)
        ld b,6
.st:    ld a,(de)
        push de
        ld e,a
        add a,a
        sbc a,a
        ld d,a
        ex de,hl
        add hl,hl
        add hl,hl
        ex de,hl
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        pop de
        inc de
        ld a,b                  ; (fl_m 0, 1, 3, 4, 6, 7: skip the z's)
        cp 5
        jr z,.st1
        cp 3
        jr nz,.st2
.st1:   inc de
.st2:   djnz .st
        call wd2_vctr
        ld a,WD_WN
        ld (wd_wj),a
.row:   ld hl,wd_wf
        ld de,wd_wp
        ld bc,6
        ldir
        ld a,WD_WN
.pt:    ld (wd_wi),a
        call .one
        ld hl,wd_wp             ; east: + (m00, m10, m20) 2
        ld de,wd_wsi
        call .add3
        ld a,(wd_wi)
        dec a
        jr nz,.pt
        ld hl,wd_wf             ; north
        ld de,wd_wsi+2
        call .add3
        ld hl,wd_wj
        dec (hl)
        jr nz,.row
        ret
; .add3: the 3 words at HL += the words at DE, DE + 4, DE + 8 (f, r, u
; of the step: wd_wsi holds f_e, f_n, r_e, r_n, u_e, u_n)
.add3:  ld b,3
.a3:    ld a,(de)
        add a,(hl)
        ld (hl),a
        inc de
        inc hl
        ld a,(de)
        adc a,(hl)
        ld (hl),a
        inc de
        inc de
        inc de
        inc hl
        djnz .a3
        ret
; .one: the point wd_wp (f, r, u)
.one:   ld hl,(wd_wp)           ; 80 <= f < 2400 (20-600 m)
        bit 7,h
        ret nz
        ld de,80
        or a
        sbc hl,de
        ret c
        ld de,2400-80
        sbc hl,de
        ret nc
        ld hl,(wd_wp)           ; in the view: |r| < 0.75 f, |u| < 0.375 f
        srl h
        rr l
        srl h
        rr l
        ld d,h
        ld e,l
        srl h
        rr l
        ld b,h
        ld c,l                  ; BC = f / 8, DE = f / 4
        ex de,hl
        add hl,bc
        push hl                 ; 0.375 f
        add hl,hl               ; 0.75 f
        ex de,hl
        ld hl,(wd_wp+2)
        bit 7,h
        call nz,wd2_neg
        or a
        sbc hl,de
        pop de
        ret nc
        ld hl,(wd_wp+4)
        bit 7,h
        call nz,wd2_neg
        or a
        sbc hl,de
        ret nc
        ld hl,(wd_wp)
        ld (wd_cv+4),hl
        ld iy,wd_cv
        call wd_ground.rz
        ld hl,(wd_wp+2)         ; x = ox + F r / f within the view
        call wd_ground.proj
        ld de,(wd_ox)
        add hl,de
        ld a,h
        or a
        ret nz
        ld a,(sd_c0)
        add a,a
        add a,a
        add a,a
        ld e,a
        ld a,l
        sub e
        ret c
        ld e,a
        ld a,(sd_w1)
        cp e
        ret c
        ld a,l
        ld (wd_wx),a
        ld hl,(wd_wp+4)         ; y = oy - F u / f within the view
        call wd_ground.proj
        ex de,hl
        ld hl,(wd_oy)
        or a
        sbc hl,de
        ld a,h
        or a
        ret nz
        ld a,(sd_y0)
        ld e,a
        ld a,l
        sub e
        ret c
        ld e,a
        ld a,(sd_nr)
        dec a
        cp e
        ret c
        ld c,l                  ; C = y
        ld a,c                  ; the cell's attribute: plain sea only
        and $C0
        rlca
        rlca
        add a,$18
        ld hl,scr_hi
        add a,(hl)
        ld h,a
        ld a,c
        and $38
        rlca
        rlca
        ld b,a
        ld a,(wd_wx)
        rrca
        rrca
        rrca
        and $1F
        or b
        ld l,a
        ld a,(wd_wsea)
        cp (hl)
        ret nz
        ld a,(wd_wcr)
        ld (hl),a
        ld a,c                  ; its pixels' top byte
        and $C0
        rrca
        rrca
        rrca
        ld b,a
        ld a,(scr_hi)
        add a,b
        ld h,a
        ld de,(wd_wp)           ; the crest: 6, 4 or 2 pixels
        ld b,$FC
        ld a,d
        cp 400 / 256
        jr c,.c1
        ld b,$F0
        cp 1000 / 256
        jr c,.c1
        ld b,$C0
.c1:    ld a,(wd_wx)
        and 7
        jr z,.c3
.c2:    srl b
        dec a
        jr nz,.c2
.c3:    ld d,h                  ; the cell's 8 bytes clear, then the crest
        xor a
        ld (hl),a
        inc h
        ld (hl),a
        inc h
        ld (hl),a
        inc h
        ld (hl),a
        inc h
        ld (hl),a
        inc h
        ld (hl),a
        inc h
        ld (hl),a
        inc h
        ld (hl),a
        ld a,c
        and 7
        add a,d
        ld h,a
        ld (hl),b
        ret

WD_WN       equ 3               ; wd_waves: WD_WN x WD_WN points
wd_wsea     equ WD_VARS+$C4     ; wd_waves: the sea's attribute, the
wd_wcr      equ WD_VARS+$C5     ; crests', the rows and points left, a
wd_wj       equ WD_VARS+$C6     ; crest's x, the row's first point and
wd_wi       equ WD_VARS+$C7     ; this point (f, r, u), the steps
wd_wx       equ WD_VARS+$C8
wd_wf       equ WD_VARS+$CA
wd_wp       equ WD_VARS+$D0
wd_wsi      equ WD_VARS+$D6     ; (12 bytes)

; ---------------------------------------------------------------------
; wd_runway: where the aircraft is in a runway's frame: BC = along it
; from the threshold (m, + into the runway), DE = across (m, + right).
; A = 1 if within its length and width, else 0. The four multiplies
; take 872..1600 T across all headings and signs; the eight return paths
; add 728..917 T. The bound assumes mx_init built the sine table.
;@ wd_runway(IX=state:ptr<fl_state>, HL=rwy:ptr<wd_rwy>) -> A=inside:u8, BC=along:i16, DE=across:i16
;@   clobbers F HL IY
;@   cost 1600..2517
;@   stack 8
; ---------------------------------------------------------------------
wd_runway:
        push hl
        pop iy
        ld l,(ix+FS_X+1)        ; dx = x - rx (m)
        ld h,(ix+FS_X+2)
        ld e,(iy+0)
        ld d,(iy+1)
        or a
        sbc hl,de
        ld (wd_dx),hl
        ld l,(ix+FS_Y+1)
        ld h,(ix+FS_Y+2)
        ld e,(iy+2)
        ld d,(iy+3)
        or a
        sbc hl,de
        ld (wd_dy),hl
        ld a,(iy+4)
        call mx_sin
        ld (wd_t),a
        ld a,(iy+4)
        call mx_cos
        ld (wd_t+1),a
        ld e,a                  ; along = dx sin + dy cos
        ld hl,(wd_dy)
        call mx_mul16s8
        push hl
        ld a,(wd_t)
        ld e,a
        ld hl,(wd_dx)
        call mx_mul16s8
        pop de
        add hl,de
        push hl
        ld a,(wd_t+1)           ; across = dx cos - dy sin
        ld e,a
        ld hl,(wd_dx)
        call mx_mul16s8
        push hl
        ld a,(wd_t)
        ld e,a
        ld hl,(wd_dy)
        call mx_mul16s8
        ex de,hl
        pop hl
        or a
        sbc hl,de
        ex de,hl                ; DE = across
        pop bc                  ; BC = along
        ld a,b                  ; on it: 0 <= along <= length, |across| <= width / 2
        or a
        jp m,.no
        ld l,(iy+6)
        ld h,(iy+7)
        or a
        sbc hl,bc
        jr c,.no
        ld h,d
        ld l,e
        bit 7,h
        call nz,wd2_neg
        ld a,h
        or a
        jr nz,.no
        ld a,(iy+5)
        srl a
        cp l
        jr c,.no
        ld a,1
        ret
.no:    xor a
        ret
