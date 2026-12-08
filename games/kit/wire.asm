; =====================================================================
; Ferrite Game Kit 2 - wireframe 3D (w3_): convex objects drawn with
; hidden-line removal, a camera that flies among them, a starfield, and
; four ways to erase the last frame.
;
;       call mx_init            ; the quarter-square and sine tables
;       call gx_init            ; the view (gx_view) is the 3D window
;       call w3_init            ; centre of projection = the view's middle
;   loop:
;       call w3_begin           ; erase (W3_ERASE), target the buffer
;       ld ix,camera
;       call w3_camera
;       ld ix,ship1             ; a w3_inst: object, position, axes
;       call w3_draw            ; NZ: drawn; w3_t = where, camera space
;       ...
;       call w3_end             ; SHADOW: copy the buffer to the screen
;
; Space: x right, y up, z forward, i16 world units. An instance's axes
; (side, up, nose) are fx14 unit vectors (16384 = 1) in the world; a
; camera is an instance too (its nose is where it looks). Objects come
; from make_model (zx_gfx::model; `cargo run -p zx-gfx --bin
; make_model`, or a build step as in ferrite_games::vector): at most 32
; vertices, 24 faces,
; 64 edges, i8 coordinates times 2^shift world units, convex for exact
; hidden lines. The view cone is 90 degrees across the view's width
; (x * 128 / z pixels from the centre); the near plane is z = 128.
;
; Per instance (w3_draw), exact model zx_gfx::wire (equal to the pixel):
; bounding-sphere cull, the camera moved into object space so only the
; faces' planes are tested (an edge is drawn when one of its two faces
; is), vertices rotated and projected once and only when an edge needs
; them, edges crossing the near plane cut in 3D, then gx_line_clip.
; Rotations use 8 x 8-bit products from the quarter-square table, unrolled
; into one 3 x 3 kernel the routine patches (not reentrant).
;
; Erase modes (W3_ERASE):
;   0 CLEAR   w3_begin clears the view (gx_clear_view); for the 128K's
;             double buffer (fr_begin/db_begin choose the screen)
;   1 REDRAW  the lines drawn are logged (W3_LINES per screen, two logs)
;             and drawn again in clear mode; for sparse scenes
;   2 XOR     lines are XORed and XORed again to erase (one screen)
;   3 SHADOW  draw into a 4 KB buffer (W3_SHADOW: the view's rows are
;             cut to 0-127 by w3_begin, two thirds), cleared by w3_begin
;             and copied to the screen by w3_end (gx_copy_view); for the
;             48K
; Logged modes draw at most W3_LINES lines (and stars) a frame: the rest
; are skipped, so the erase always matches.
;
;@ module wire uses core maths pixel
;@ config W3_ERASE 0
;@ config W3_LINES 128
;@ config W3_STARS 0
;@ config W3_CACHES 0
;@ config W3_CLINES 40
;@ config W3_PLANETS 0
;@ reserve W3_VARS 256 page fast
;@ reserve W3_VC 512 page fast
;@ reserve W3_LOG 8*W3_LINES*((3-W3_ERASE)%3) fast
;@ reserve W3_STAR_TAB 6*W3_STARS fast
;@ reserve W3_SHADOW 4096*(W3_ERASE/3) align 8192 fast
;@ reserve W3_CACHE W3_CACHES*(16+8*W3_CLINES)
;   W3_VARS      variables (+0 the faces' flags, +255 always 0)
;   W3_VC        the vertex cache: an array of 32 bytes per field
;                (generation, in front, screen x y, within the view; V x
;                y z in the second page)
;   W3_LOG       REDRAW / XOR: the lines drawn, 8 bytes each
;   W3_STAR_TAB  the stars: x, y (i16, 64ths of a pixel from the
;                centre), expansion shift, age
;   W3_SHADOW    SHADOW: the drawing buffer ($2000-aligned, 4 KB)
;   W3_CACHE     per-instance cached lines (K2.5): W3_CACHES slots of
;                16 + 8 x W3_CLINES bytes (owner, object, lines or $FF,
;                update recorded, screen centre x y, radius; the lines
;                as given to w3_line)
;@ struct w3_inst 32
;@   field obj:ptr @0
;@   field x:i16 @2
;@   field y:i16 @4
;@   field z:i16 @6
;@   field side:i16[3] @8
;@   field up:i16[3] @14
;@   field nose:i16[3] @20
;@   field flags:u8 @26
;@   field user:u8[5] @27
;@ const W3_HIDE 1
;@ const W3_SLOT 8
; flags: bit 0 W3_HIDE; bits 1-2 the update period (0: every update,
; 1-3: every 2nd, 4th, 8th: w3_period), bits 3-5 the cache slot (x
; W3_SLOT; the phase: slots stagger), bits 6-7 reserved for the Kit;
; user: the game's own. With a period, the updates between full draws
; redraw the slot's lines shifted by the centre's move on the screen.
; The object: nverts, nfaces, nedges, shift, radius, flags (bit 0: draw
; every edge; bit 1: a planet, a circle of the radius: W3_PLANETS);
; vertices (x, y, z i8); faces (normal x 127 as 3 x i8,
; d i16 = normal . a vertex); edges (v0, v1, face 0, face 1; $FF = none:
; face 0 $FF draws always). See zx_gfx::model.
; =====================================================================

        IFNDEF W3_ERASE
W3_ERASE    equ 0
        ENDIF
        IFNDEF W3_LINES
W3_LINES    equ 128
        ENDIF
        IFNDEF W3_STARS
W3_STARS    equ 0
        ENDIF
        IFNDEF W3_CACHES
W3_CACHES   equ 0
        ENDIF
        IFNDEF W3_CLINES
W3_CLINES   equ 40
        ENDIF
        IFNDEF W3_PLANETS
W3_PLANETS  equ 0
        ENDIF
        assert W3_CACHES >= 0 && W3_CACHES <= 8
        assert W3_CLINES >= 1 && W3_CLINES <= 254
W3_CSIZE    equ 16+8*W3_CLINES  ; a cache slot
        assert W3_ERASE >= 0 && W3_ERASE <= 3
        assert W3_LINES >= 1 && W3_LINES <= 255
        assert W3_STARS >= 0 && W3_STARS <= 255
; Nothing writes through a reserve of size 0 (the layout gives it the
; next block's address): the log code is assembled only with W3_LOGS,
; the shadow's with W3_ERASE = 3, the stars' with W3_STARS.
W3_LOGS     equ (3-W3_ERASE)%3  ; line logs: REDRAW 2, XOR 1
W3_HIDE     equ 1               ; w3_inst flags: not drawn
W3_SLOT     equ 8               ; flags: the cache slot x W3_SLOT

;@ var w3_t:i16[3]
;@ var w3_stat:u8[4]
;@ var w3_cx:u8
;@ var w3_cy:u8
w3_vis      equ W3_VARS+0       ; 24 face flags; +255 = 0 (no face)
w3_cx       equ W3_VARS+32      ; the projection's centre
w3_cy       equ W3_VARS+33
w3_cam      equ W3_VARS+34      ; the camera's position (i16 x 3)
w3_c7       equ W3_VARS+40      ; its axes in s0.7 (side, up, nose rows)
w3_t        equ W3_VARS+49      ; the instance in camera space (i16 x 3)
w3_s        equ W3_VARS+55      ; the kernel's result (i16 x 3)
w3_m        equ W3_VARS+61      ; M = C7 R7 / 128, rows (camera from object)
w3_mt       equ W3_VARS+70      ; M transposed
w3_a7       equ W3_VARS+79      ; the instance's axes, s0.7
w3_dv       equ W3_VARS+88      ; D >> 7 (3), D & 127 (3)
w3_rw       equ W3_VARS+100     ; radius << shift
w3_gen      equ W3_VARS+102     ; the vertex cache's generation
w3_vp       equ W3_VARS+103     ; the object's vertices, faces, edges
w3_fp       equ W3_VARS+105
w3_ep       equ W3_VARS+107
w3_ne       equ W3_VARS+109
w3_nf       equ W3_VARS+110
w3_oflag    equ W3_VARS+111
w3_ln       equ W3_VARS+112     ; a line: x0, y0, x1, y1 (i16)
w3_lcnt     equ W3_VARS+120     ; lines in log 0, log 1
w3_lk       equ W3_VARS+122     ; the log being written
w3_left     equ W3_VARS+123     ; its room
w3_lptr     equ W3_VARS+124     ; its next entry
w3_seed     equ W3_VARS+126     ; the stars' generator
w3_stat     equ W3_VARS+128     ; last w3_draw: faces seen, edges, vertices, near cuts
w3_nq       equ W3_VARS+136     ; near cut: the ends behind, in front, dest, num, den,
w3_nd       equ W3_VARS+138     ; P's coordinate, the sign
w3_num      equ W3_VARS+140
w3_den      equ W3_VARS+142
w3_pk       equ W3_VARS+144
w3_ns       equ W3_VARS+146
w3_shift    equ W3_VARS+147     ; the object's shift
w3_a        equ W3_VARS+148     ; scales: T >> a, cam >> b
w3_eneg     equ W3_VARS+149     ; e < 0
w3_b        equ W3_VARS+153
w3_sv       equ W3_VARS+150     ; stars: speed, roll, pitch
w3_pu       equ W3_VARS+154     ; w3_turn: the axes' addresses, the angle
w3_pv       equ W3_VARS+156
w3_te       equ W3_VARS+158
w3_q        equ W3_VARS+160     ; w3_matrix: cy sy cp sp cr sr t1 t2; orthonormalise
w3_mdst     equ W3_VARS+176
w3_cnt      equ W3_VARS+178
w3_dot      equ W3_VARS+179     ; dot (i16)
w3_cnt2     equ W3_VARS+181
w3_tp       equ W3_VARS+182     ; T >> a (3)
w3_cc       equ W3_VARS+185     ; the camera in object space, bytes (3)
w3_sp       equ W3_VARS+188     ; stars: the star's n, |roll|
w3_ra       equ W3_VARS+190
w3_frame    equ W3_VARS+191     ; caches: updates (w3_begin), the lag
w3_lag      equ W3_VARS+192     ; allowed (pixels, w3_init: 2)
w3_rec      equ W3_VARS+193     ; the slot being recorded (high 0: none)
w3_csx      equ W3_VARS+195     ; the centre on the screen (i16 x, y)
w3_csy      equ W3_VARS+197
w3_cr       equ W3_VARS+199     ; the radius on the screen (at most 255)
w3_cached   equ W3_VARS+200     ; last w3_draw: 1 if redrawn from its slot
w3_cslot    equ W3_VARS+201     ; the slot
w3_cper     equ W3_VARS+203     ; its period - 1
w3_cdue     equ W3_VARS+204     ; 1: due a full draw
w3_cdx      equ W3_VARS+205     ; the shift (i16 x, y)
w3_cdy      equ W3_VARS+207
; The vertex cache (W3_VC, page aligned): arrays of 32, by vertex.
VC_GEN      equ $00             ; the generation it was computed in
VC_FR       equ $20             ; 1: in front of the near plane
VC_XL       equ $40             ; screen x (i16), low and high bytes
VC_XH       equ $60
VC_YL       equ $80             ; screen y
VC_YH       equ $A0
VC_IN       equ $C0             ; 1: within gx_view (no line log)
VC_VXL      equ $00             ; second page: V (camera space, i16 x 3)
VC_VXH      equ $20
VC_VYL      equ $40
VC_VYH      equ $60
VC_VZL      equ $80
VC_VZH      equ $A0

; ---------------------------------------------------------------------
; w3_init: the projection's centre = the middle of gx_view (call after
; setting the view; again if it changes), the vertex cache and the logs
; empty.
;@ w3_init()
;@   clobbers AF B DE HL
;@   stack 0
; ---------------------------------------------------------------------
w3_init:
        ld hl,(gx_view)         ; L = x0, H = y0
        ld de,(gx_view+2)       ; E = x1, D = y1
        ld a,l
        add a,e
        rra
        adc a,0                 ; (x0 + x1 + 1) / 2
        ld (w3_cx),a
        ld a,h
        add a,d
        rra
        adc a,0
        ld (w3_cy),a
        xor a
        ld (w3_vis+255),a
        ld (w3_gen),a
        ld hl,0
        ld (w3_lcnt),hl
        ld (w3_lk),a
        ld a,W3_LINES
        ld (w3_left),a
        IF W3_LOGS
        ld hl,W3_LOG
        ld (w3_lptr),hl
        ENDIF
        IF W3_CACHES
        ld (w3_frame),a
        ld a,2
        ld (w3_lag),a
        ld hl,W3_CACHE+4        ; every slot empty
        ld de,W3_CSIZE
        ld b,W3_CACHES
.ci:    ld (hl),$FF
        add hl,de
        djnz .ci
        ENDIF
        ld hl,W3_VC             ; every vertex old (generation 0)
        ld b,32
.c:     ld (hl),0
        inc l
        djnz .c
        ret

; ---------------------------------------------------------------------
; w3_begin: start a frame: target the buffer and erase the last frame
; drawn into it (W3_ERASE). CLEAR, REDRAW and XOR draw into scr_hi's
; screen (gx_screen: after fr_begin / db_begin on the 128K); SHADOW into
; W3_SHADOW. REDRAW keeps a log per screen ($40, $C0).
;@ w3_begin()
;@   clobbers AF BC DE HL
;@   stack 14
;@   sp guarded GX_GUARD
; ---------------------------------------------------------------------
w3_begin:
        IF W3_CACHES
        ld hl,w3_frame
        inc (hl)
        ENDIF
        IF W3_ERASE = 3
        ld hl,gx_view+1         ; the view's rows within the buffer: 0-127
        bit 7,(hl)
        jr z,$+4
        ld (hl),127
        inc hl
        inc hl
        bit 7,(hl)
        jr z,$+4
        ld (hl),127
        ld a,W3_SHADOW/256
        call gx_target
        xor a
        jp gx_clear_view
        ENDIF
        IF W3_ERASE = 0
        call gx_screen
        xor a
        jp gx_clear_view
        ENDIF
        IF W3_LOGS
        call gx_screen
        IF W3_ERASE = 1
        ld a,(scr_hi)
        rlca
        and 1                   ; log 0 for $40, 1 for $C0
        ELSE
        xor a
        ENDIF
        ld (w3_lk),a
        ld hl,W3_LOG
        or a
        jr z,$+5
        ld hl,W3_LOG+8*W3_LINES
        ld (w3_lptr),hl
        push hl
        ld hl,w3_lcnt
        add a,l
        ld l,a
        ld b,(hl)               ; the lines to erase
        ld (hl),0
        IF W3_ERASE = 1
        ld a,2                  ; clear mode
        ELSE
        ld a,1                  ; XOR
        ENDIF
        push bc
        call gx_set_mode
        pop bc
        pop hl
        inc b
        jr .e2
.e1:    push bc
        push hl
        call gx_line_clip
        pop hl
        ld bc,8
        add hl,bc
        pop bc
.e2:    djnz .e1
        ld a,W3_LINES
        ld (w3_left),a
        IF W3_ERASE = 1
        xor a                   ; draw in OR
        jp gx_set_mode
        ELSE
        ret
        ENDIF
        ENDIF

; ---------------------------------------------------------------------
; w3_end: the frame is drawn. SHADOW: copy the view from W3_SHADOW to
; the screen ($40) and target the screen; the other modes: nothing.
;@ w3_end()
;@   clobbers AF BC DE HL
;@   stack 4
; ---------------------------------------------------------------------
w3_end:
        IF W3_ERASE = 3
        ld a,W3_SHADOW/256
        ld e,$40
        call gx_copy_view
        ld a,$40
        jp gx_target
        ELSE
        ret
        ENDIF

; ---------------------------------------------------------------------
; w3_line: a line between i16 points (HL -> x0, y0, x1, y1), clipped to
; the view, in the current mode; logged for the erase (REDRAW, XOR:
; skipped when the log is full). For the game's own lines (sights,
; lasers) among the 3D ones.
;@ w3_line(HL=y:ptr)
;@   clobbers AF BC DE HL
;@   stack 8
; ---------------------------------------------------------------------
w3_line:
        IF W3_LOGS
        ld a,(w3_left)
        or a
        ret z                   ; the log is full
        push hl
        call .log
        pop hl
        ENDIF
        jp gx_line_clip
        IF W3_LOGS
.log:   ld a,(w3_left)          ; log HL's line (there is room)
        dec a
        ld (w3_left),a
        push hl
        ld a,(w3_lk)
        ld hl,w3_lcnt
        add a,l
        ld l,a
        inc (hl)
        pop hl
        ld de,(w3_lptr)
        ld bc,8
        ldir
        ld (w3_lptr),de
        ret
        ENDIF

; ---------------------------------------------------------------------
; w3_camera: look through the instance at IX (its position and axes).
;@ w3_camera(IX=cam:ptr)
;@   clobbers AF BC DE HL
;@   stack 2
; ---------------------------------------------------------------------
w3_camera:
        ld l,(ix+2)
        ld h,(ix+3)
        ld (w3_cam),hl
        ld l,(ix+4)
        ld h,(ix+5)
        ld (w3_cam+2),hl
        ld l,(ix+6)
        ld h,(ix+7)
        ld (w3_cam+4),hl
        push ix
        pop hl
        ld de,8
        add hl,de
        ld de,w3_c7
        jp w3_draw.r7n

; ---------------------------------------------------------------------
; w3_project: the world point at HL (x, y, z: i16) on the screen: B = x,
; C = y and NC when it is in front of the near plane and inside the
; view (carry otherwise). w3_t = the point in camera space (unless it
; is more than 16383 from the camera on an axis: carry).
;@ w3_project(HL=xyz:ptr) -> B=x:u8, C=y:u8, NC=visible:bool
;@   clobbers AF DE HL
;@   stack 10
; ---------------------------------------------------------------------
w3_project:
        push iy                 ; (the kernel's v2 is IYL)
        call .go
        pop iy
        ret
.go:    push hl
        ld hl,w3_c7
        call w3_draw.kload
        pop hl
        call w3_draw.tcalc
        ret c
        ld hl,(w3_t+4)
        ld a,h
        or a
        jp m,.no
        jr nz,.z
        bit 7,l
        jr z,.no                ; z < 128
.z:     call w3_draw.negz       ; DE = -z
        ld hl,(w3_t)
        call w3_draw.proj
        ld a,(w3_cx)
        add a,l
        ld b,a
        ld a,h
        adc a,0
        jr nz,.no
        ld hl,(w3_t+2)
        push bc
        call w3_draw.proj
        pop bc
        ld a,(w3_cy)
        sub l
        ld c,a
        ld a,0
        sbc a,h
        jr nz,.no
        ld hl,gx_view
        ld a,b
        cp (hl)
        jr c,.no
        inc hl
        ld a,c
        cp (hl)
        jr c,.no
        inc hl
        ld a,(hl)
        cp b
        jr c,.no
        inc hl
        ld a,(hl)
        cp c
        ret                     ; carry: below the view
.no:    scf
        ret

; ---------------------------------------------------------------------
; w3_period: the instance's (IX) update period (flags bits 1-2) from its
; apparent turn A (256ths of a radian an update: its own and the
; camera's, roughly): the longest of 1, 2, 4, 8 updates over which the
; turn moves its outline (the radius on the screen at its slot's last
; full draw; 0 without one, as that draw records) by at most w3_lag
; pixels. Between full
; draws w3_draw shifts the slot's lines with the centre and draws in
; full when the radius on the screen changes by more than w3_lag. No
; slot (flags bits 3-5 >= W3_CACHES): every update.
;@ w3_period(IX=inst:ptr, A=turn:u8)
;@   clobbers AF BC DE HL
;@   stack 2
; ---------------------------------------------------------------------
w3_period:
        IF W3_CACHES
        ld e,a
        ld a,(ix+26)
        rrca
        rrca
        rrca
        and 7
        cp W3_CACHES
        jr nc,.p0
        ld hl,W3_CACHE+4
        ld bc,W3_CSIZE
        inc a
        jr .ps1
.ps:    add hl,bc
.ps1:   dec a
        jr nz,.ps
        ld a,(hl)               ; lines ($FF: none: the next draw records,
        inc a                   ; this period only matters after it)
        jr z,.pr
        ld bc,6
        add hl,bc
        ld a,(hl)               ; the radius on the screen
.pr:    call mx_mul8u           ; H = the move an update (pixels)
        ld l,h
        ld h,0
        ld a,(w3_lag)
        ld e,a
        ld d,0
        ld b,d                  ; the period's log
.pl:    add hl,hl
        push hl
        or a
        sbc hl,de
        pop hl
        jr z,.pk
        jr nc,.pd
.pk:    inc b
        ld a,b
        cp 3
        jr c,.pl
.pd:    ld a,b
        add a,a
        ld b,a
        ld a,(ix+26)
        and $F9
        or b
        ld (ix+26),a
        ret
.p0:    ld a,(ix+26)
        and $F9
        ld (ix+26),a
        ENDIF
        ret

; ---------------------------------------------------------------------
; w3_draw: the instance at IX (a w3_inst) as seen from the camera. NZ
; when drawn (not culled: hidden, behind, beyond 16383 on an axis, or
; outside the view cone); w3_t = its position in camera space (unless
; hidden or too far); w3_stat = faces seen, edges drawn, vertices
; computed, edges cut at the near plane. Far away (z / 64 > radius) it
; is one dot.
;@ patch w3_draw.fs1 -> w3_draw.fsr
;@ patch w3_draw.fs2 -> w3_draw.fsr
;@ patch w3_draw.vs0 -> w3_draw.vk4 w3_draw.vk5 w3_draw.vk6 w3_draw.vk7
;@ patch w3_draw.vs1 -> w3_draw.vk4 w3_draw.vk5 w3_draw.vk6 w3_draw.vk7
;@ patch w3_draw.vs2 -> w3_draw.vk4 w3_draw.vk5 w3_draw.vk6 w3_draw.vk7
;@ patch w3_draw.sct -> w3_draw.s8
; (the shifts are entered part-way: their suffixes do the same)
;@ w3_draw(IX=inst:ptr) -> NZ=drawn:bool
;@   clobbers AF BC DE HL BC' HL'
;@   stack 20
; ---------------------------------------------------------------------
w3_draw:
        push iy
        call .body
        pop iy
        ret

.body:  ld hl,0
        ld (w3_stat),hl
        ld (w3_stat+2),hl
        bit 0,(ix+26)
        jp nz,.no               ; hidden
        ld hl,w3_c7
        call .kload
        push ix
        pop hl
        inc hl
        inc hl
        call .tcalc             ; w3_t
        jp c,.no
        ld l,(ix+0)             ; the object
        ld h,(ix+1)
        ld e,(hl)               ; vertices
        inc hl
        ld a,(hl)
        ld (w3_nf),a
        inc hl
        ld a,(hl)
        ld (w3_ne),a
        inc hl
        ld a,(hl)
        ld (w3_shift),a
        inc hl
        ld c,(hl)               ; radius
        inc hl
        ld a,(hl)
        ld (w3_oflag),a
        inc hl
        ld (w3_vp),hl
        ld d,0
        add hl,de
        add hl,de
        add hl,de
        ld (w3_fp),hl
        ld a,(w3_nf)
        ld e,a
        add hl,de
        add hl,de
        add hl,de
        add hl,de
        add hl,de
        ld (w3_ep),hl
        ld l,c                  ; rw = radius << shift
        ld h,0
        ld a,(w3_shift)
        or a
        jr z,.rw
        ld b,a
.rs:    add hl,hl
        djnz .rs
.rw:    ld (w3_rw),hl
        ld de,(w3_t+4)          ; behind: z + rw <= 128
        add hl,de
        ld de,129
        or a
        sbc hl,de
        jp m,.no
        ld hl,(w3_rw)           ; outside the cone: |x| - z >= 2 rw
        add hl,hl
        ex de,hl
        ld hl,(w3_t)
        call .cone
        jp nc,.no
        ld hl,(w3_t+2)
        call .cone
        jp nc,.no
        ld hl,(w3_t+4)          ; far: z / 64 > rw
        bit 7,h
        jr nz,.near_
        add hl,hl
        add hl,hl
        ld a,(w3_rw+1)
        or a
        jr nz,.near_
        ld a,(w3_rw)
        cp h
        jr nc,.near_
        ld hl,(w3_t+4)
        call .negz              ; one dot at T
        ld hl,(w3_t)
        call .proj
        ld a,(w3_cx)
        add a,l
        ld (w3_ln),a
        ld (w3_ln+4),a
        ld a,h
        adc a,0
        ld (w3_ln+1),a
        ld (w3_ln+5),a
        ld hl,(w3_t+2)
        call .proj
        ld a,(w3_cy)
        sub l
        ld (w3_ln+2),a
        ld (w3_ln+6),a
        ld a,0
        sbc a,h
        ld (w3_ln+3),a
        ld (w3_ln+7),a
        ld hl,w3_ln
        call w3_line
        jp .yes

.near_:
        IF W3_CACHES
        call .cache             ; Z: redrawn from the slot
        jp z,.yes
        ENDIF
        IF W3_PLANETS
        ld a,(w3_oflag)
        and 2
        jp nz,.planet
        ENDIF
        ; M = C7 R7 / 128 and its transpose (the kernel holds C7)
        push ix
        pop hl
        ld de,8
        add hl,de
        ld de,w3_a7
        call .r7n
        ld hl,w3_a7
        call .kvec
        ld de,w3_m
        ld bc,w3_mt
        call .mcol
        ld hl,w3_a7+3
        call .kvec
        ld de,w3_m+1
        ld bc,w3_mt+3
        call .mcol
        ld hl,w3_a7+6
        call .kvec
        ld de,w3_m+2
        ld bc,w3_mt+6
        call .mcol
        ; a: T >> a in bytes
        ld hl,w3_t
        call .big3
        ld (w3_a),a
        ld hl,w3_t
        ld de,w3_tp
        call .sc3
        ld a,(w3_oflag)
        rra
        jp c,.allf
        ; the camera in object space: -(M^T T'), then >> b
        ld hl,w3_mt
        call .kload
        ld hl,w3_tp
        call .kvec
        ld hl,(w3_s)
        call .neg
        ld (w3_s),hl
        ld hl,(w3_s+2)
        call .neg
        ld (w3_s+2),hl
        ld hl,(w3_s+4)
        call .neg
        ld (w3_s+4),hl
        ld hl,w3_s
        call .big3
        ld (w3_b),a
        ld hl,w3_s
        ld de,w3_cc
        call .sc3
        ld a,(w3_cc)            ; the face kernel's row: the camera
        xor $80
        ld (.p20+1),a
        ld (.q20+1),a
        ld a,(w3_cc+1)
        xor $80
        ld (.p21+1),a
        ld (.q21+1),a
        ld a,(w3_cc+2)
        xor $80
        ld (.p22+1),a
        ld (.q22+1),a
        ; e = 7 + shift - a - b
        ld a,(w3_shift)
        add a,7
        ld hl,w3_a
        sub (hl)
        ld hl,w3_b
        sub (hl)
        ld b,a
        jp p,.epos
        neg                     ; d >> -e
        ld b,a
        ld a,1
        jr .eset
.epos:  xor a                   ; (lhs - 1) >> e
.eset:  ld (w3_eneg),a
        ld a,14
        sub b
        add a,a
        add a,a
        ld l,a
        ld h,0
        ld de,.fsr
        add hl,de
        ld (.fs1+1),hl
        ld (.fs2+1),hl
        ; the faces
        ld hl,(w3_fp)
        ld a,(w3_nf)
        or a
        jp z,.edges
        ld b,a
        ld c,0
.face:  push bc
        ld a,(hl)
        xor $80
        ld b,a
        inc hl
        ld a,(hl)
        xor $80
        ld c,a
        inc hl
        ld a,(hl)
        xor $80
        ld iyl,a
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        push hl
        push de
        call .krow2             ; DE = n . cam
        pop hl                  ; d
        ld a,(w3_eneg)
        or a
        jr nz,.fneg
        ex de,hl
        dec hl
.fs1:   call 0                  ; (lhs - 1) >> e
        call .scmp
        ccf                     ; >= d: seen
        jr .fset
.fneg:
.fs2:   call 0                  ; d >> -e
        call .scmp              ; < lhs: seen
.fset:  sbc a,a
        and 1
        pop hl
        pop bc
        push hl
        ld h,W3_VARS/256
        ld l,c
        ld (hl),a
        ld hl,w3_stat
        add a,(hl)
        ld (hl),a
        pop hl
        inc c
        djnz .face
        jr .edges
.allf:  ld a,(w3_nf)
        ld (w3_stat),a
.edges: ; the vertices: V = T + (M v) >> (7 - shift)
        ld hl,w3_m
        call .kload
        ld a,(w3_shift)         ; the shift's routine: k = 7 - shift
        ld e,a
        ld d,0
        ld hl,.vks
        add hl,de
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ld (.vs0+1),hl
        ld (.vs1+1),hl
        ld (.vs2+1),hl
        ld hl,w3_gen
        inc (hl)
        jr nz,.gen
        ld (hl),1
        ld hl,W3_VC             ; generation 0 again: every entry old
        ld b,32
.gc:    ld (hl),0
        inc l
        djnz .gc
.gen:   ld hl,(w3_ep)
        ld a,(w3_ne)
        or a
        jr z,.yes
        ld b,a
        ld a,(w3_oflag)
        rra
        jr c,.eall
.edge:  ld e,(hl)               ; v0
        inc hl
        ld d,(hl)               ; v1
        inc hl
        ld a,(hl)               ; f0
        inc hl
        ld c,(hl)               ; f1
        inc hl
        inc a
        jr z,.ed2               ; no face: always
        push hl
        dec a
        ld h,W3_VARS/256
        ld l,a
        ld a,(hl)
        ld l,c
        or (hl)
        pop hl
        jr z,.en
.ed2:   push hl
        push bc
        call .line
        pop bc
        pop hl
.en:    djnz .edge
.yes:   or 1                    ; NZ: drawn
        ret
.no:    xor a                   ; Z: culled
        ret
.eall:  ld e,(hl)               ; every edge (ALL_EDGES)
        inc hl
        ld d,(hl)
        inc hl
        inc hl
        inc hl
        push hl
        push bc
        call .line
        pop bc
        pop hl
        djnz .eall
        jr .yes

        IF W3_CACHES
; .cache: with a period (flags bits 1-2) and a slot (bits 3-5 <
; W3_CACHES): Z when the slot's lines were redrawn, shifted by the
; centre's move on the screen (the slot recorded by this instance and
; object within the period, not due, the radius on the screen within
; w3_lag of the recorded one); else NZ to draw, recording into the slot
; when the centre is in front (else the slot is emptied).
.cache: xor a
        ld (w3_cached),a
        ld (w3_rec+1),a         ; not recording
        ld a,(ix+26)
        and 6
        jr z,.cnz               ; every update
        rrca
        ld b,a
        ld a,1
.cm:    add a,a
        djnz .cm
        dec a
        ld (w3_cper),a          ; 2^period - 1
        ld c,a
        ld a,(ix+26)
        rrca
        rrca
        rrca
        and 7
        cp W3_CACHES
        jr nc,.cnz              ; no such slot
        ld b,a
        ld a,(w3_frame)         ; due: (update + slot) & (period - 1) = 0
        add a,b
        and c
        ld a,1
        jr z,$+3
        dec a
        ld (w3_cdue),a
        ld hl,W3_CACHE
        ld de,W3_CSIZE
        inc b
        jr .cs1
.cs:    add hl,de
.cs1:   djnz .cs
        ld (w3_cslot),hl
        ld de,(w3_t+4)          ; the centre in front: z >= 128
        ld a,d
        or a
        jp m,.cinv
        jr nz,.cf
        bit 7,e
        jr nz,.cf
.cinv:  inc hl                  ; no record: the slot emptied
        inc hl
        inc hl
        inc hl
        ld (hl),$FF
.cnz:   or 1
        ret
.cf:    ex de,hl
        call .negz              ; DE = -z
        push de
        ld hl,(w3_t)
        call .proj
        ld a,(w3_cx)
        add a,l
        ld l,a
        ld a,h
        adc a,0
        ld h,a
        ld (w3_csx),hl
        pop de
        push de
        ld hl,(w3_t+2)
        call .proj
        ld a,(w3_cy)
        sub l
        ld l,a
        ld a,0
        sbc a,h
        ld h,a
        ld (w3_csy),hl
        pop de
        ld hl,(w3_rw)
        call .pq                ; the radius on the screen
        ld a,h
        or a
        ld a,l
        jr z,$+4
        ld a,255
        ld (w3_cr),a
        ld a,(w3_cdue)
        or a
        jr nz,.crec
        ld hl,(w3_cslot)        ; the slot this instance's, within the
        push ix                 ; period and the lag?
        pop de
        ld a,(hl)
        cp e
        jr nz,.crec
        inc hl
        ld a,(hl)
        cp d
        jr nz,.crec
        inc hl
        ld a,(hl)
        cp (ix+0)
        jr nz,.crec
        inc hl
        ld a,(hl)
        cp (ix+1)
        jr nz,.crec
        inc hl
        ld a,(hl)               ; lines ($FF: none)
        inc a
        jr z,.crec
        inc hl
        ld a,(w3_frame)         ; updates since: within the period
        sub (hl)
        ld b,a
        ld a,(w3_cper)
        cp b
        jr c,.crec
        ld de,5
        add hl,de
        ld a,(w3_cr)            ; the radius within the lag
        sub (hl)
        jr nc,$+4
        neg
        ld b,a
        ld a,(w3_lag)
        cp b
        jr nc,.replay
.crec:  ld hl,(w3_cslot)        ; record: owner, object, no lines yet,
        push ix                 ; the update, centre, radius
        pop de
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld a,(ix+0)
        ld (hl),a
        inc hl
        ld a,(ix+1)
        ld (hl),a
        inc hl
        ld (hl),0
        inc hl
        ld a,(w3_frame)
        ld (hl),a
        inc hl
        ld de,(w3_csx)
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld de,(w3_csy)
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld a,(w3_cr)
        ld (hl),a
        ld hl,(w3_cslot)
        ld (w3_rec),hl
        or 1
        ret
.replay:
        ld a,1
        ld (w3_cached),a
        ld hl,(w3_cslot)
        ld de,4
        add hl,de
        ld a,(hl)               ; lines
        ld (w3_stat+1),a
        or a
        ret z
        ld b,a
        inc hl
        inc hl
        ld e,(hl)               ; the shift: centre - recorded centre
        inc hl
        ld d,(hl)
        inc hl
        push hl
        ld hl,(w3_csx)
        or a
        sbc hl,de
        ld (w3_cdx),hl
        pop hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        push hl
        ld hl,(w3_csy)
        or a
        sbc hl,de
        ld (w3_cdy),hl
        pop hl
        ld de,7
        add hl,de               ; the lines
.rl:    push bc
        ld de,w3_ln
        ld bc,(w3_cdx)
        call .rsh
        ld bc,(w3_cdy)
        call .rsh
        ld bc,(w3_cdx)
        call .rsh
        ld bc,(w3_cdy)
        call .rsh
        push hl
        ld hl,w3_ln
        call w3_line
        pop hl
        pop bc
        djnz .rl
        xor a                   ; Z: done
        ret
; .rsh: the word at HL + BC to DE (both advanced).
.rsh:   ld a,(hl)
        add a,c
        ld (de),a
        inc hl
        inc de
        ld a,(hl)
        adc a,b
        ld (de),a
        inc hl
        inc de
        ret
; .rec: w3_ln into the slot being recorded (full: the slot emptied).
.rec:   ld hl,(w3_rec)
        ld de,4
        add hl,de
        ld a,(hl)
        cp W3_CLINES
        jr nc,.rov
        inc (hl)
        ld e,a
        ld d,0
        ex de,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,de
        ld de,12
        add hl,de
        ex de,hl
        ld hl,w3_ln
        ld bc,8
        ldir
        ret
.rov:   ld (hl),$FF
        ret
        ENDIF

        IF W3_PLANETS
; .planet: a circle of the radius around the centre (z >= 128): 16
; lines between the points at multiples of 22.5 degrees, each offset
; (r x m) >> 7 for m = 0, 49, 91, 118, 127 (mx_sin's), through w3_line.
.planet:
        ld de,(w3_t+4)
        ld a,d
        or a
        jp m,.yes
        jr nz,.pf
        bit 7,e
        jp z,.yes
.pf:    ex de,hl
        call .negz
        push de
        ld hl,(w3_t)
        call .proj
        ld a,(w3_cx)
        add a,l
        ld l,a
        ld a,h
        adc a,0
        ld h,a
        ld (w3_pu),hl           ; the centre
        pop de
        push de
        ld hl,(w3_t+2)
        call .proj
        ld a,(w3_cy)
        sub l
        ld l,a
        ld a,0
        sbc a,h
        ld h,a
        ld (w3_pv),hl
        pop de
        ld hl,(w3_rw)
        call .pq
        ld (w3_te),hl           ; r
        ld hl,0
        ld (w3_q),hl            ; U0 = 0
        ld hl,.pm
        ld de,w3_q+2
        ld b,4
.pu1:   push bc
        push hl
        push de
        ld a,(hl)
        ld bc,(w3_te)
        call mx_mul16x8u        ; A:HL = r m
        add hl,hl               ; >> 7: A:H
        rla
        pop de
        ex de,hl
        ld (hl),d
        inc hl
        ld (hl),a
        inc hl
        ex de,hl
        pop hl
        inc hl
        pop bc
        djnz .pu1
        ld a,(.pk)              ; the first point
        call .ppt
        ld hl,.pk+1
        ld b,16
.pl:    push bc
        push hl
        ld hl,(w3_ln+4)         ; the last point to the line's start
        ld (w3_ln),hl
        ld hl,(w3_ln+6)
        ld (w3_ln+2),hl
        pop hl
        ld a,(hl)
        inc hl
        push hl
        call .ppt
        call .cpl
        pop hl
        pop bc
        djnz .pl
        jp .yes
; .ppt: the point for table byte A (bits 0-2 the cosine's offset, 3 its
; sign, 4-6 the sine's, 7 its sign) to w3_ln + 4: (cx + c, cy - s).
.ppt:   ld c,a
        and 7
        call .pu
        bit 3,c
        call nz,.neg
        ld de,(w3_pu)
        add hl,de
        ld (w3_ln+4),hl
        ld a,c
        rrca
        rrca
        rrca
        rrca
        and 7
        call .pu
        bit 7,c
        call z,.neg
        ld de,(w3_pv)
        add hl,de
        ld (w3_ln+6),hl
        ret
; .pu: HL = U[A].
.pu:    add a,a
        add a,W3_QL
        ld l,a
        ld h,W3_VARS/256
        ld a,(hl)
        inc l
        ld h,(hl)
        ld l,a
        ret
.pm:    db 49,91,118,127
; k = 0..15 and 0 again: cos 16k, sin 16k (256ths of a turn).
.pk:    db $04,$13,$22,$31,$40,$39,$2A,$1B,$0C,$9B,$AA,$B9,$C0,$B1,$A2,$93,$04
        ENDIF

; .vks: the routines .vs0-.vs2 call for shift 0-7 (HL >>= 7 - shift).
.vks:   dw .vk7,.vk6,.vk5,.vk4,.vk3,.vk2,.vk1,.vk0
; HL >>= 7, 6, 5 (arithmetic): 24 bits rotated left 1-3 times, the top
; two bytes kept.
.vk7:   ld a,h
        rla
        sbc a,a
        add hl,hl
        rla
        ld l,h
        ld h,a
        ret
.vk6:   ld a,h
        rla
        sbc a,a
        add hl,hl
        rla
        add hl,hl
        rla
        ld l,h
        ld h,a
        ret
.vk5:   ld a,h
        rla
        sbc a,a
        add hl,hl
        rla
        add hl,hl
        rla
        add hl,hl
        rla
        ld l,h
        ld h,a
        ret
; HL >>= 4 .. 1, entered part-way (.vk0: no shift).
.vk4:   sra h
        rr l
.vk3:   sra h
        rr l
.vk2:   sra h
        rr l
.vk1:   sra h
        rr l
.vk0:   ret

; .line: the edge from vertex E to vertex D.
.line:  ld hl,w3_stat+1
        inc (hl)
        push de
        ld a,e
        call .vert
        pop de
        push de
        ld a,d
        call .vert
        pop de
        ld h,W3_VC/256          ; in front: e0 * 2 + e1
        ld a,e
        or VC_FR
        ld l,a
        ld a,(hl)
        add a,a
        ld c,a
        ld a,d
        or VC_FR
        ld l,a
        ld a,c
        or (hl)
        cp 3
        jr z,.both
        or a
        ret z                   ; both behind
        ld hl,w3_stat+3
        inc (hl)
        cp 2
        jr z,.f0
        ld a,d                  ; e0 behind: (cut, e1)
        ld (w3_nq+1),a          ; the end in front
        ld a,e
        ld (w3_nq),a            ; the end behind
        ld hl,w3_ln
        call .cut
        ld a,(w3_nq+1)
        ld de,w3_ln+4
        jr .cp1
.f0:    ld a,e                  ; e1 behind: (e0, cut)
        ld (w3_nq+1),a
        ld a,d
        ld (w3_nq),a
        ld hl,w3_ln+4
        call .cut
        ld a,(w3_nq+1)
        ld de,w3_ln
        jr .cp1
.both:
        IF W3_LOGS = 0
        IF W3_CACHES
        ld a,(w3_rec+1)         ; recording: by w3_ln
        or a
        jr nz,.both2
        ENDIF
        ld a,e                  ; both ends within the view: straight
        or VC_IN                ; to gx_line (no log to keep)
        ld l,a
        ld a,d
        or VC_IN
        ld c,a
        ld a,(hl)
        ld l,c
        and (hl)
        jr z,.both2
        ld a,e
        or VC_XL
        ld l,a
        ld b,(hl)               ; x0
        ld a,e
        or VC_YL
        ld l,a
        ld c,(hl)               ; y0
        ld a,d
        or VC_XL
        ld l,a
        ld a,(hl)               ; x1
        set 7,l                 ; VC_XL -> VC_YL
        res 6,l
        ld e,(hl)               ; y1
        ld d,a
        ld h,b
        ld l,c
        jp gx_line
.both2:
        ENDIF
        push de
        ld a,e
        ld de,w3_ln
        call .cp4
        pop de
        ld a,d
        ld de,w3_ln+4
.cp1:   call .cp4
.cpl:
        IF W3_CACHES
        ld a,(w3_rec+1)
        or a
        call nz,.rec
        ENDIF
        ld hl,w3_ln
        jp w3_line
; .cp4: vertex A's screen x, y (i16) to DE.
.cp4:   ld h,W3_VC/256
        or VC_XL
        ld l,a
        ld c,a
        ld a,(hl)
        ld (de),a
        inc de
        set 5,l                 ; VC_XH
        ld a,(hl)
        ld (de),a
        inc de
        ld a,c
        xor VC_XL^VC_YL
        ld l,a
        ld a,(hl)
        ld (de),a
        inc de
        set 5,l                 ; VC_YH
        ld a,(hl)
        ld (de),a
        ret

; .vert: vertex A into the cache (W3_VC's arrays), unless it is this
; instance's already: in front, V (camera space), screen x, y (i16),
; within gx_view (without a line log only). IYH = the vertex.
.vert:  ld l,a                  ; VC_GEN
        ld h,W3_VC/256
        ld a,(w3_gen)
        cp (hl)
        ret z
        ld (hl),a
        ld a,l
        ld iyh,a
        ld hl,w3_stat+2
        inc (hl)
        ld c,a
        add a,a
        add a,c
        ld hl,(w3_vp)
        add a,l
        ld l,a
        jr nc,$+3
        inc h
        call .kvec              ; M v
        ld hl,(w3_s+4)          ; V = T + (M v) >> (7 - shift)
.vs2:   call 0
        ld de,(w3_t+4)
        add hl,de
        ld a,iyh
        or VC_VZL
        ld e,a
        ld d,W3_VC/256+1
        ld a,l
        ld (de),a
        set 5,e                 ; VC_VZH
        ld a,h
        ld (de),a
        push hl                 ; z
        ld hl,(w3_s)
.vs0:   call 0
        ld de,(w3_t)
        add hl,de
        ld a,iyh                ; VC_VXL
        ld e,a
        ld d,W3_VC/256+1
        ld a,l
        ld (de),a
        set 5,e                 ; VC_VXH
        ld a,h
        ld (de),a
        push hl                 ; x
        ld hl,(w3_s+2)
.vs1:   call 0
        ld de,(w3_t+2)
        add hl,de
        ld a,iyh
        or VC_VYL
        ld e,a
        ld d,W3_VC/256+1
        ld a,l
        ld (de),a
        set 5,e                 ; VC_VYH
        ld a,h
        ld (de),a
        pop bc                  ; x
        pop de                  ; z
        push hl                 ; y
        ld a,iyh                ; in front: z >= 128
        or VC_FR
        ld l,a
        ld h,W3_VC/256
        ld a,d
        or a
        jp m,.back
        jr nz,.front
        bit 7,e
        jp z,.back
.front: ld (hl),1
        xor a                   ; DE = -z
        sub e
        ld e,a
        sbc a,a
        sub d
        ld d,a
        ld h,b                  ; x
        ld l,c
        bit 7,h
        jr nz,.xn
        call .pq
        ld a,(w3_cx)
        add a,l
        ld c,a
        ld a,h
        adc a,0
        jr .xs
.xn:    call .neg
        call .pq
        ld a,(w3_cx)
        sub l
        ld c,a
        ld a,0
        sbc a,h
.xs:    ld b,a                  ; BC = screen x
        ld a,iyh
        or VC_XL
        ld l,a
        ld h,W3_VC/256
        ld (hl),c
        set 5,l                 ; VC_XH
        ld (hl),b
        pop hl                  ; y
        push bc
        bit 7,h
        jr nz,.yn
        call .pq
        ld a,(w3_cy)
        sub l
        ld c,a
        ld a,0
        sbc a,h
        jr .ys
.yn:    call .neg
        call .pq
        ld a,(w3_cy)
        add a,l
        ld c,a
        ld a,h
        adc a,0
.ys:    ld b,a                  ; BC = screen y
        ld a,iyh
        or VC_YL
        ld l,a
        ld h,W3_VC/256
        ld (hl),c
        set 5,l                 ; VC_YH
        ld (hl),b
        pop de                  ; screen x
        IF W3_LOGS = 0
        ld a,iyh                ; within gx_view: x, y bytes inside it
        or VC_IN
        ld l,a
        ld a,d
        or b
        jr nz,.out              ; a high byte set
        push hl
        ld hl,gx_view
        ld a,e
        cp (hl)
        jr c,.out2              ; x < vx0
        inc l
        ld a,c
        cp (hl)
        jr c,.out2              ; y < vy0
        inc l
        ld a,(hl)
        cp e
        jr c,.out2              ; x > vx1
        inc l
        ld a,(hl)
        cp c
        jr c,.out2              ; y > vy1
        pop hl
        ld (hl),1
        ret
.out2:  pop hl
.out:   ld (hl),0
        ENDIF
        ret
.back:  ld (hl),0
        pop hl                  ; (y)
        ret

; .negz: DE = -HL.
.negz:  xor a
        sub l
        ld e,a
        sbc a,a
        sub h
        ld d,a
        ret

; .proj: HL = c * 128 / z towards zero, at most 32512 (DE = -z, z =
; 128..32767).
.proj:  bit 7,h
        jr z,.pq
        call .neg
        call .pq
        jp .neg
; .pq: HL = |c| * 128 / z (HL = |c|, 0..32768), at most 32512: seven
; restoring steps when |c| < z, eight when |c| < 2z, else sixteen.
.pq:    ld a,l
        add a,e
        ld a,h
        adc a,d
        jr c,.pq8               ; |c| >= z
        xor a                   ; R = |c|, seven zero bits
        rept 7
        rla
        adc hl,hl
        add hl,de
        jr c,$+4
        sbc hl,de
        endr
        rla
        ld l,a
        ld h,0
        ret
.pq8:   ld a,l
        rrca
        and $80
        ld c,a                  ; the dividend's low byte: (|c| << 7) & 255
        srl h
        rr l                    ; |c| >> 1: R
        ld a,l
        add a,e
        ld a,h
        adc a,d
        jr c,.slow              ; R >= z: quotient >= 256
        ld a,c
        rept 8
        rla
        adc hl,hl
        add hl,de
        jr c,$+4
        sbc hl,de
        endr
        rla
        ld l,a
        ld h,0
        ret
.slow:  ld a,l
        ld l,h
        ld h,0
        rept 8
        rla
        adc hl,hl
        add hl,de
        jr c,$+4
        sbc hl,de
        endr
        rla
        ld b,a
        ld a,c
        rept 8
        rla
        adc hl,hl
        add hl,de
        jr c,$+4
        sbc hl,de
        endr
        rla
        ld l,a
        ld h,b
        ld a,b
        cp $7F
        ret c
        ld hl,$7F00             ; 32512
        ret
.neg:   xor a                   ; HL = -HL
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        ret
.abs:   bit 7,h
        ret z
        jr .neg

; .big3: A = the shifts (0-8) that bring the three words at HL below
; 128 in size (each within -32767..32767).
.big3:  ld bc,0
        ld d,3
.bg1:   push hl
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        call .abs
        ld a,l
        or c
        ld c,a
        ld a,h
        or b
        ld b,a
        pop hl
        inc hl
        inc hl
        dec d
        jr nz,.bg1
        xor a
        or b
        jr nz,.bgh
        bit 7,c
        ret z                   ; 0
        inc a
        ret                     ; 1
.bgh:   ld a,1                  ; the bits of B, plus one
.bgl:   inc a
        srl b
        jr nz,.bgl
        ret
; .sc3: the three words at HL >> A (0-8) as bytes at DE: each shifted
; left 8 - A times (.s8 entered part-way), its high byte kept.
.sc3:   push hl
        ld c,a
        ld b,0
        ld hl,.s8
        add hl,bc
        ld (.sct+1),hl
        pop hl
        ld b,3
.scl:   ld a,(hl)
        inc hl
        push hl
        ld h,(hl)
        ld l,a
.sct:   call .s8
        ld a,h
        ld (de),a
        inc de
        pop hl
        inc hl
        djnz .scl
        ret
.s8:
        rept 8
        add hl,hl
        endr
        ret

; .scmp: carry when HL < DE (signed). Clobbers D, HL.
.scmp:  ld a,h
        xor $80
        ld h,a
        ld a,d
        xor $80
        ld d,a
        or a
        sbc hl,de
        ret
.fsr:
        rept 14
        sra h
        rr l
        endr
        ret

; .cone: NC when |HL| - z >= DE (outside the cone): HL = x or y.
.cone:  call .abs
        ld bc,(w3_t+4)
        or a
        sbc hl,bc
        jp m,.cin
        or a
        sbc hl,de
        ret
.cin:   scf
        ret

; .mcol: column j of M from w3_s (DE = M[0][j], BC = M^T[j][0]).
.mcol:  ld hl,(w3_s)
        call .r7
        ld (de),a
        ld (bc),a
        inc bc
        inc de
        inc de
        inc de
        ld hl,(w3_s+2)
        call .r7
        ld (de),a
        ld (bc),a
        inc bc
        inc de
        inc de
        inc de
        ld hl,(w3_s+4)
        call .r7
        ld (de),a
        ld (bc),a
        ret

; .r7n: nine fx14 words (HL) to s0.7 bytes (DE).
.r7n:   ld b,9
.r7l:   ld c,(hl)
        inc hl
        ld a,(hl)
        inc hl
        call .r7a
        ld (de),a
        inc de
        djnz .r7l
        ret

; .r7: A = (HL + 64) >> 7 within -127..127, that is 2h + bits 7 and 6
; of l (L clobbered); .r7a: the same for A = h, C = l (C clobbered).
.r7:    ld a,h
        add a,$40
        jp m,.r7c               ; beyond +-16383: clamped by the sign
        sub $40
        sla l
        rla
        sla l
        adc a,0
        jp pe,.r7p              ; 128
        cp $80
        ret nz
        inc a                   ; -128 -> -127
        ret
.r7a:   add a,$40
        jp m,.r7c
        sub $40
        sla c
        rla
        sla c
        adc a,0
        jp pe,.r7p
        cp $80
        ret nz
        inc a
        ret
.r7c:   sub $40
        rla
        ld a,127
        ret nc
        ld a,$81
        ret
.r7p:   ld a,127
        ret

; .tcalc: HL -> a world point (i16 x 3): w3_t = it in camera space
; (the kernel holding C7); carry when beyond 16383 on an axis, of the
; camera or in camera space.
.tcalc: ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        push hl
        ex de,hl
        ld de,(w3_cam)
        call .d1
        pop hl
        ret c
        ld (w3_dv),a
        ld a,c
        ld (w3_dv+3),a
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        push hl
        ex de,hl
        ld de,(w3_cam+2)
        call .d1
        pop hl
        ret c
        ld (w3_dv+1),a
        ld a,c
        ld (w3_dv+4),a
        ld e,(hl)
        inc hl
        ld d,(hl)
        ex de,hl
        ld de,(w3_cam+4)
        call .d1
        ret c
        ld (w3_dv+2),a
        ld a,c
        ld (w3_dv+5),a
        ld hl,w3_dv+3
        call .kvec              ; C7 (D & 127)
        ld de,(w3_s)
        call .s7
        ld (w3_t),hl
        ld de,(w3_s+2)
        call .s7
        ld (w3_t+2),hl
        ld de,(w3_s+4)
        call .s7
        ld (w3_t+4),hl
        ld hl,w3_dv
        call .kvec              ; C7 (D >> 7)
        ld hl,w3_t
        ld de,w3_s
        ld b,3
.ta:    push bc
        ld a,(de)
        add a,(hl)
        ld c,a
        inc de
        inc hl
        ld a,(de)
        adc a,(hl)
        ld b,a                  ; T = hi + lo >> 7
        inc de
        dec hl
        ld (hl),c
        inc hl
        ld (hl),b
        inc hl
        push hl
        ld hl,16383             ; |T| <= 16383
        add hl,bc
        ld bc,32767
        or a
        sbc hl,bc
        pop hl
        pop bc
        ccf
        ret c
        djnz .ta
        ret
; .d1: D = HL - DE: A = D >> 7, C = D & 127; carry when beyond 16383.
.d1:    or a
        sbc hl,de
        jp pe,.dout
        ld a,h
        add a,$40
        jp m,.dout
        ld a,l
        and $7F
        ld c,a
        ld a,l
        rla
        ld a,h
        rla
        and a
        ret
.dout:  scf
        ret
.s7:    ld a,e                  ; HL = DE >> 7
        rla
        ld a,d
        rla
        ld l,a
        sbc a,a
        ld h,a
        ret

; The kernel: w3_s = C v, C (3 x 3, s0.7) patched by .kload, v (3 x i8)
; given to .kvec (v0, v1 biased in B, C, v2 in IYL). Each product c v =
; f(c + v) - f(c - v), f(n) = n^2 / 4 (MX_QSQ), the operands biased by
; 128.
.kvec:  ld a,(hl)
        xor $80
        ld b,a
        inc hl
        ld a,(hl)
        xor $80
        ld c,a
        inc hl
        ld a,(hl)
        xor $80
        ld iyl,a
.krow0:
        ld a,b
.p00:   add a,0                 ; v0 + c00 (+256)
        ld l,a
        ld h,MX_QSQ/256
        jr nc,$+3
        inc h
        ld e,(hl)               ; f(c + v)
        inc h
        inc h
        ld d,(hl)
.q00:   ld a,0                  ; c00 + 128
        sub b
        ld l,a
        ld h,MX_QSQ/256+1
        jr nc,$+3
        dec h
        ld a,e
        sub (hl)                ; - f(c - v)
        ld e,a
        inc h
        inc h
        ld a,d
        sbc a,(hl)
        ld d,a
        ld a,c
.p01:   add a,0                 ; v1 + c01 (+256)
        ld l,a
        ld h,MX_QSQ/256
        jr nc,$+3
        inc h
        ld a,e
        add a,(hl)              ; + f(c + v)
        ld e,a
        inc h
        inc h
        ld a,d
        adc a,(hl)
        ld d,a
.q01:   ld a,0                  ; c01 + 128
        sub c
        ld l,a
        ld h,MX_QSQ/256+1
        jr nc,$+3
        dec h
        ld a,e
        sub (hl)                ; - f(c - v)
        ld e,a
        inc h
        inc h
        ld a,d
        sbc a,(hl)
        ld d,a
        ld a,iyl                ; v2 + 128
.p02:   add a,0                 ; + c02 + 128
        ld l,a
        ld h,MX_QSQ/256
        jr nc,$+3
        inc h
        ld a,e
        add a,(hl)              ; + f(c + v)
        ld e,a
        inc h
        inc h
        ld a,d
        adc a,(hl)
        ld d,a
.q02:   ld a,0                  ; c02 + 128
        sub iyl                 ; - (v2 + 128)
        ld l,a
        ld h,MX_QSQ/256+1
        jr nc,$+3
        dec h
        ld a,e
        sub (hl)                ; - f(c - v)
        ld e,a
        inc h
        inc h
        ld a,d
        sbc a,(hl)
        ld d,a
        ld (w3_s+0),de
.krow1:
        ld a,b
.p10:   add a,0                 ; v0 + c10 (+256)
        ld l,a
        ld h,MX_QSQ/256
        jr nc,$+3
        inc h
        ld e,(hl)               ; f(c + v)
        inc h
        inc h
        ld d,(hl)
.q10:   ld a,0                  ; c10 + 128
        sub b
        ld l,a
        ld h,MX_QSQ/256+1
        jr nc,$+3
        dec h
        ld a,e
        sub (hl)                ; - f(c - v)
        ld e,a
        inc h
        inc h
        ld a,d
        sbc a,(hl)
        ld d,a
        ld a,c
.p11:   add a,0                 ; v1 + c11 (+256)
        ld l,a
        ld h,MX_QSQ/256
        jr nc,$+3
        inc h
        ld a,e
        add a,(hl)              ; + f(c + v)
        ld e,a
        inc h
        inc h
        ld a,d
        adc a,(hl)
        ld d,a
.q11:   ld a,0                  ; c11 + 128
        sub c
        ld l,a
        ld h,MX_QSQ/256+1
        jr nc,$+3
        dec h
        ld a,e
        sub (hl)                ; - f(c - v)
        ld e,a
        inc h
        inc h
        ld a,d
        sbc a,(hl)
        ld d,a
        ld a,iyl                ; v2 + 128
.p12:   add a,0                 ; + c12 + 128
        ld l,a
        ld h,MX_QSQ/256
        jr nc,$+3
        inc h
        ld a,e
        add a,(hl)              ; + f(c + v)
        ld e,a
        inc h
        inc h
        ld a,d
        adc a,(hl)
        ld d,a
.q12:   ld a,0                  ; c12 + 128
        sub iyl                 ; - (v2 + 128)
        ld l,a
        ld h,MX_QSQ/256+1
        jr nc,$+3
        dec h
        ld a,e
        sub (hl)                ; - f(c - v)
        ld e,a
        inc h
        inc h
        ld a,d
        sbc a,(hl)
        ld d,a
        ld (w3_s+2),de
.krow2:
        ld a,b
.p20:   add a,0                 ; v0 + c20 (+256)
        ld l,a
        ld h,MX_QSQ/256
        jr nc,$+3
        inc h
        ld e,(hl)               ; f(c + v)
        inc h
        inc h
        ld d,(hl)
.q20:   ld a,0                  ; c20 + 128
        sub b
        ld l,a
        ld h,MX_QSQ/256+1
        jr nc,$+3
        dec h
        ld a,e
        sub (hl)                ; - f(c - v)
        ld e,a
        inc h
        inc h
        ld a,d
        sbc a,(hl)
        ld d,a
        ld a,c
.p21:   add a,0                 ; v1 + c21 (+256)
        ld l,a
        ld h,MX_QSQ/256
        jr nc,$+3
        inc h
        ld a,e
        add a,(hl)              ; + f(c + v)
        ld e,a
        inc h
        inc h
        ld a,d
        adc a,(hl)
        ld d,a
.q21:   ld a,0                  ; c21 + 128
        sub c
        ld l,a
        ld h,MX_QSQ/256+1
        jr nc,$+3
        dec h
        ld a,e
        sub (hl)                ; - f(c - v)
        ld e,a
        inc h
        inc h
        ld a,d
        sbc a,(hl)
        ld d,a
        ld a,iyl                ; v2 + 128
.p22:   add a,0                 ; + c22 + 128
        ld l,a
        ld h,MX_QSQ/256
        jr nc,$+3
        inc h
        ld a,e
        add a,(hl)              ; + f(c + v)
        ld e,a
        inc h
        inc h
        ld a,d
        adc a,(hl)
        ld d,a
.q22:   ld a,0                  ; c22 + 128
        sub iyl                 ; - (v2 + 128)
        ld l,a
        ld h,MX_QSQ/256+1
        jr nc,$+3
        dec h
        ld a,e
        sub (hl)                ; - f(c - v)
        ld e,a
        inc h
        inc h
        ld a,d
        sbc a,(hl)
        ld d,a
        ld (w3_s+4),de
        ret

; .cut: where the edge from vertex P (w3_nq+1, in front) to vertex Q
; (w3_nq, behind) meets the near plane, on the screen (i16 x, y at HL):
; X = P + (Q - P) * (Pz - 128) / (Pz - Qz), rounded, within +-32512.
.cut:   ld (w3_nd),hl
        ld h,W3_VC/256+1
        ld a,(w3_nq+1)
        or VC_VZL
        ld l,a
        ld e,(hl)
        set 5,l
        ld d,(hl)               ; Pz
        ld a,(w3_nq)
        or VC_VZL
        ld l,a
        ld c,(hl)
        set 5,l
        ld b,(hl)               ; Qz
        ex de,hl
        push hl
        or a
        sbc hl,bc
        ld (w3_den),hl          ; Pz - Qz
        pop hl
        ld bc,-128
        add hl,bc
        ld (w3_num),hl          ; Pz - 128
        ld a,VC_VXL
        call .ncut
        ld a,(w3_cx)
        add a,l
        ld e,a
        ld a,h
        adc a,0
        ld d,a
        ld hl,(w3_nd)
        ld (hl),e
        inc hl
        ld (hl),d
        ld a,VC_VYL
        call .ncut
        ld a,(w3_cy)
        sub l
        ld e,a
        ld a,0
        sbc a,h
        ld d,a
        ld hl,(w3_nd)
        inc hl
        inc hl
        ld (hl),e
        inc hl
        ld (hl),d
        ret
; .ncut: HL = coordinate A (VC_VXL or VC_VYL) of the cut.
.ncut:  ld h,W3_VC/256+1
        ld e,a
        ld a,(w3_nq+1)
        or e
        ld l,a
        ld c,(hl)
        set 5,l
        ld b,(hl)               ; P
        ld (w3_pk),bc
        ld a,(w3_nq)
        or e
        ld l,a
        ld a,(hl)
        set 5,l
        ld h,(hl)
        ld l,a                  ; Q
        or a
        sbc hl,bc               ; d = Q - P (17 bits)
        ld a,h
        jp po,$+4
        cpl
        ld (w3_ns),a            ; bit 7: d < 0
        or a
        call m,.neg             ; |d|
        ld de,(w3_num)
        call mx_mul16           ; |d| (Pz - 128)
        ld bc,(w3_den)
        srl b
        rr c
        add hl,bc
        jr nc,$+3
        inc de                  ; + den / 2
        ld bc,(w3_den)
        call mx_div32_16        ; HL = m
        ld bc,(w3_pk)
        ld a,b
        rla
        sbc a,a
        ld d,a                  ; P's sign
        ld a,(w3_ns)
        or a
        jp m,.nsub
        add hl,bc
        ld a,d
        adc a,0                 ; A:HL = P + m
        jr .ncl
.nsub:  ld a,c
        sub l
        ld l,a
        ld a,b
        sbc a,h
        ld h,a
        ld a,d
        sbc a,0                 ; A:HL = P - m
.ncl:   or a
        jp m,.nlo
        jr nz,.nmax
        ld a,h
        cp $7F
        ret c
        jr nz,.nmax
        ld a,l
        or a
        ret z
.nmax:  ld hl,$7F00
        ret
.nlo:   inc a
        jr nz,.nmin
        ld a,h
        cp $81
        ret nc
.nmin:  ld hl,$8100             ; -32512
        ret

; .kload: patch the kernel's matrix (HL -> 9 bytes, rows).
.kload:
        ld a,(hl)
        inc hl
        xor $80
        ld (.p00+1),a
        ld (.q00+1),a
        ld a,(hl)
        inc hl
        xor $80
        ld (.p01+1),a
        ld (.q01+1),a
        ld a,(hl)
        inc hl
        xor $80
        ld (.p02+1),a
        ld (.q02+1),a
        ld a,(hl)
        inc hl
        xor $80
        ld (.p10+1),a
        ld (.q10+1),a
        ld a,(hl)
        inc hl
        xor $80
        ld (.p11+1),a
        ld (.q11+1),a
        ld a,(hl)
        inc hl
        xor $80
        ld (.p12+1),a
        ld (.q12+1),a
        ld a,(hl)
        inc hl
        xor $80
        ld (.p20+1),a
        ld (.q20+1),a
        ld a,(hl)
        inc hl
        xor $80
        ld (.p21+1),a
        ld (.q21+1),a
        ld a,(hl)
        inc hl
        xor $80
        ld (.p22+1),a
        ld (.q22+1),a
        ret

; ---------------------------------------------------------------------
; w3_matrix: the axes (side, up, nose: 9 x fx14 at HL, e.g. an
; instance's +8) for yaw A (about y; 64 turns the nose to +x), then
; pitch E (positive lifts the nose), then roll C (positive lifts the
; side), angles in 256ths of a turn: sines and cosines from mx_sin (i8,
; 128ths, 1 is 127), 14 products of them (mx_mul8s: fx14 directly),
; within about 1 % of exact (about 3,500 T).
;@ w3_matrix(A=yaw:u8, E=pitch:u8, C=roll:u8, HL=axes:ptr)
;@   clobbers AF BC DE HL
;@   stack 6
; ---------------------------------------------------------------------
W3_QL       equ (W3_VARS+160)&255   ; w3_q: cy sy cp sp cr sr t1 t2 (i8)
w3_matrix:
        ld (w3_mdst),hl
        ld b,a
        call mx_cos
        ld (w3_q),a             ; cy
        ld a,b
        call mx_sin
        ld (w3_q+1),a           ; sy
        ld a,e
        call mx_cos
        ld (w3_q+2),a           ; cp
        ld a,e
        call mx_sin
        ld (w3_q+3),a           ; sp
        ld a,c
        call mx_cos
        ld (w3_q+4),a           ; cr
        ld a,c
        call mx_sin
        ld (w3_q+5),a           ; sr
        ld bc,(W3_QL+3)*256+W3_QL+5
        call .pm
        call w3_draw.r7
        ld (w3_q+6),a           ; t1 = sp sr (128ths)
        ld bc,(W3_QL+3)*256+W3_QL+4
        call .pm
        call w3_draw.r7
        ld (w3_q+7),a           ; t2 = sp cr
        ld bc,(W3_QL+0)*256+W3_QL+4
        call .pm                ; side: cy cr - sy t1,
        push hl
        ld bc,(W3_QL+1)*256+W3_QL+6
        call .pm
        ex de,hl
        pop hl
        or a
        sbc hl,de
        call .st
        ld bc,(W3_QL+2)*256+W3_QL+5
        call .pm                ; cp sr,
        call .st
        ld bc,(W3_QL+1)*256+W3_QL+4
        ld de,(W3_QL+0)*256+W3_QL+6
        call .nn                ; -sy cr - cy t1
        ld bc,(W3_QL+0)*256+W3_QL+5
        ld de,(W3_QL+1)*256+W3_QL+7
        call .nn                ; up: -cy sr - sy t2,
        ld bc,(W3_QL+2)*256+W3_QL+4
        call .pm                ; cp cr,
        call .st
        ld bc,(W3_QL+1)*256+W3_QL+5
        call .pm                ; sy sr - cy t2
        push hl
        ld bc,(W3_QL+0)*256+W3_QL+7
        call .pm
        ex de,hl
        pop hl
        or a
        sbc hl,de
        call .st
        ld bc,(W3_QL+1)*256+W3_QL+2
        call .pm                ; nose: sy cp,
        call .st
        ld a,(w3_q+3)           ; sp x 128,
        sra a
        ld h,a
        ld a,0
        rra
        ld l,a
        call .st
        ld bc,(W3_QL+0)*256+W3_QL+2
        call .pm                ; cy cp
; .st: HL to the next axis component.
.st:    ex de,hl
        ld hl,(w3_mdst)
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld (w3_mdst),hl
        ret
; .pm: HL = w3_q[B] x w3_q[C] (offsets in W3_VARS's page).
.pm:    ld h,W3_VARS/256
        ld l,b
        ld e,(hl)
        ld l,c
        ld a,(hl)
        jp mx_mul8s
; .nn: -(w3_q[B] w3_q[C]) - w3_q[D] w3_q[E] to the next component.
.nn:    push de
        call .pm
        pop bc
        push hl
        call .pm
        pop de
        add hl,de
        call w3_draw.neg
        jr .st
; .m14: HL = HL * DE / 16384 (fx14, signed, towards zero; for
; w3_orthonormalise).
.m14:   ld a,h
        xor d
        push af
        call w3_draw.abs
        ex de,hl
        call w3_draw.abs
        call mx_mul16
        add hl,hl
        rl e
        rl d
        add hl,hl
        rl e
        rl d
        ex de,hl
        pop af
        ret p
        jp w3_draw.neg

; ---------------------------------------------------------------------
; w3_turn: turn the instance at IX about its own axis A (0 side: pitch,
; 1 up: yaw, 2 nose: roll) by E / 1024 radians (i8): a shear pair,
; u += v E / 1024 then v -= u E / 1024 (pitch: nose towards up; yaw:
; nose towards side; roll: side towards up), which keeps the axes
; nearly square; w3_orthonormalise now and then mends the rest. The
; products take each component's rounded high byte (quarter squares,
; MX_QSQ): within |E| / 2 of exact, about 1,900 T.
;@ w3_turn(IX=inst:ptr, A=axis:u8, E=angle:i8)
;@   clobbers AF BC DE HL
;@   stack 10
;@   requires axis < 3
; ---------------------------------------------------------------------
w3_turn:
        ld d,a
        ld a,e
        xor $80                 ; e + 128 for the products
        ld (.e1+1),a
        ld (.e2+1),a
        ld bc,20*256+14         ; u, v: nose, up
        ld a,d
        or a
        jr z,.set
        ld bc,20*256+8          ; nose, side
        dec a
        jr z,.set
        ld bc,8*256+14          ; side, up
.set:   exx
        push bc
        push de
        push hl
        exx
        push ix
        pop hl
        ld e,b
        ld d,0
        add hl,de
        push hl                 ; u
        push ix
        pop hl
        ld e,c
        add hl,de               ; HL = v
        pop de                  ; DE = u
        ld a,e                  ; the end: u + 6 (its low byte)
        add a,6
        ld (.ue+1),a
.k:     ld a,(hl)               ; u += v e
        rla
        inc hl
        ld a,(hl)
        adc a,0
        exx
        call .te
        push bc
        exx
        pop bc
        ld a,(de)
        add a,c
        ld (de),a
        ld c,a
        inc de
        ld a,(de)
        adc a,b
        ld (de),a
        rl c                    ; v -= u e
        adc a,0
        exx
        call .te
        push bc
        exx
        pop bc
        dec hl
        ld a,(hl)
        sub c
        ld (hl),a
        inc hl
        ld a,(hl)
        sbc a,b
        ld (hl),a
        inc hl
        inc de
        ld a,e
.ue:    cp 0
        jr nz,.k
        exx
        pop hl
        pop de
        pop bc
        exx
        ret
; .te: BC = A x e / 4 (A, e: i8; arithmetic), a quarter-square product
; with e + 128 patched in.
.te:    xor $80                 ; a + 128
        ld c,a
.e1:    add a,0                 ; + e + 128: entry a+e+256 (9 bits)
        ld l,a
        ld a,MX_QSQ/256
        adc a,0
        ld h,a
        ld a,c
.e2:    sub 0                   ; entry a-e+256: page MX_QSQ+1 unless
        ld e,a                  ; it borrowed
        sbc a,a
        add a,MX_QSQ/256+1
        ld d,a
        ld a,(hl)               ; f(a+e) - f(a-e)
        ex de,hl
        sub (hl)
        ld c,a
        inc h
        inc h
        inc d
        inc d
        ld a,(de)
        sbc a,(hl)
        sra a                   ; / 4
        rr c
        sra a
        rr c
        ld b,a
        ret

; ---------------------------------------------------------------------
; w3_orthonormalise: the instance's (IX) nose to length 1, up square to
; it and of length 1, side = up x nose (about 40,000 T).
;@ w3_orthonormalise(IX=inst:ptr)
;@   clobbers AF BC DE HL BC' HL'
;@   stack 12
; ---------------------------------------------------------------------
w3_orthonormalise:
        push ix
        pop hl
        ld de,20
        add hl,de
        call .norm              ; the nose
        ld l,(ix+14)            ; dot = up . nose
        ld h,(ix+15)
        ld e,(ix+20)
        ld d,(ix+21)
        call w3_matrix.m14
        ld (w3_dot),hl
        ld l,(ix+16)
        ld h,(ix+17)
        ld e,(ix+22)
        ld d,(ix+23)
        call w3_matrix.m14
        ld de,(w3_dot)
        add hl,de
        ld (w3_dot),hl
        ld l,(ix+18)
        ld h,(ix+19)
        ld e,(ix+24)
        ld d,(ix+25)
        call w3_matrix.m14
        ld de,(w3_dot)
        add hl,de
        ld (w3_dot),hl
        ld hl,(w3_dot)          ; up -= dot nose
        ld e,(ix+20)
        ld d,(ix+21)
        call w3_matrix.m14
        ex de,hl
        ld l,(ix+14)
        ld h,(ix+15)
        or a
        sbc hl,de
        ld (ix+14),l
        ld (ix+15),h
        ld hl,(w3_dot)
        ld e,(ix+22)
        ld d,(ix+23)
        call w3_matrix.m14
        ex de,hl
        ld l,(ix+16)
        ld h,(ix+17)
        or a
        sbc hl,de
        ld (ix+16),l
        ld (ix+17),h
        ld hl,(w3_dot)
        ld e,(ix+24)
        ld d,(ix+25)
        call w3_matrix.m14
        ex de,hl
        ld l,(ix+18)
        ld h,(ix+19)
        or a
        sbc hl,de
        ld (ix+18),l
        ld (ix+19),h
        push ix
        pop hl
        ld de,14
        add hl,de
        call .norm              ; up
        ld l,(ix+16)            ; side x = uy nz - uz ny
        ld h,(ix+17)
        ld e,(ix+24)
        ld d,(ix+25)
        call w3_matrix.m14
        push hl
        ld l,(ix+18)
        ld h,(ix+19)
        ld e,(ix+22)
        ld d,(ix+23)
        call w3_matrix.m14
        ex de,hl
        pop hl
        or a
        sbc hl,de
        ld (ix+8),l
        ld (ix+9),h
        ld l,(ix+18)            ; side y = uz nx - ux nz
        ld h,(ix+19)
        ld e,(ix+20)
        ld d,(ix+21)
        call w3_matrix.m14
        push hl
        ld l,(ix+14)
        ld h,(ix+15)
        ld e,(ix+24)
        ld d,(ix+25)
        call w3_matrix.m14
        ex de,hl
        pop hl
        or a
        sbc hl,de
        ld (ix+10),l
        ld (ix+11),h
        ld l,(ix+14)            ; side z = ux ny - uy nx
        ld h,(ix+15)
        ld e,(ix+22)
        ld d,(ix+23)
        call w3_matrix.m14
        push hl
        ld l,(ix+16)
        ld h,(ix+17)
        ld e,(ix+20)
        ld d,(ix+21)
        call w3_matrix.m14
        ex de,hl
        pop hl
        or a
        sbc hl,de
        ld (ix+12),l
        ld (ix+13),h
        ret
; .norm: the vector at HL (3 x i16) to length 16384 (each component
; within 32767; a zero vector stays).
.norm:  ld (w3_mdst),hl
        ld hl,0
        ld (w3_q),hl
        ld (w3_q+2),hl
        ld hl,(w3_mdst)
        ld b,3
.n1:    push bc
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        push hl
        ex de,hl
        call w3_draw.abs
        ld d,h
        ld e,l
        call mx_mul16           ; c * c
        ld bc,(w3_q)
        add hl,bc
        ld (w3_q),hl
        ld hl,(w3_q+2)
        adc hl,de
        ld (w3_q+2),hl
        pop hl
        pop bc
        djnz .n1
        ld de,(w3_q+2)
        ld hl,(w3_q)
        call mx_sqrt32          ; the length
        ld a,h
        or l
        ret z
        ld (w3_q+4),hl
        ld hl,(w3_mdst)
        ld b,3
.n2:    push bc
        ld e,(hl)
        inc hl
        ld d,(hl)
        dec hl
        push hl
        ld a,d
        ld (w3_q+6),a           ; the sign
        ex de,hl
        call w3_draw.abs
        ld a,l
        and 3
        rrca
        rrca
        ld d,h
        ld e,l
        srl d
        rr e
        srl d
        rr e
        ld h,a
        ld l,0                  ; DEHL = |c| << 14
        ld bc,(w3_q+4)
        call mx_div32_16
        ld a,d
        or e
        jr nz,.big
        bit 7,h
        jr z,.ok
.big:   ld hl,32767
.ok:    ld a,(w3_q+6)
        or a
        call m,w3_draw.neg
        ex de,hl
        pop hl
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        pop bc
        djnz .n2
        ret

; ---------------------------------------------------------------------
; Stars (W3_STARS of them): screen-space dust that streams out from the
; centre as the camera flies, turns with its roll and slides with its
; pitch. A star is an offset from the centre in 64ths of a pixel and an
; expansion shift n: each speed step moves it out by 1/2^n of its
; offset, and n falls (to 1) every 16 steps, so it speeds up as it
; nears; one that leaves the view comes back near the centre.
;
; w3_stars_init: the stars spread over the view, from seed HL.
;@ w3_stars_init(HL=seed:u16)
;@   clobbers AF B DE HL
;@   stack 6
; ---------------------------------------------------------------------
w3_stars_init:
        IF W3_STARS
        ld a,h
        or l
        jr nz,$+3
        inc l
        ld (w3_seed),hl
        ld hl,W3_STAR_TAB
        ld b,W3_STARS
.i:     push bc
        push hl
        call w3_stars.rnd
        ex de,hl                ; r
        call w3_stars.rnd
        ld b,h
        ld c,l                  ; r2
        pop hl
        ld (hl),e               ; x = (r & $3FFF) - $2000
        inc hl
        ld a,d
        and $3F
        sub $20
        ld (hl),a
        inc hl
        ld (hl),c               ; y = (r2 & $1FFF) - $1000
        inc hl
        ld a,b
        and $1F
        sub $10
        ld (hl),a
        inc hl
        ld (hl),4               ; n
        inc hl
        ld a,b
        rlca
        rlca
        rlca
        rlca
        and 15
        ld (hl),a               ; age = r2 >> 12
        inc hl
        pop bc
        djnz .i
        ENDIF
        ret

; w3_stars: move the stars out at speed A (each moves A / 2^n of its
; offset; up to about 8), turn them by E / 64 radian (i8: positive
; turns the screen's x towards -y: for a camera rolling the other way),
; move them C x 2 pixels down (i8: for the camera pitching up), and plot
; them (in the current mode, logged like lines).
;@ patch w3_stars.cx -> w3_stars.ade w3_stars.lsp
;@ patch w3_stars.cy -> w3_stars.ade w3_stars.lsp
;@ patch w3_stars.rx -> w3_stars.ade w3_stars.sde w3_stars.lra w3_stars.lrs
;@ patch w3_stars.ry -> w3_stars.ade w3_stars.sde w3_stars.lra w3_stars.lrs
;@ patch w3_stars.shc -> w3_stars.sh6
; (the chains are entered part-way: their suffixes do the same)
;@ w3_stars(A=speed:u8, E=roll:i8, C=pitch:i8)
;@   clobbers AF B DE HL
;@   stack 14
w3_stars:
        IF W3_STARS
        ld (w3_sv),a
        ld (.spd+1),a
        ld a,(w3_cx)            ; the view's bounds about its centre,
        ld b,a                  ; biased, and the centre - 128
        ld a,(gx_view)
        sub b
        xor $80
        ld (.qx0+1),a
        ld a,(gx_view+2)
        sub b
        xor $80
        ld (.qx1+1),a
        ld a,b
        sub $80
        ld (.qx2+1),a
        ld a,(w3_cy)
        ld b,a
        ld a,(gx_view+1)
        sub b
        xor $80
        ld (.qy0+1),a
        ld a,(gx_view+3)
        sub b
        xor $80
        ld (.qy1+1),a
        ld a,b
        sub $80
        ld (.qy2+1),a
        push bc
        ld a,c                  ; pitch x 128
        sra a
        ld h,a
        ld a,0
        rra
        ld l,a
        ld (.pv+1),hl
        ld a,e                  ; roll: x -= (y >> 6) r, y += (x >> 6) r
        ld (.rr+1),a
        or a
        jp p,.pr
        neg
        call .rch
        ld (.rx+1),hl
        ld (.ry+1),de
        jr .pp
.pr:    call .rch
        ld (.rx+1),de
        ld (.ry+1),hl
.pp:    ld a,(w3_sv)            ; speed: HL += DE x speed
        ld hl,.lsp
        cp 16
        jr nc,.ps
        cpl
        add a,16
        ld l,a
        ld h,0
        ld de,.ade
        add hl,de
.ps:    ld (.cx+1),hl
        ld (.cy+1),hl
        ld hl,W3_STAR_TAB
        ld b,W3_STARS
.s:     push bc
        call .one
        ld hl,(w3_sp)
        inc hl
        inc hl
        pop bc
        djnz .s
        pop bc
        ENDIF
        ret
        IF W3_STARS
; .rch: A = |roll|: HL = the chain adding DE |roll| times, DE = the one
; subtracting.
.rch:   ld (w3_ra),a
        cp 16
        jr c,.rc1
        ld hl,.lra
        ld de,.lrs
        ret
.rc1:   cpl
        add a,16
        ld e,a
        ld d,0
        ld hl,.ade
        add hl,de
        push hl
        ld hl,.sde
        add hl,de
        add hl,de
        add hl,de
        ex de,hl
        pop hl
        ret
; .one: the star at HL.
.one:   ld e,(hl)
        inc hl
        ld d,(hl)               ; DE = x
        inc hl
        ld c,(hl)
        inc hl
        ld b,(hl)               ; BC = y
        inc hl
        ld (w3_sp),hl           ; its n, age
.spd:   ld a,0                  ; speed
        or a
        jr z,.roll
        ld a,d                  ; beyond +-16384: no move
        add a,$40
        jp m,.roll
        ld a,b
        add a,$40
        jp m,.roll
        push de
        push bc
        ld a,(hl)               ; DE, BC >> n (n = 1-6)
        add a,a
        add a,a
        add a,a
        neg
        add a,48
        add a,.sh6&255
        ld l,a
        ld a,.sh6>>8
        adc a,0
        ld h,a
        ld (.shc+1),hl
.shc:   call .sh6
        pop hl                  ; y
        ex (sp),hl              ; x
.cx:    call .ade               ; x += (x >> n) speed
        ex (sp),hl
        ld d,b
        ld e,c
.cy:    call .ade               ; y += (y >> n) speed
        ld b,h
        ld c,l
        ld hl,(w3_sp)           ; age += speed; n falls at each 16
        inc hl
        ld a,(w3_sv)
        add a,(hl)
        xor (hl)
        and $F0
        jr z,.ag1
        dec hl
        ld a,(hl)
        cp 2
        jr c,.ag0
        dec (hl)
.ag0:   inc hl
.ag1:   ld a,(w3_sv)
        add a,(hl)
        ld (hl),a
        pop de                  ; x
.roll:
.rr:    ld a,0                  ; roll
        or a
        jr z,.pv
        push de                 ; x -= (y >> 6) roll
        ld d,b
        ld e,c
        call .s6
        pop hl
.rx:    call .ade
        push hl                 ; y += (x >> 6) roll
        ex de,hl
        call .s6
        ld h,b
        ld l,c
.ry:    call .ade
        ld b,h
        ld c,l
        pop de
.pv:    ld hl,0                 ; y += pitch x 128
        add hl,bc
        ld b,h
        ld c,l
        ld hl,(w3_sp)
        dec hl
        ld (hl),b
        dec hl
        ld (hl),c
        dec hl
        ld (hl),d
        dec hl
        ld (hl),e
        ld a,d                  ; beyond +-8192 (64ths): beyond any
        add a,$20               ; view (its centre is within 128 of
        cp $40                  ; each edge)
        jr nc,.resp
        ld a,b
        add a,$20
        cp $40
        jr nc,.resp
        ld a,e                  ; x >> 6, an i8 now, biased
        rlca
        rlca
        and 3
        ld l,a
        ld a,d
        add a,a
        add a,a
        or l
        xor $80
        ld l,a
.qx0:   cp 0                    ; (vx0 - cx) ^ $80
        jr c,.resp
.qx1:   ld a,0                  ; (vx1 - cx) ^ $80
        cp l
        jr c,.resp
        ld a,c                  ; y >> 6
        rlca
        rlca
        and 3
        ld h,a
        ld a,b
        add a,a
        add a,a
        or h
        xor $80
        ld h,a
.qy0:   cp 0
        jr c,.resp
.qy1:   ld a,0
        cp h
        jr c,.resp
        ld a,h
.qy2:   add a,0                 ; screen y = biased + cy - 128
        ld e,a
        ld a,l
.qx2:   add a,0                 ; screen x
        jp .dot
.resp:  call .rnd               ; a new star near the centre
        ex de,hl
        ld hl,(w3_sp)
        inc hl
        ld a,d
        rlca
        rlca
        rlca
        rlca
        and 15
        ld (hl),a               ; age = r >> 12
        dec hl
        ld (hl),6               ; n
        dec hl
        dec hl
        dec hl
        dec hl
        set 0,e
        ld (hl),e               ; x = ((r & $7FF) - $400) | 1
        inc hl
        ld a,d
        and 7
        sub 4
        ld (hl),a
        inc hl
        push hl
        call .rnd
        ex de,hl
        pop hl
        ld (hl),e               ; y = (r2 & $7FF) - $400
        inc hl
        ld a,d
        and 7
        sub 4
        ld (hl),a
        ret
; .dot: plot (A, E) in the current mode, logged as a 1-pixel line.
.dot:
        IF W3_LOGS
        ld c,a
        ld a,(w3_left)
        or a
        ret z
        ld a,c
        ld hl,w3_ln
        ld (hl),a
        inc hl
        ld (hl),0
        inc hl
        ld (hl),e
        inc hl
        ld (hl),0
        inc hl
        ld (hl),a
        inc hl
        ld (hl),0
        inc hl
        ld (hl),e
        inc hl
        ld (hl),0
        push de
        push af
        ld hl,w3_ln
        call w3_line.log
        pop af
        pop de
        ENDIF
        jp gx_pset
; .s6: DE = DE >> 6 (arithmetic).
.s6:    ld a,d
        rla
        sbc a,a
        sla e
        rl d
        rla
        sla e
        rl d
        rla
        ld e,d
        ld d,a
        ret
; DE, BC >>= n (arithmetic), entered at .sh6 + 8 (6 - n).
.sh6:
        rept 6
        sra d
        rr e
        sra b
        rr c
        endr
        ret
; HL += DE k times (k < 16: entered at .ade + 15 - k), HL -= DE k times
; (.sde + 3 (15 - k)); beyond: loops.
.ade:
        rept 15
        add hl,de
        endr
        ret
.sde:
        rept 15
        or a
        sbc hl,de
        endr
        ret
.lsp:   ld a,(w3_sv)
.lpa:   add hl,de
        dec a
        jr nz,.lpa
        ret
.lra:   ld a,(w3_ra)
        jr .lpa
.lrs:   ld a,(w3_ra)
.lps:   or a
        sbc hl,de
        dec a
        jr nz,.lps
        ret
        ENDIF
; .rnd: HL = the next of a 16-bit xorshift (7, 9, 8).
.rnd:   ld hl,(w3_seed)
        ld a,h
        rra
        ld a,l
        rra
        xor h
        ld h,a
        ld a,l
        rra
        ld a,h
        rra
        xor l
        ld l,a
        xor h
        ld h,a
        ld (w3_seed),hl
        ret
