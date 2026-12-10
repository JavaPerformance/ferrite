; =====================================================================
; Ferrite Game Kit - the 2.5D road (road_): a course of slots walked
; by the camera, projected with curves, hills, crests and a water line
; that narrows the road from its low edges; the ground rows (verge,
; kerbs, road, centre line, in distance stripes) written into the
; drawing screen or the 48K's shadow; the sky (a panorama band over
; plain sky, the far ground under the horizon); the view's colours; the
; roadside objects and cars collected far to near for scale.asm (rsp_).
; Kit, docs/kit/ROAD.md §4.3. The exact model is zx_gfx::road.
;
;       ld hl,course            ; segments (8 bytes each, len 0 ends)
;       call road_init          ; tables, the walker, the ring of slots
;   loop:
;       ld hl,256               ; one slot (4 m) on, in 1/256 slots
;       call road_move          ; A = slots crossed
;       call fr_begin           ; (128K: the hidden screen)
;       call road_project       ; the 25 boundaries
;       call road_draw          ; the ground rows, bottom up to the crest
;       call road_sky           ; the rows above them
;       call road_attrs         ; the colours, when the horizon's row moved
;       ... objects: road_collect, rsp_draw ...
;       call db_end
;   48K: draw into the shadow (road_shadow = $C0) and call road_copy
;   just after the next frame's interrupt (it waits ROAD_WAIT T, then copies
;   behind the beam, so no frame shows two pictures).
;
; The view is rows 64-175 (ROAD_BOT; char rows 22-23 below it are the
; game's panel). Units: a slot is
; 4 m (32 units of 1/8 m); widths, lateral positions and heights are
; in units. Boundary j (0-24) is j + 2 - frac/256 slots ahead; its
; scale (8.8 px a unit) comes from road_scale by the camera's phase.
;
; Tests: crates/ferrite-games/tests/road_render.rs (against zx_gfx::road on
; random courses and positions, byte for byte; the costs).
;
;@ module road uses core maths
;@ reserve ROAD_TAB 2560 page fast
;@ reserve ROAD_LUT 1536 any
;@ const ROAD_SLOTS 24
;@ const ROAD_BOT 175
;@ const ROAD_TUNNEL 1
;@ const ROAD_NOLINE 2
;@ const ROAD_JUMP 8
;@ struct road_pos 6
;@   field frac:u8 @0
;@   field slot:u16 @1
;@   field x:i8 @3
;@   field eye:u8 @4
;@   field hz:u8 @5
;@ struct road_seg 8
;@   field len:u8 @0
;@   field curve:i8 @1
;@   field slope:i8 @2
;@   field hw:u8 @3
;@   field flags:u8 @4
;@   field obj:u8 @5
;@   field objx:i8 @6
;@   field gap:u8 @7
;@ struct road_slot 8
;@   field h:i16 @0
;@   field curve:i8 @2
;@   field hw:u8 @3
;@   field flags:u8 @4
;@   field obj:u8 @5
;@   field objx:i8 @6
;@   field fork:i8 @7
;@ struct road_obj 10
;@   field x:i16 @0
;@   field y:i16 @2
;@   field s:u16 @4
;@   field clip:u8 @6
;@   field kind:u8 @7
;@   field j:u8 @8
;@   field spare:u8 @9
;@ var road_cam:road_pos
;@ var road_ring:road_slot[32] readonly
;@ var road_water:i16
;@ var road_skyx:u8
;@ var road_pano:ptr
;@ var road_colours:u8[2]
;@ var road_top:u8 readonly
;@ var road_shadow:u8
;@ var road_objs:road_obj[32] readonly
;@ var road_nobj:u8 readonly
;@ var road_far:u8
;@ var road_alt:u8 readonly
ROAD_SLOTS  equ 24
ROAD_BOT    equ 175
ROAD_TUNNEL equ 1
ROAD_NOLINE equ 2
ROAD_JUMP   equ 8                   ; a jump record (see road_init)
ROAD_ROOF   equ 48                  ; the tunnel's roof above the road (units)
ROAD_FACE   equ 88                  ; and the top of its mouth's face
        IFNDEF ROAD_WAIT
ROAD_WAIT   equ 29000
        ENDIF
;@ config ROAD_WAIT 29000

road_ring   equ ROAD_TAB            ; 32 slots x 8: h, curve, hw, flags, obj, objx, fork
road_bnd    equ ROAD_TAB+$100       ; y lo/hi +0/+$20, cx +$40/+$60, hw +$80/+$A0, s +$C0/+$E0
road_style  equ ROAD_TAB+$200       ; per boundary: parity, wet, tunnel, no line, fork
road_clip   equ ROAD_TAB+$220       ; per boundary: the crest's row for objects
road_maskr  equ ROAD_TAB+$240       ; $FF >> n (n 0-7)
road_maskl  equ ROAD_TAB+$248       ; ~($FF >> n) (n 0-8)
road_fsave  equ ROAD_TAB+$252       ; road_seg..road_dh (10) and road_fs at the last fork
rd_cf       equ ROAD_TAB+$25D       ; the tunnel's ceiling: its rows (clamped), from
rd_cc       equ ROAD_TAB+$25E       ; and to
rd_fk       equ ROAD_TAB+$25F       ; rd_row's patches: 16 at a fork, else 0
rd_fo       equ ROAD_TAB+$740       ; per boundary at a fork: the other road's offset (px) lo, hi +$20
road_scale  equ ROAD_LUT            ; 16 phases x 32 words (25 used): 8.8 px a unit at boundary j
road_recip  equ ROAD_LUT+$400       ; 65536 / n (n 0..255; 0 and 1: 0); both made by rd_tables
road_runs   equ ROAD_TAB+$7C0       ; a row's runs (7 x 4), read by POP: $780-$7BF kept free below
rd_mtab     equ ROAD_TAB+$800       ; per x 0-255: RIGHT[x & 7] = $FF >> (x & 7)
rd_itab     equ ROAD_TAB+$900       ; per x: its byte, x >> 3
road_cam    equ ROAD_TAB+$280       ; frac, slot (2), x, eye, hz
road_water  equ ROAD_TAB+$286
road_skyx   equ ROAD_TAB+$288
road_pano   equ ROAD_TAB+$289
road_colours equ ROAD_TAB+$28B      ; sky, ground
road_top    equ ROAD_TAB+$28D
road_hzc    equ ROAD_TAB+$28E       ; the colours' row last written, per screen
road_seg    equ ROAD_TAB+$290
road_left   equ ROAD_TAB+$292
road_objn   equ ROAD_TAB+$293
road_fill   equ ROAD_TAB+$294
road_h      equ ROAD_TAB+$296
road_dh     equ ROAD_TAB+$298
road_course equ ROAD_TAB+$29A
road_tgt    equ ROAD_TAB+$29C       ; the drawing's screen (high byte)
road_shadow equ ROAD_TAB+$29D       ; without the double buffer: $40 the screen, $C0 a shadow
rd_refh     equ ROAD_TAB+$29E
rd_x        equ ROAD_TAB+$2A0
rd_dx       equ ROAD_TAB+$2A2
rd_j        equ ROAD_TAB+$2A4
rd_hz       equ ROAD_TAB+$2A5
rd_n        equ ROAD_TAB+$2A6       ; a pair's rows (2)
rd_sc       equ ROAD_TAB+$2A8       ; its steps (8.8)
rd_sh       equ ROAD_TAB+$2AA
rd_ac       equ ROAD_TAB+$2AC       ; and accumulators (16.8, 3 bytes each)
rd_ah       equ ROAD_TAB+$2B0
rd_rhi      equ ROAD_TAB+$2B4
rd_rlo      equ ROAD_TAB+$2B5
rd_sty      equ ROAD_TAB+$2B6
rd_t0       equ ROAD_TAB+$2B7       ; (2)
rd_r        equ ROAD_TAB+$2B9
rd_dirty    equ ROAD_TAB+$2BA       ; 48K: the colours changed in the shadow
road_nobj   equ ROAD_TAB+$2BB
road_far    equ ROAD_TAB+$2BD       ; the boundaries drawn: 1..ROAD_SLOTS (the detail ladder)
rd_ri       equ ROAD_TAB+$2BC
road_fs     equ ROAD_TAB+$2BE       ; the walker's fork offset (units of 4)
road_alt    equ ROAD_TAB+$2BF       ; the fork's branch: 0 the first, 1 the jump's
rd_ao       equ ROAD_TAB+$2EE       ; a fork's offset: its accumulator (3), step (2), 2 steps (3)
rd_so       equ ROAD_TAB+$2F1
rd_so2      equ ROAD_TAB+$2F3
rd_fov      equ ROAD_TAB+$2F6       ; the row's offset, its centre, an outer edge (2 each)
rd_cxv      equ ROAD_TAB+$2F8
rd_e        equ ROAD_TAB+$2FA
road_pats   equ ROAD_TAB+$300       ; 12 patterns x 8 rows
road_rowlo  equ ROAD_TAB+$400       ; row y's screen offset
road_rowhi  equ ROAD_TAB+$500
road_objs   equ ROAD_TAB+$600       ; road_collect's list: up to 32 x road_obj (10 bytes; to $740)

; ---------------------------------------------------------------------
; road_init: HL = the course (segments of 8 bytes: len, curve, slope,
; hw, flags, obj, objx, gap; a len of 0 starts it again). The tables,
; the walker at the course's start, the camera at slot 0 (its x, eye
; and hz are kept), the ring filled; no water.
; Forks: flags bits 4-7 are the change a slot (signed, units of 4 = 1/2
; m) of the other road's offset (road_slot.fork: 0 no fork; it is
; drawn beside this one, plain). A record with ROAD_JUMP (len not 0)
; is not a segment: a jump to the address in obj, objx (DW), always
; when slope is 0, else (a fork's choice) only when road_alt is 1; the
; walker keeps its state at that one for road_refork.
;@ road_init(HL=course:ptr<road_seg>)
;@   clobbers AF BC DE HL IX
;@   cost 30000..700000
;@   stack 8
; ---------------------------------------------------------------------
road_init:
        ld a,(rd_made)          ; (the scale and reciprocal tables, once)
        or a
        push hl
        call z,rd_tables
        pop hl
        ld (road_course),hl
        ld (road_seg),hl
        xor a                   ; rd_row's plain form (an earlier game may
        ld hl,rd_fk             ; have left it at a fork's)
        call rd_patch
        xor a
        ld (road_left),a
        ld (road_objn),a
        ld (road_cam),a
        ld (road_fs),a
        ld (road_alt),a
        ld (road_fsave+1),a
        ld h,a
        ld l,a
        ld (road_cam+1),hl
        ld (road_fill),hl
        ld (road_h),hl
        ld (road_dh),hl
        ld hl,$8000
        ld (road_water),hl
        ld a,$FF
        ld (road_hzc),a
        ld (road_hzc+1),a
        ld a,64                 ; no plain sky known clean
        ld (rd_sclean),a
        ld (rd_sclean+1),a
        ld a,ROAD_SLOTS
        ld (road_far),a
        ld a,(road_shadow)
        or a
        jr nz,.sh
        ld a,$40
        ld (road_shadow),a
.sh:    ; the rows' screen offsets
        ld hl,road_rowlo
.ro:    ld a,l
        and $38
        add a,a
        add a,a
        ld (hl),a
        inc h
        ld a,l
        and $C0
        rrca
        rrca
        rrca
        ld b,a
        ld a,l
        and 7
        or b
        ld (hl),a
        dec h
        inc l
        ld a,l
        cp 192
        jr nz,.ro
        ; the masks
        ld hl,road_maskr
        ld a,$FF
        ld b,8
.mr:    ld (hl),a
        inc l
        srl a
        djnz .mr
        ld a,0                  ; road_maskl: 9 entries
        ld b,9
.ml:    ld (hl),a
        inc l
        scf
        rra
        djnz .ml
        ld hl,rd_mtab           ; the end conversion's tables
.mt:    ld a,l
        and 7
        or road_maskr&255
        ld e,a
        ld d,road_maskr/256
        ld a,(de)
        ld (hl),a
        inc h
        ld a,l
        rrca
        rrca
        rrca
        and 31
        ld (hl),a
        dec h
        inc l
        jr nz,.mt
        jp road_fill_ring

; ---------------------------------------------------------------------
; road_patterns: HL = 12 patterns of 8 bytes (rows by y & 7): the sand
; verge A, B; the road A, B; the kerb; the centre line; water A, B; the
; tunnel wall A, B; the far ground; (spare). A and B alternate by slot.
;@ road_patterns(HL=set:ptr)
;@   clobbers F BC DE HL
;@   cost 2040
; ---------------------------------------------------------------------
road_patterns:
        ld de,road_pats
        ld bc,96
        ldir
        ret

; ---------------------------------------------------------------------
; road_move: HL = how far (1/256 slot) the camera moves on; the ring is
; filled ahead of it. A = the slots crossed.
;@ road_move(HL=dz:u16) -> A=slots:u8
;@   clobbers F BC DE HL IX
;@   cost 150..3000
;@   stack 10
; ---------------------------------------------------------------------
road_move:
        ld a,(road_cam)
        add a,l
        ld (road_cam),a
        ld a,h
        adc a,0
        ld e,a                  ; E = slots crossed
        ld hl,(road_cam+1)
        ld d,0
        add hl,de
        ld (road_cam+1),hl
        push de
        call road_fill_ring
        pop de
        ld a,e
        ret

; ---------------------------------------------------------------------
; road_refork: A = the fork's branch (0 the first, 1 the jump's): the
; walker back at the last fork (its conditional jump), the ring walked
; again from there along that branch (none yet: road_alt only).
;@ road_refork(A=alt:u8)
;@   clobbers AF BC DE HL IX
;@   cost 100..40000
;@   stack 6
; ---------------------------------------------------------------------
road_refork:
        ld (road_alt),a
        ld a,(road_fsave+1)
        or a
        jr z,road_fill_ring
        ld hl,road_fsave
        ld de,road_seg
        ld bc,10
        ldir
        ld a,(hl)
        ld (road_fs),a
        jr road_fill_ring

; road_fill_ring (internal): the ring holds slots up to the camera's
; slot + ROAD_SLOTS + 3.
;@ road_fill_ring()
;@   clobbers AF BC DE HL IX
;@   internal
;@   stack 6
road_fill_ring:
        ld hl,(road_cam+1)
        ld de,ROAD_SLOTS+3
        add hl,de
        ex de,hl                ; DE = the last slot needed
.lp:    ld hl,(road_fill)
        or a
        sbc hl,de
        jr z,.one
        ret nc
.one:   push de
        call rd_slot
        pop de
        jr .lp

; rd_slot (internal): the next slot from the course into the ring.
;@ rd_slot()
;@   clobbers AF BC DE HL IX
;@   internal
;@   stack 2
rd_slot:
        ld a,(road_left)
        or a
        jr nz,.have
        ld ix,(road_seg)        ; the next segment
.nx:    ld a,(ix+0)
        or a
        jr nz,.s1
        ld ix,(road_course)     ; the end: from the start again
        ld a,(ix+0)
.s1:    bit 3,(ix+4)
        jp nz,.jump
        ld (road_left),a
        ld de,8
        add ix,de
        ld (road_seg),ix
        xor a
        ld (road_objn),a
.have:  ld ix,(road_seg)        ; IX = the segment + 8
        ld a,(road_fill)        ; HL = the ring's entry
        and 31
        add a,a
        add a,a
        add a,a
        ld l,a
        ld h,road_ring/256
        ld de,(road_h)
        ld (hl),e
        inc l
        ld (hl),d
        inc l
        ld a,(ix-7)             ; curve
        ld (hl),a
        inc l
        ld a,(ix-5)             ; hw
        ld (hl),a
        inc l
        ld a,(ix-4)             ; flags
        ld (hl),a
        inc l
        ld b,0                  ; the object: every gap slots
        ld c,0
        ld a,(ix-1)
        or a
        jr z,.no
        ld a,(road_objn)
        or a
        jr nz,.cnt
        ld b,(ix-3)
        ld c,(ix-2)
        ld a,(ix-1)
.cnt:   dec a
        ld (road_objn),a
.no:    ld (hl),b
        inc l
        ld (hl),c
        inc l
        ld a,(ix-4)             ; the fork: fs += flags >> 4 (signed)
        sra a
        sra a
        sra a
        sra a
        ld c,a
        ld a,(road_fs)
        add a,c
        ld (road_fs),a
        ld (hl),a
        ; the height: dh += slope; h += dh
        ld a,(ix-6)
        ld c,a
        rla
        sbc a,a
        ld b,a
        ld hl,(road_dh)
        add hl,bc
        ld (road_dh),hl
        ld de,(road_h)
        add hl,de
        ld (road_h),hl
        ld hl,road_left
        dec (hl)
        ld hl,(road_fill)
        inc hl
        ld (road_fill),hl
        ret
.jump:  ld a,(ix+2)             ; a jump record
        or a
        jr z,.go                ; always
        ld (road_seg),ix        ; a fork: the walker's state kept
        ld hl,road_seg
        ld de,road_fsave
        ld bc,10
        ldir
        ld a,(road_fs)
        ld (de),a
        ld a,(road_alt)
        or a
        jr nz,.go
        ld de,8                 ; the first branch: on
        add ix,de
        jp .nx
.go:    ld l,(ix+5)
        ld h,(ix+6)
        push hl
        pop ix
        jp .nx

; ---------------------------------------------------------------------
; Multiplies by a scale (BC, 8.8, at most 1023). rd_muls: HL =
; floor(A * BC / 256), A signed; rd_mulu: A unsigned.
;@ rd_muls(A=v:i8, BC=s:u16) -> HL=p:i16
;@   clobbers AF E
;@   internal
;@   stack 2
;@ rd_mulu(A=v:u8, BC=s:u16) -> HL=p:u16
;@   clobbers AF
;@   internal
;@   stack 2
rd_muls:
        or a
        jp p,rd_mulu
        neg
        call mx_mul16x8u        ; A:HL = |v| * s
        ld e,a
        ld a,l
        ld l,h
        ld h,e
        or a
        jr z,.n1
        inc hl                  ; (rounded up: the floor of a negative)
.n1:    xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        ret
rd_mulu:
        call mx_mul16x8u
        ld l,h
        ld h,a
        ret

; rd_clamp8 (internal): A = HL clamped to -128..127.
;@ rd_clamp8(HL=v:i16) -> A=c:i8
;@   clobbers F
;@   internal
rd_clamp8:
        ld a,l
        rla                     ; carry = bit 7 of L
        ld a,h
        adc a,0                 ; H + bit 7: 0 when HL is in range
        jr nz,.out
        ld a,l
        ret
.out:   bit 7,h
        ld a,$80
        ret nz
        ld a,$7F
        ret

; ---------------------------------------------------------------------
; road_project: the 25 boundaries from the camera (road_cam), the ring
; and the water line (road_water): each one's row, centre, half width,
; scale and style (zx_gfx::road::Road::project).
;@ road_project()
;@   clobbers AF BC DE HL IX IY
;@   cost 25000..60000
;@   stack 6
; ---------------------------------------------------------------------
road_project:
        ld a,(road_cam+5)       ; the horizon, clamped to 80..160
        cp 80
        jr nc,.h1
        ld a,80
.h1:    cp 161
        jr c,.h2
        ld a,160
.h2:    ld (rd_hz),a
        ; the camera's height: h0 + (clamp8(h1 - h0) * f) >> 8
        ld a,(road_cam+1)
        and 31
        add a,a
        add a,a
        add a,a
        ld l,a
        ld h,road_ring/256
        ld e,(hl)
        inc l
        ld d,(hl)               ; DE = h0
        ld a,l
        add a,7
        and $F8
        ld l,a
        ld a,(hl)
        inc l
        ld h,(hl)
        ld l,a                  ; HL = h1
        or a
        sbc hl,de
        push de
        call rd_clamp8
        ld e,a
        ld a,(road_cam)
        call rd_mul8s8u         ; HL = dh * f (signed)
        ld a,h                  ; >> 8 (arithmetic)
        ld l,a
        rla
        sbc a,a
        ld h,a
        pop de
        add hl,de               ; hcam
        ld a,(road_cam+4)
        ld e,a
        ld d,0
        add hl,de
        ld (rd_refh),hl
        ; X = 0; DX = -((c2 * f) >> 8)
        ld hl,0
        ld (rd_x),hl
        ld a,(road_cam+1)
        add a,2
        and 31
        add a,a
        add a,a
        add a,a
        add a,2
        ld l,a
        ld h,road_ring/256
        ld e,(hl)               ; curve of slot s0+2
        ld a,(road_cam)
        call rd_mul8s8u
        ld a,h
        ld l,a
        rla
        sbc a,a
        ld h,a
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        ld (rd_dx),hl
        ; IY = the scale table at the phase
        ld a,(road_cam)
        and $F0
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl               ; phase * 64
        ld de,road_scale
        add hl,de
        push hl
        pop iy
        ; IX = the ring's entry of slot s0 + 2 (+ 8 a boundary, wrapping)
        ld a,(road_cam+1)
        add a,2
        and 31
        add a,a
        add a,a
        add a,a
        ld (rd_ri),a
        ld ixl,a                ; (IX steps 8 a boundary; the ring wraps
        ld ixh,road_ring/256    ; in its page)
        ld a,(rd_hz)            ; (the loop's constants: immediates)
        ld (.hz+1),a
        ld a,(road_far)
        inc a
        ld (.far+1),a
        xor a
        ld (rd_j),a
.bnd:   ld c,(iy+0)             ; BC = the scale
        ld b,(iy+1)
        ld hl,(rd_refh)         ; dy = clamp8(refh - h)
        ld e,(ix+0)
        ld d,(ix+1)
        or a
        sbc hl,de
        ld a,l                  ; (rd_clamp8)
        rla
        ld a,h
        adc a,0
        ld a,l
        call nz,rd_clamp8
        call rd_muls
.hz:    ld de,0                 ; (rd_hz)
        add hl,de               ; y = hz + mul_s(dy, s)
        ld a,(rd_j)
        ld e,a
        ld d,road_bnd/256
        ex de,hl
        ld (hl),e
        set 5,l
        ld (hl),d
        ; cx = 128 + (X >> 4) - mul_s(cam.x, s)
        ld a,(road_cam+3)
        call rd_muls
        ex de,hl                ; DE = mul_s(x, s)
        ld hl,(rd_x)
        sra h
        rr l
        sra h
        rr l
        sra h
        rr l
        sra h
        rr l
        or a
        sbc hl,de
        ld de,128
        add hl,de
        ld a,(rd_j)
        add a,$40
        ld e,a
        ld d,road_bnd/256
        ex de,hl
        ld (hl),e
        set 5,l
        ld (hl),d
        ; the water: wet = water - h; > 0: hw -= min(wet, 255), style |= 2
        ld a,ixl                ; the style: the slot's parity (bit 3 of
        rrca                    ; the ring's index), the tunnel and no
        rrca                    ; line flags (bits 0, 1 -> 2, 3)
        rrca
        and 1
        ld d,a
        ld a,(ix+4)
        and ROAD_TUNNEL|ROAD_NOLINE
        rlca
        rlca
        or d
        ld d,a                  ; D = style
        ld a,(ix+7)             ; a fork: the other road's offset,
        or a                    ; mul_s(fork, s) * 4 (px)
        jr z,.t3
        set 4,d
        push de
        call rd_muls
        add hl,hl
        add hl,hl
        ld a,(rd_j)
        add a,rd_fo&255
        ld e,a
        ld d,rd_fo/256
        ex de,hl
        ld (hl),e
        set 5,l
        ld (hl),d
        pop de
.t3:    ld hl,(road_water)      ; wet (wrapping)
        ld a,l
        sub (ix+0)
        ld l,a
        ld a,h
        sbc a,(ix+1)
        ld h,a
        ld e,(ix+3)             ; E = hw
        jp m,.wet
        or l
        jr z,.wet
        set 1,d                 ; under water: narrowed by min(wet, 255)
        ld a,h
        or a
        jr nz,.flood
        ld a,e
        sub l
        jr nc,.w1
.flood: xor a
.w1:    ld e,a
.wet:   ld a,(rd_j)
        ld l,a
        ld h,road_style/256
        ld (hl),d
        ld a,e
        call rd_mulu            ; hw = mul_u(w, s)
        ld a,(rd_j)
        add a,$80
        ld e,a
        ld d,road_bnd/256
        ex de,hl
        ld (hl),e
        set 5,l
        ld (hl),d
        set 6,l                 ; and the scale (+$C0, +$E0)
        ld (hl),b
        res 5,l
        ld (hl),c
        ; X += DX; DX += curve
        ld hl,(rd_x)
        ld de,(rd_dx)
        add hl,de
        ld (rd_x),hl
        ld a,(ix+2)
        ld l,a
        rla
        sbc a,a
        ld h,a
        add hl,de
        ld (rd_dx),hl
        ; the next boundary
        inc iy
        inc iy
        ld a,ixl
        add a,8
        ld ixl,a
        ld hl,rd_j
        inc (hl)
        ld a,(hl)
.far:   cp 0                    ; (road_far + 1)
        jp c,.bnd
        ld a,ixl                ; (as it was left: the ring's index)
        ld (rd_ri),a
        ret

; rd_mul8s8u (internal): HL = E (signed) * A (unsigned).
;@ rd_mul8s8u(A=u:u8, E=s:i8) -> HL=p:i16
;@   clobbers AF BC DE
;@   internal
;@   stack 2
rd_mul8s8u:
        bit 7,e
        jp z,mx_mul8u
        ld b,a
        ld a,e
        neg
        ld e,a
        ld a,b
        call mx_mul8u
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        ret

; rd_target (internal): A = the drawing's screen (scr_hi with the
; double buffer, else road_shadow), also in road_tgt.
;@ rd_target() -> A=hi:u8
;@   clobbers F
;@   internal
rd_target:
        ld a,(db_on)
        or a
        ld a,(scr_hi)
        jr nz,.t
        ld a,(road_shadow)
.t:     ld (road_tgt),a
        ret

; ---------------------------------------------------------------------
; road_draw: the ground rows, pair by pair from the nearest, each row
; with its runs (verge, kerb, road, centre line, road, kerb, verge on a
; stripe's A rows; verge, road, verge on its B rows and when wet),
; up to the crest; road_top = the first row drawn, and each
; boundary's crest row (road_clip) for the objects.
;@ road_draw()
;@   clobbers AF BC DE HL IX IY
;@   cost 2000..320000
; ---------------------------------------------------------------------
road_draw:
        call rd_target
        ld a,ROAD_BOT+1
        ld (road_top),a
        xor a
        ld (rd_j),a
.pair:  ld a,(road_top)         ; the crest row for objects at j
        ld l,a
        ld a,(rd_j)
        add a,road_clip&255
        ld e,l
        ld l,a
        ld h,road_clip/256
        ld (hl),e
        ; yn, yf
        ld a,(rd_j)
        ld l,a
        ld h,road_bnd/256
        ld e,(hl)
        set 5,l
        ld d,(hl)               ; DE = yn
        res 5,l
        inc l
        ld c,(hl)
        set 5,l
        ld b,(hl)               ; BC = yf
        ld h,b                  ; if yf >= yn: nothing
        ld l,c
        or a
        sbc hl,de
        jp p,.next0
        ; n = yn - yf
        ex de,hl
        push hl                 ; yn
        or a
        sbc hl,bc
        ld (rd_n),hl
        pop hl
        ; r_hi = (j = 0 ? ROAD_BOT : min(yn, ROAD_BOT)), then min(top - 1)
        ld a,(rd_j)
        or a
        jr z,.r191
        ld a,h
        or a
        jr nz,.hneg
        ld a,l
        cp ROAD_BOT+1
        jr c,.r1
.r191:  ld a,ROAD_BOT
        jr .r1
.hneg:  bit 7,h
        jr z,.r191
        xor a                   ; yn < 0: above the view
.r1:    ld e,a                  ; E = r_hi so far
        ld a,(road_top)
        dec a
        cp e
        jr nc,.r2
        ld e,a
.r2:    ld a,e
        ld (rd_rhi),a
        ; r_lo = max(yf + 1, 64)
        ld h,b
        ld l,c
        inc hl
        ld a,h
        or a
        jr nz,.lohi
        ld a,l
        cp 64
        jr nc,.lo1
        ld a,64
        jr .lo1
.lohi:  bit 7,h                 ; negative: 64; past 255: below the view
        ld a,64
        jr nz,.lo1
        ld a,ROAD_BOT+1
.lo1:   ld (rd_rlo),a
        ld d,a
        ld a,(rd_rhi)
        cp d
        jp c,.none
        ; the steps: (d * recip(n)) >> 8, signed, n clamped to 255
        ld hl,(rd_n)
        ld a,h
        or a
        jr z,.n1
        ld hl,255
.n1:    ld (rd_n),hl
        ld a,(rd_j)
        add a,$40
        ld l,a
        ld h,road_bnd/256
        call rd_steph
        ld (rd_sc),hl
        ld (.sc1+1),hl          ; (the row loop's steps: immediates)
        ld a,(rd_j)
        add a,$80
        ld l,a
        ld h,road_bnd/256
        call rd_steph
        ld (rd_sh),hl
        ld (.sh1+1),hl
        ld a,h                  ; the pairs' steps: 2 sc, 2 sh (24 bits)
        rla
        sbc a,a
        ld (.sh1h+1),a
        ld (.sh2h+1),a
        add hl,hl
        ld (.sh2+1),hl
        ld hl,(rd_sc)
        ld a,h
        rla
        sbc a,a
        ld (.sc1h+1),a
        ld (.sc2h+1),a
        add hl,hl
        ld (.sc2+1),hl
        ; t0 = yn - r_hi (signed)
        ld a,(rd_j)
        ld l,a
        ld h,road_bnd/256
        ld e,(hl)
        set 5,l
        ld d,(hl)
        ld a,(rd_rhi)
        ld l,a
        ld h,0
        ex de,hl
        or a
        sbc hl,de
        ld (rd_t0),hl
        ; ac = cx * 256 + 128 + sc * t0; ah likewise
        ld a,(rd_j)
        add a,$40
        ld de,(rd_sc)
        ld hl,rd_ac
        ld b,road_bnd/256
        call rd_acch
        ld a,(rd_j)
        add a,$80
        ld de,(rd_sh)
        ld hl,rd_ah
        ld b,road_bnd/256
        call rd_acch
        ld a,(rd_j)
        ld l,a
        ld h,road_style/256
        ld a,(hl)
        ld (rd_sty),a
        ld c,a                  ; rd_row's pattern offsets: the road
        and 1                   ; 16 + 8 parity, the verge 8 parity (+48
        rlca                    ; water, +64 the tunnel's wall); the
        rlca                    ; line's width mask (0: no line)
        rlca
        ld b,a
        add a,16
        ld (rd_row.pro+1),a
        ld a,b
        bit 1,c
        jr z,.v1
        add a,48
        jr .v2
.v1:    bit 2,c
        jr z,.v2
        add a,64
.v2:    ld (rd_row.pvo+1),a
        ld a,c
        and 8
        ld a,31
        jr z,.v3
        xor a
.v3:    ld (rd_row.mm+1),a
        ld a,c
        and 16                  ; a fork: the other road's step, and
        jr z,.nf                ; rd_row patched (when that changed)
        call rd_fstep
        ld a,16
        jr nz,.nf
        ld hl,rd_sty            ; (off the row at both ends: a plain pair)
        res 4,(hl)
        xor a
.nf:    ld hl,rd_fk
        cp (hl)
        call nz,rd_patch
        ; the rows, from r_hi up to r_lo
        ld a,(rd_rlo)
        ld (.rlo+1),a
        ld (.rlo2+1),a
        ld a,(rd_rhi)
        ld (rd_r),a
.row:   ld a,(rd_r)             ; a pair of rows (odd r and r - 1, one
.rlo:   cp 0                    ; char row) shares one row's runs (r_lo:
        jr z,.last              ; a single row, the last)
        and 1
        ld (rd_pair),a
        jr z,.single
        call rd_row
        ld hl,rd_r              ; a pair: one double step
        dec (hl)
        ld hl,(rd_ac)           ; ac += 2 sc (24 bits)
.sc2:   ld de,0
        add hl,de
        ld (rd_ac),hl
        ld a,(rd_ac+2)
.sc2h:  adc a,0
        ld (rd_ac+2),a
        ld hl,(rd_ah)           ; ah += 2 sh
.sh2:   ld de,0
        add hl,de
        ld (rd_ah),hl
        ld a,(rd_ah+2)
.sh2h:  adc a,0
        ld (rd_ah+2),a
        jr .pq2
.single: call rd_row
        ld hl,(rd_ac)           ; ac += sc (24 bits)
.sc1:   ld de,0
        add hl,de
        ld (rd_ac),hl
        ld a,(rd_ac+2)
.sc1h:  adc a,0
        ld (rd_ac+2),a
        ld hl,(rd_ah)           ; ah += sh
.sh1:   ld de,0
        add hl,de
        ld (rd_ah),hl
        ld a,(rd_ah+2)
.sh1h:  adc a,0
        ld (rd_ah+2),a
.pq2:   ld hl,rd_r
        ld a,(hl)
        dec (hl)
.rlo2:  cp 0
        jp nz,.row
.fin:   ld a,(rd_rlo)
        ld (road_top),a
        jr .next
.last:  xor a
        ld (rd_pair),a
        call rd_row
        jr .fin
.none:  ; no row shows: the top moves up to yf + 1 if that is above it
        ld a,(road_top)
        ld e,a
        ld a,(rd_rlo)
        cp e
        jr nc,.next
        ld (road_top),a
        jr .next
.skip:
.next0:
.next:  ld hl,rd_j
        inc (hl)
        ld a,(road_far)
        cp (hl)
        jp nz,.pair
        ld a,(road_far)         ; the far end's crest row
        add a,road_clip&255
        ld l,a
        ld h,road_clip/256
        ld a,(road_top)
        ld (hl),a
        ret

; rd_steph (internal): HL = boundary j's value (lo; hi +$20: in road_bnd
; cx +$40, hw +$80; rd_fo): HL = the 8.8 step from j to j+1 over rd_n
; rows.
;@ rd_steph(HL=src:ptr) -> HL=delta:i16
;@   clobbers AF BC DE
;@   internal
;@   stack 8
rd_steph:
        ld e,(hl)
        inc l
        ld c,(hl)
        set 5,l
        ld b,(hl)
        dec l
        ld d,(hl)               ; DE = v(j), BC = v(j+1)
        ld h,b
        ld l,c
        or a
        sbc hl,de               ; d (wrapping, as i16)
        ld a,(rd_n+1)           ; n < 2: no step
        or a
        jr nz,.go
        ld a,(rd_n)
        cp 2
        jr nc,.go
        ld hl,0
        ret
.go:    ld a,h                  ; |d|, sign in A bit 7
        push af
        bit 7,h
        jr z,.p
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        bit 7,h                 ; (-32768: 32767)
        jr z,.p
        ld hl,32767
.p:     push hl
        ld hl,(rd_n)            ; the reciprocal
        add hl,hl
        ld de,road_recip
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        pop hl
        ex de,hl                ; (DE = |d|: mx_mul16's short way when < 256)
        call mx_mul16           ; DEHL = |d| * recip
        ; >> 8, clamped to 32767
        ld a,d
        or a
        jr nz,.big
        ld a,e
        cp $80
        jr nc,.big
        ld l,h
        ld h,e
        jr .sg
.big:   ld hl,32767
.sg:    pop af
        rla
        ret nc
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        ret

; rd_acch (internal): HL = an accumulator (3 bytes), B:A = boundary j's
; value (lo; hi +$20), DE = the step: acc = v * 256 + 128 + step * t0
; (24 bits).
;@ rd_acch(HL=acc:ptr, A=off:u8, B=page:u8, DE=delta:i16)
;@   clobbers AF BC DE HL
;@   internal
;@   stack 12
rd_acch:
        push hl
        ld l,a
        ld h,b
        ld c,(hl)
        set 5,l
        ld b,(hl)               ; BC = v
        push bc
        ; step * t0: |step| * |t0|, the sign of both
        ld hl,(rd_t0)
        ld a,h
        or l
        jr nz,.mul
        ld e,a                  ; (t0 = 0: no product)
        jr .s3
.mul:   ld a,d
        xor h
        push af                 ; bit 7: negative
        bit 7,d
        jr z,.s1
        xor a
        sub e
        ld e,a
        sbc a,a
        sub d
        ld d,a
.s1:    bit 7,h
        jr z,.s2
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.s2:    ex de,hl                ; (DE = |t0|: the short way)
        call mx_mul16           ; DEHL; keep E:H:L
        pop af
        rla
        jr nc,.s3
        xor a                   ; negate 24 bits
        sub l
        ld l,a
        ld a,0
        sbc a,h
        ld h,a
        ld a,0
        sbc a,e
        ld e,a
.s3:    ; + v * 256 + 128
        ld a,l
        add a,128
        ld l,a
        pop bc
        ld a,h
        adc a,c
        ld h,a
        ld a,e
        adc a,b
        ld e,a
        ex de,hl                ; E:D:... -> store
        pop hl
        ld (hl),e               ; (E = the low byte now: D:E were H:L)
        inc hl
        ld (hl),d
        inc hl
        ld (hl),a
        ret

; rd_row (internal): row rd_r from the accumulators and rd_sty: its
; runs pushed into road_runs (end byte, RIGHT[end bit], -, pattern),
; then rd_write (or rd_write2 for a pair of rows).
;@ rd_row()
;@   clobbers AF BC DE HL IX
;@   internal
rd_row:
        ld a,(rd_r)             ; the line's pattern bytes (pairs: r & 6;
        and 6                   ; the offsets are road_draw's, by style)
        ld e,a                  ; E = the line (row & 7)
        ld h,road_pats/256
.pro:   add a,0                 ; the road (2 + parity)
        ld l,a
        ld a,(hl)
        ld (rd_pr),a
.pvo:   ld a,0                  ; the verge (0 + parity; water 6 + parity,
        add a,e                 ; the tunnel's wall 8 + parity)
        ld l,a
        ld a,(hl)
        ld (rd_pv),a
        ; hw = clamp(ah >> 8, 0, 1023) -> BC
        ld hl,(rd_ah+1)
        bit 7,h
        jr z,.h1
        ld hl,0
.h1:    ld a,h
        cp 4
        jr c,.h2
        ld hl,1023
.h2:    ld b,h
        ld c,l
        ; cx = clamp(ac >> 8, -4096, 4095) -> DE
        ld hl,(rd_ac+1)
        ld a,h
        add a,$10
        cp $20
        jr c,.c2
        bit 7,h
        ld hl,4095
        jr z,.c2
        ld hl,-4096
.c2:    ex de,hl
        ld (rd_hwv),bc
        ; the runs (end byte, RIGHT[end bit], -, pattern), last first,
        ; pushed down to road_runs (an interrupt's pushes land below,
        ; where runs still to come go)
        ld (rd_sp),sp
        ld a,(rd_sty)
        and 3
        jp nz,.three
        ; a stripe's A row: verge, kerb, road, line, road, kerb, verge
        ; (and at a fork the other road's verge and road, 2 runs more:
        ; the SP and the LD BCs below are patched to CALLs by rd_patch)
.spa:   ld sp,road_runs+28
        ld a,(rd_pv)            ; the last, to 256
        push af
        ld hl,$FF20
        push hl
        ld h,d                  ; p2 = cx - hw (kept in rd_p5 for p1)
        ld l,e
        or a
        sbc hl,bc
        ld (rd_p5),hl
        ld a,b                  ; k = hw >> 3 (hw < 1024: B < 4)
        rrca
        rrca
        rrca
        ld h,rd_itab/256
        ld l,c
        or (hl)
        ld (rd_k),a
        ld l,a                  ; p6 = cx + hw + k
        ld h,0
        add hl,bc
        add hl,de
        rrca                    ; m = hw >> 5 (0 without the line)
        rrca
.mm:    and 31
        ld (rd_m),a
        ld b,road_pats/256      ; the kerb (4), the line (5)
        ld a,(rd_r)
        and 6
        add a,32
        ld c,a
        ld a,(bc)
        ld (rd_pk),a
        set 3,c
        ld a,(bc)
        ld (rd_pl),a
.f1:    ld bc,rd_fkr            ; (CALL at a fork: the other road on the right)
        ld a,h                  ; -> BC: the end's byte and RIGHT[its bit]
        or a
        jp nz,.o1             ; (off the row: out of line, below)
        ld h,rd_mtab/256        ; (H = 0 here)
        ld b,(hl)
        inc h
        ld c,(hl)
.d1:    ld a,(rd_pk)
        push af
        push bc
        ld hl,(rd_hwv)          ; p5 = cx + hw
        add hl,de
        ld a,h                  ; -> BC: the end's byte and RIGHT[its bit]
        or a
        jp nz,.o2             ; (off the row: out of line, below)
        ld h,rd_mtab/256        ; (H = 0 here)
        ld b,(hl)
        inc h
        ld c,(hl)
.d2:    ld a,(rd_pr)
        push af
        push bc
        ld a,(rd_m)             ; p4 = cx + m
        add a,e
        ld l,a
        ld a,d
        adc a,0
        ld h,a
        ld a,h                  ; -> BC: the end's byte and RIGHT[its bit]
        or a
        jp nz,.o3             ; (off the row: out of line, below)
        ld h,rd_mtab/256        ; (H = 0 here)
        ld b,(hl)
        inc h
        ld c,(hl)
.d3:    ld a,(rd_pl)
        push af
        push bc
        ld a,(rd_m)             ; p3 = cx - m
        ld l,a
        ld a,e
        sub l
        ld l,a
        ld a,d
        sbc a,0
        ld h,a
        ld a,h                  ; -> BC: the end's byte and RIGHT[its bit]
        or a
        jp nz,.o4             ; (off the row: out of line, below)
        ld h,rd_mtab/256        ; (H = 0 here)
        ld b,(hl)
        inc h
        ld c,(hl)
.d4:    ld a,(rd_pr)
        push af
        push bc
        ld hl,(rd_p5)           ; p2
        ld a,h                  ; -> BC: the end's byte and RIGHT[its bit]
        or a
        jp nz,.o5             ; (off the row: out of line, below)
        ld h,rd_mtab/256        ; (H = 0 here)
        ld b,(hl)
        inc h
        ld c,(hl)
.d5:    ld a,(rd_pk)
        push af
        push bc
        ld hl,(rd_p5)           ; p1 = p2 - k
        ld a,(rd_k)
        neg
        jr z,.k0
        add a,l
        ld l,a
        jr c,.k0
        dec h
.k0:
        ld a,h                  ; -> BC: the end's byte and RIGHT[its bit]
        or a
        jp nz,.o6             ; (off the row: out of line, below)
        ld h,rd_mtab/256        ; (H = 0 here)
        ld b,(hl)
        inc h
        ld c,(hl)
.d6:    ld a,(rd_pv)
        push af
        push bc
.f2:    ld bc,rd_fkl            ; (CALL at a fork: the other road on the left)
        jp .end
.three:
.spt:   ld sp,road_runs+12      ; B rows and wet ones: verge, road, verge
        ld a,(rd_pv)
        push af
        ld bc,$FF20
        push bc
        ld hl,(rd_hwv)          ; p2 = cx + hw
        add hl,de
.f3:    ld bc,rd_fkr
        ld a,h                  ; -> BC: the end's byte and RIGHT[its bit]
        or a
        jp nz,.o7             ; (off the row: out of line, below)
        ld h,rd_mtab/256        ; (H = 0 here)
        ld b,(hl)
        inc h
        ld c,(hl)
.d7:    ld a,(rd_pr)
        push af
        push bc
        ex de,hl                ; p1 = cx - hw
        ld bc,(rd_hwv)
        or a
        sbc hl,bc
        ld a,h                  ; -> BC: the end's byte and RIGHT[its bit]
        or a
        jp nz,.o8             ; (off the row: out of line, below)
        ld h,rd_mtab/256        ; (H = 0 here)
        ld b,(hl)
        inc h
        ld c,(hl)
.d8:    ld a,(rd_pv)
        push af
        push bc
.f4:    ld bc,rd_fkl
.end:   ld a,(rd_r)             ; the row's address
        ld l,a
        ld h,road_rowlo/256
        ld e,(hl)
        inc h
        ld a,(road_tgt)
        add a,(hl)
        ld h,a
        ld l,e
        ld a,(rd_pair)
        or a
        jp z,rd_write
        jp rd_write2
.o1:    ld bc,$FF00             ; an end before the row: byte 0
        bit 7,h
        jp nz,.d1
        ld c,32                 ; past it: byte 32
        jp .d1
.o2:    ld bc,$FF00             ; an end before the row: byte 0
        bit 7,h
        jp nz,.d2
        ld c,32                 ; past it: byte 32
        jp .d2
.o3:    ld bc,$FF00             ; an end before the row: byte 0
        bit 7,h
        jp nz,.d3
        ld c,32                 ; past it: byte 32
        jp .d3
.o4:    ld bc,$FF00             ; an end before the row: byte 0
        bit 7,h
        jp nz,.d4
        ld c,32                 ; past it: byte 32
        jp .d4
.o5:    ld bc,$FF00             ; an end before the row: byte 0
        bit 7,h
        jp nz,.d5
        ld c,32                 ; past it: byte 32
        jp .d5
.o6:    ld bc,$FF00             ; an end before the row: byte 0
        bit 7,h
        jp nz,.d6
        ld c,32                 ; past it: byte 32
        jp .d6
.o7:    ld bc,$FF00             ; an end before the row: byte 0
        bit 7,h
        jp nz,.d7
        ld c,32                 ; past it: byte 32
        jp .d7
.o8:    ld bc,$FF00             ; an end before the row: byte 0
        bit 7,h
        jp nz,.d8
        ld c,32                 ; past it: byte 32
        jp .d8

; rd_patch (internal): A = 16 (a fork) or 0, HL = rd_fk: rd_row's
; runs start 8 bytes higher at a fork and its 4 LD BCs become CALLs.
;@ rd_patch(A=fork:u8, HL=state:ptr)
;@   clobbers AF BC
;@   internal
rd_patch:
        ld (hl),a
        or a
        ld a,$01                ; LD BC,nn
        ld bc,((road_runs+12)&255)*256+((road_runs+28)&255)
        jr z,.p
        ld a,$CD                ; CALL nn
        ld bc,((road_runs+20)&255)*256+((road_runs+36)&255)
.p:     ld (rd_row.f1),a
        ld (rd_row.f2),a
        ld (rd_row.f3),a
        ld (rd_row.f4),a
        ld a,c
        ld (rd_row.spa+1),a
        ld a,b
        ld (rd_row.spt+1),a
        ret

; rd_fstep (internal): at a fork pair j: the other road's offset step
; (none at j + 1 without a fork: 0 there), accumulator and pair step;
; Z (and none of them) when the other road is off the row on the same
; side at both ends (rd_off).
;@ rd_fstep() -> NZ=fork:bool
;@   clobbers AF BC DE HL
;@   internal
;@   stack 14
rd_fstep:
        ld a,(rd_j)
        inc a
        ld l,a
        ld h,road_style/256
        bit 4,(hl)
        jr nz,.f
        add a,rd_fo&255
        ld l,a
        ld h,rd_fo/256
        ld (hl),0
        set 5,l
        ld (hl),0
.f:     ld a,(rd_j)
        call rd_off
        ld c,a
        ld a,(rd_j)
        inc a
        push bc
        call rd_off
        pop bc
        and c
        jr z,.on
        xor a
        ret
.on:    ld a,(rd_j)
        add a,rd_fo&255
        ld l,a
        ld h,rd_fo/256
        call rd_steph
        ld (rd_so),hl
        ld a,h                  ; 2 so (24 bits)
        rla
        sbc a,a
        add hl,hl
        ld (rd_so2),hl
        ld (rd_so2+2),a
        ld de,(rd_so)
        ld a,(rd_j)
        add a,rd_fo&255
        ld b,rd_fo/256
        ld hl,rd_ao
        call rd_acch
        or 1                    ; (NZ)
        ret

; rd_off (internal): A = boundary j: A = 1 when its other road is off the
; row's right (cx + fo - hw >= 260, fo >= 0), 2 off its left (cx + fo +
; hw < -4, fo < 0), else 0.
;@ rd_off(A=j:u8) -> A=off:u8
;@   clobbers F BC DE HL
;@   internal
rd_off:
        ld l,a
        ld h,road_bnd/256
        set 6,l
        ld e,(hl)
        set 5,l
        ld d,(hl)               ; DE = cx
        ld a,l
        add a,$20
        ld l,a
        ld c,(hl)
        set 5,l
        ld b,(hl)               ; BC = hw
        ld a,l
        and $1F
        add a,rd_fo&255
        ld l,a
        ld h,rd_fo/256
        ld a,(hl)
        set 5,l
        ld h,(hl)
        ld l,a                  ; HL = fo
        ld a,h
        add hl,de
        rla
        jr c,.left
        or a
        sbc hl,bc
        ld de,-260
        add hl,de
        ld a,1
        bit 7,h
        ret z
        xor a
        ret
.left:  add hl,bc
        ld de,4
        add hl,de
        ld a,2
        bit 7,h
        ret nz
        xor a
        ret

; rd_fkr (internal, called from rd_row at a fork with SP on the runs:
; it pops its return): HL = this road's right outer edge, DE = its
; centre: the row's offset (from rd_ao, stepped on), and with the
; other road on the right its runs pushed
; (the verge to it, the road), cut at the edge. HL, DE kept.
;@ rd_fkr(HL=edge:i16, DE=cx:i16)
;@   clobbers AF BC IX
;@   internal
rd_fkr:
        pop ix
        ld (rd_e),hl
        ld (rd_cxv),de
        ld hl,(rd_ao+1)         ; the offset: clamp(ao >> 8, -4096, 4095)
        ld a,h
        add a,$10
        cp $20
        jr c,.c
        bit 7,h
        ld hl,4095
        jr z,.c
        ld hl,-4096
.c:     ld (rd_fov),hl
        ld hl,(rd_ao)           ; ao += so (or 2 so for a pair)
        ld a,(rd_pair)
        or a
        jr nz,.two
        ld de,(rd_so)
        ld a,d
        rla
        sbc a,a
        jr .add
.two:   ld de,(rd_so2)
        ld a,(rd_so2+2)
.add:   add hl,de
        ld (rd_ao),hl
        ld c,a
        ld a,(rd_ao+2)
        adc a,c
        ld (rd_ao+2),a
        ld a,(rd_fov+1)
        rla
        jr c,.x                 ; (on the left: rd_fkl)
        ld hl,(rd_fov)          ; F = cx + fo
        ld de,(rd_cxv)
        add hl,de
        ld bc,(rd_hwv)
        ld d,h
        ld e,l                  ; DE = F
        or a
        sbc hl,bc               ; a = F - hw: off the row's right end
        ld a,h                  ; (a >= 256): no runs (rd_row's SP start
        dec a                   ; leaves room)
        jp p,.x
        ld (rd_px),hl           ; (a, kept)
        ex de,hl
        add hl,bc               ; b = F + hw, after the edge: max(b, e)
        ld de,(rd_e)
        or a
        sbc hl,de
        add hl,de               ; (S from the SBC)
        jp p,.b1
        ex de,hl
.b1:    call .end
        ld a,(rd_pr)
        push af
        push bc
        ld hl,(rd_px)           ; max(a, e)
        ld de,(rd_e)
        or a
        sbc hl,de
        add hl,de
        jp p,.a1
        ex de,hl
.a1:    call .end
        ld a,(rd_pv)
        push af
        push bc
.x:     ld de,(rd_cxv)
        ld hl,(rd_e)
        jp (ix)
; .end (and rd_fkl's): HL = a run's end: BC = RIGHT[its bit], its byte
; (rd_row's conversion; SP on the runs: one CALL's room below them).
.end:   ld a,h
        or a
        jr nz,.o
        ld h,rd_mtab/256
        ld b,(hl)
        inc h
        ld c,(hl)
        ret
.o:     ld bc,$FF00
        bit 7,h
        ret nz
        ld c,32
        ret

; rd_fkl (internal, as rd_fkr): with the other road on the left, its
; runs (the verge, the road up to this road's left outer edge) pushed.
;@ rd_fkl()
;@   clobbers AF BC DE HL IX
;@   internal
rd_fkl:
        pop ix
        ld a,(rd_fov+1)
        rla
        jr nc,.x
        ld hl,(rd_cxv)          ; the left outer edge: e1 = 2 cx - e6
        add hl,hl
        ld bc,(rd_e)
        or a
        sbc hl,bc
        ld (rd_e),hl
        ld hl,(rd_fov)          ; F = cx + fo
        ld de,(rd_cxv)
        add hl,de
        ld bc,(rd_hwv)
        ld d,h
        ld e,l                  ; DE = F
        add hl,bc               ; b = F + hw: off the row's left end: no
        bit 7,h                 ; runs
        jr nz,.x
        ex de,hl                ; a = F - hw (kept)
        or a
        sbc hl,bc
        ld (rd_px),hl
        ex de,hl                ; min(b, e)
        ld de,(rd_e)
        or a
        sbc hl,de
        add hl,de               ; (S from the SBC)
        jp m,.b1
        ex de,hl
.b1:    call rd_fkr.end
        ld a,(rd_pr)
        push af
        push bc
        ld hl,(rd_px)           ; min(a, e)
        ld de,(rd_e)
        or a
        sbc hl,de
        add hl,de
        jp m,.a1
        ex de,hl
.a1:    call rd_fkr.end
        ld a,(rd_pv)
        push af
        push bc
.x:     jp (ix)

rd_pair     equ ROAD_TAB+$2CA       ; 1: the row and the one above it
rd_pv       equ ROAD_TAB+$2C0       ; the row's verge, road, kerb, line bytes
rd_pr       equ ROAD_TAB+$2C1
rd_pk       equ ROAD_TAB+$2C2
rd_pl       equ ROAD_TAB+$2C3
rd_k        equ ROAD_TAB+$2C4
rd_m        equ ROAD_TAB+$2C5
rd_sp       equ ROAD_TAB+$2C6
rd_hwv      equ ROAD_TAB+$2E4       ; the row's hw, p5 (2 each)
rd_p5       equ ROAD_TAB+$2E6
rd_sc2      equ ROAD_TAB+$2E8       ; a pair's steps, 2 sc and 2 sh (3 each)
rd_sh2      equ ROAD_TAB+$2EB

; rd_write (internal): HL = the row's first byte (32-aligned); its runs
; at road_runs, read with POP (an interrupt's pushes land on runs
; already read, and on the free bytes below the list): C = the end's
; byte (0-32), B = RIGHT[its bit], A = the pattern. E = the partial
; byte, D = RIGHT[the bit the run starts at]; IX = the fill's way back.
; Entered with SP at road_runs (rd_row's pushes), the caller's in rd_sp.
;@ rd_write(HL=row:ptr)
;@   clobbers AF BC DE HL IX
;@   internal
rd_write:
        ld de,$FF00
        ld ix,.back
.run:   pop bc
        pop af
        ld (.fp+1),a
        xor e                   ; the partial byte, P from the run's start
        and d
        xor e
        ld e,a
        ld a,l
        and 31
        neg
        add a,c                 ; A = bytes to the end's byte
        jr z,.same
        ld (hl),e               ; the partial byte is done
        inc l
        dec a
        jr z,.one
        add a,a                 ; n - 1 full bytes: enter the chain there
        neg
        add a,rd_fend&255
        ld (.j+1),a
.fp:    ld a,0
.j:     jp rd_fill
.back:  ld e,a                  ; the end's byte starts as P
        ld d,b
        bit 5,c                 ; (the end at byte 32: the row is done)
        jr z,.run
        ld sp,(rd_sp)
        ret
.one:   ld a,(.fp+1)
        ld e,a
        ld d,b
        bit 5,c
        jr z,.run
        ld sp,(rd_sp)
        ret
.same:  ld d,b
        jr .run

; rd_write2 (internal): rd_write for a pair of rows (HL and HL - 256).
;@ rd_write2(HL=row:ptr)
;@   clobbers AF BC DE HL IX
;@   internal
rd_write2:
        ld de,$FF00
.run:   pop bc
        pop af
        ld (.fp+1),a
        xor e                   ; the partial byte, P from the run's start
        and d
        xor e
        ld e,a
        ld a,l
        and 31
        neg
        add a,c                 ; A = bytes to the end's byte
        jr z,.same
        ld (hl),e               ; the partial byte is done
        dec h
        ld (hl),e
        inc h
        inc l
        dec a
        jr z,.one
        add a,a                 ; n - 1 full bytes: 4 (n - 1) back
        add a,a
        neg
        add a,rd_fend2&255
        ld (.j+1),a
        ld d,h                  ; DE = the row above
        dec d
        ld e,l
.fp:    ld a,0
.j:     jp rd_fill2
.back:  ld e,a                  ; the end's byte starts as P
        ld d,b
        bit 5,c                 ; (the end at byte 32: the row is done)
        jr z,.run
        ld sp,(rd_sp)
        ret
.one:   ld a,(.fp+1)
        ld e,a
        ld d,b
        bit 5,c
        jr z,.run
        ld sp,(rd_sp)
        ret
.same:  ld d,b
        jr .run

        align 256
; rd_fill2, rd_fill (internal): the fill chains, entered part way (a
; byte, or a pair of rows' bytes, an entry); rd_fill back by JP (IX),
; rd_fill2 (HL and DE = HL - 256) to rd_write2.back.
;@ rd_fill2(HL=dst:ptr, DE=dst2:ptr, A=fill:u8)
;@   clobbers DE HL
;@   internal
rd_fill2:
        rept 32
        ld (hl),a
        ld (de),a
        inc l
        inc e
        endr
;@ rd_fend2(HL=dst:ptr, DE=dst2:ptr, A=fill:u8)
;@   internal
rd_fend2: jp rd_write2.back
        assert rd_fill2/256 = rd_fend2/256

        align 128
;@ rd_fill(HL=dst:ptr, A=fill:u8, IX=back:ptr)
;@   clobbers HL
;@   internal
rd_fill:
        rept 32
        ld (hl),a
        inc l
        endr
;@ rd_fend(HL=dst:ptr, A=fill:u8, IX=back:ptr)
;@   internal
rd_fend: jp (ix)
        assert rd_fill/256 = rd_fend/256
        assert rd_fill = rd_fill2+256   ; (the room before it not overrun)

; ---------------------------------------------------------------------
; road_sky: the rows above the ground (64 up to road_top): plain sky
; (0), then the skyline band (16 rows of the panorama at road_pano, 32
; bytes a row, from byte road_skyx, wrapping) with its bottom on the
; horizon, then under the horizon the far ground (pattern 10). Only the
; rows not known to hold it already on this screen: from the first row
; the road or rsp_draw wrote since (rd_sclean), from the band if the
; panorama moved, all if the horizon moved.
;@ road_sky()
;@   clobbers AF BC DE HL IX
;@   cost 300..30000
; ---------------------------------------------------------------------
road_sky:
        call rd_ceil
        call rd_target
        ld hl,rd_sclean         ; this screen's plain rows known clean
        rla
        jr nc,.s0
        inc hl
.s0:    ld (rd_scp),hl
        ld a,(rd_cf)            ; a ceiling: every row, none known clean
        ld c,a
        ld a,(rd_cc)
        cp c
        jr z,.s0b
        ld (hl),64
.s0b:
        ld a,(rd_hz)            ; the band's first row
        sub 16
        cp 64
        jr nc,.s1
        ld a,64
.s1:    ld (rd_band),a
        ld de,rd_shz-rd_sclean  ; the horizon this screen last had: else all
        add hl,de
        ld a,(rd_hz)
        cp (hl)
        ld (hl),a
        ld a,64
        jr nz,.lp
        inc hl                  ; the panorama's place: else from the band
        inc hl
        ld a,(road_skyx)
        cp (hl)
        ld (hl),a
        ld hl,(rd_scp)
        ld a,(hl)               ; from the first row not known clean
        jr z,.lp
        ld a,(rd_band)
        cp (hl)
        jr c,.lp
        ld a,(hl)
.lp:    ld (rd_r),a
        ld e,a
        ld a,(road_top)
        cp e
        jr z,.done
        jr c,.done
        ld a,e                  ; HL = the row's address
        ld l,a
        ld h,road_rowlo/256
        ld c,(hl)
        inc h
        ld a,(road_tgt)
        add a,(hl)
        ld h,a
        ld l,c
        ld a,(rd_cc)            ; the tunnel's ceiling: rows cf..cc-1
        cp e
        jr c,.nc
        jr z,.nc
        ld a,(rd_cf)
        dec a
        cp e
        jr nc,.nc
        ld a,e
        and 7
        add a,88                ; (pattern 11)
        jr .pat
.nc:    ld a,(rd_hz)
        ld d,a                  ; D = the horizon
        ld a,e
        cp d
        jr nc,.far
        add a,16
        cp d
        jr nc,.band
        xor a                   ; plain sky
.fill:  ld ix,.next
        jp rd_fill
.far:   and 7
        add a,80
.pat:   ld c,a
        ld b,road_pats/256
        ld a,(bc)
        jr .fill
.band:  sub d                   ; the band's row: r + 16 - hz
        ex de,hl                ; DE = the destination
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl               ; * 32
        ld bc,(road_pano)
        add hl,bc
        push hl                 ; the row's start
        ld a,(road_skyx)
        and 31
        ld c,a
        ld b,0
        add hl,bc
        ld a,32
        sub c                   ; bytes to the panorama's end
        cp 32
        jr c,.two
        ld bc,32
        ldir
        pop hl
        jr .next
.two:   ld c,a
        ld b,0
        ldir
        pop hl                  ; the rest from the start
        neg
        add a,32
        ld c,a
        ldir
.next:  ld a,(rd_r)
        inc a
        jp .lp
.done:  ld a,(rd_cf)            ; clean now above the road (with a
        ld c,a                  ; ceiling: none)
        ld a,(rd_cc)
        cp c
        ld a,64
        jr nz,.dc
        ld a,(road_top)
.dc:    ld hl,(rd_scp)
        ld (hl),a
        ret

; rd_ceil (internal): the tunnel's ceiling rows rd_cf..rd_cc-1, clamped
; to 64..road_top (equal: none): the nearest run of tunnel boundaries,
; from its mouth's face (FACE above boundary ja; the view's top when ja
; is 0) down to the roof (ROOF) over its far end je (the first boundary
; after ja without the tunnel, or road_far).
;@ rd_ceil()
;@   clobbers AF BC DE HL
;@   internal
;@   stack 10
rd_ceil:
        ld a,64
        ld (rd_cf),a
        ld (rd_cc),a
        ld hl,road_style
        ld a,(road_far)
        inc a
        ld b,a
.a:     bit 2,(hl)
        jr nz,.ja
        inc l
        djnz .a
        ret
.ja:    ld a,l
        push af                 ; ja
.b:     dec b
        jr z,.je
        inc l
        bit 2,(hl)
        jr nz,.b
.je:    ld a,l
        ld e,ROAD_ROOF
        call rd_roofy
        call rd_clrow
        ld (rd_cc),a
        pop af
        or a
        ret z
        ld e,ROAD_FACE
        call rd_roofy
        call rd_clrow
        ld (rd_cf),a
        ret

; rd_roofy (internal): HL = y(j) - mul_u(E, s(j)) for A = j.
;@ rd_roofy(A=j:u8, E=h:u8) -> HL=y:i16
;@   clobbers AF BC DE
;@   internal
;@   stack 6
rd_roofy:
        push af
        add a,$C0
        ld l,a
        ld h,road_bnd/256
        ld c,(hl)
        set 5,l
        ld b,(hl)
        ld a,e
        call rd_mulu
        ex de,hl
        pop af
        ld l,a
        ld h,road_bnd/256
        ld a,(hl)
        set 5,l
        ld h,(hl)
        ld l,a
        or a
        sbc hl,de
        ret


rd_sclean   equ ROAD_TAB+$2CB       ; per screen: the plain sky is clean above this row
rd_scp      equ ROAD_TAB+$2CD       ; (2)
rd_band     equ ROAD_TAB+$2CF
rd_shz      equ ROAD_TAB+$2E0       ; per screen: the horizon, the panorama's place last drawn
rd_ssx      equ ROAD_TAB+$2E2
; ---------------------------------------------------------------------
; road_attrs: the view's colours (char rows 8-21: road_colours' sky
; above the horizon, 8 c < hz, the ground's below) on the drawing
; screen, when its horizon row changed since that screen's last.
;@ road_attrs()
;@   clobbers AF BC E HL
;@   cost 150..6500
;@   stack 2
; ---------------------------------------------------------------------
road_attrs:
        call rd_target
        ld hl,road_hzc
        cp $40
        jr z,.s0
        inc hl
.s0:    ld a,(rd_hz)
        add a,7
        rrca
        rrca
        rrca
        and 31                  ; the first ground char row
        cp (hl)
        ret z
        ld (hl),a
        ld c,a
        ld a,1
        ld (rd_dirty),a
        ld a,(road_tgt)
        add a,$19               ; char row 8's attributes
        ld h,a
        ld l,0
        ld b,8
.row:   ld a,b
        cp c
        ld a,(road_colours)
        jr c,.a
        ld a,(road_colours+1)
.a:     ld e,32
.c:     ld (hl),a
        inc hl
        dec e
        jr nz,.c
        inc b
        ld a,b
        cp ROAD_BOT/8+1
        jr nz,.row
        ret

; ---------------------------------------------------------------------
; road_copy: 48K: the shadow's view (rows 64-175 of the screen-layout
; buffer at road_shadow * 256) to the screen, top to bottom, after a
; wait of ROAD_WAIT T. It must start copying behind the beam (row 64 is
; read at 28,672 T after the interrupt) and, slower than the beam (about
; 650 T a row; 32 LDIs a line, a char row's colours first when
; road_attrs changed them), it stays behind it into the next frame and
; ends before the beam comes round to the rows it still has to write.
; So every frame shows one whole picture (tests/road_render.rs and
; tests/tideway.rs check it on the 48K). Call it just after an
; interrupt, and set ROAD_WAIT to 28,700 less the time from the
; interrupt to the call (Tideway: 28300). After a late update, wait for
; the next interrupt first: frame_sync returns at once after an overrun,
; so spin on `frames`. The copy takes about 1.05 frames, so it may
; start up to ~12,000 T late (~22,000 when no colours are copied).
;@ road_copy()
;@   clobbers AF BC DE HL
;@   cost 90000..110000
;@   requires interrupts on
;@   stack 0
; ---------------------------------------------------------------------
road_copy:
        ld bc,ROAD_WAIT/26
.w:     dec bc
        ld a,b
        or c
        jr nz,.w
        ld a,(road_shadow)      ; the shadow's page offset from the screen's
        sub $40
        ld (.sh+1),a
        ld a,64
.row:   ld (rd_r),a             ; a char row: its colours, then 8 lines
        ld l,a
        ld a,(rd_dirty)
        or a
        jr z,.px0
        ld a,l
        rrca
        rrca
        rrca
        and 31
        ld e,a                  ; char row: offset 32 * c from $1800
        ld d,0
        ex de,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,h
        add a,$58
        ld d,a
        ld e,l
        ld a,(.sh+1)
        add a,d
        ld h,a
        rept 32
        ldi
        endr
        ld a,(rd_r)
        ld l,a
.px0:   ld h,road_rowlo/256     ; its first line: DE on the screen, HL in
        ld e,(hl)               ; the shadow
        inc h
        ld a,(hl)
        add a,$40
        ld d,a
        ld l,e
.sh:    add a,0
        ld h,a
.line:
        rept 32
        ldi
        endr
        ld a,l                  ; the next line: back 32, down a page
        sub 32
        ld l,a
        ld e,a
        jr c,.wr                ; (32 bytes from 224: the carry did it)
        inc h
        inc d
.wr:    ld a,d
        and 7
        jp nz,.line
        ld a,(rd_r)
        add a,8
        cp ROAD_BOT+1
        jp c,.row
        xor a
        ld (rd_dirty),a
        ret

; ---------------------------------------------------------------------
; road_collect: the ring's roadside objects at the boundaries in view,
; far to near, into road_objs (road_obj: x, y, s, clip, kind, j);
; A = how many (road_nobj).
;@ road_collect() -> A=count:u8
;@   clobbers F BC DE HL IX
;@   cost 2500..14000
;@   stack 4
; ---------------------------------------------------------------------
road_collect:
        ld ix,road_objs
        xor a
        ld (road_nobj),a
        ld a,(road_far)
.lp:    ld (rd_j),a
        ld e,a                  ; the ring's entry of slot s0 + j + 2
        ld a,(road_cam+1)
        add a,2
        add a,e
        and 31
        add a,a
        add a,a
        add a,a
        add a,5
        ld l,a
        ld h,road_ring/256
        ld a,(hl)               ; obj
        or a
        jr z,.next
        ld (ix+7),a
        inc l
        ld a,(hl)               ; objx
        push af
        ld a,(rd_j)
        ld (ix+8),a
        add a,road_clip&255
        ld l,a
        ld h,road_clip/256
        ld a,(hl)
        ld (ix+6),a
        ld a,(rd_j)             ; y, s
        ld l,a
        ld h,road_bnd/256
        ld a,(hl)
        ld (ix+2),a
        set 5,l
        ld a,(hl)
        ld (ix+3),a
        set 6,l
        ld b,(hl)               ; (s hi at +$E0)
        res 5,l
        ld c,(hl)
        ld (ix+4),c
        ld (ix+5),b
        pop af                  ; x = cx + mul_s(objx, s)
        call rd_muls
        ld a,(rd_j)
        add a,$40
        ld e,a
        ld d,road_bnd/256
        ld a,(de)
        add a,l
        ld (ix+0),a
        set 5,e
        ld a,(de)
        adc a,h
        ld (ix+1),a
        ld de,10
        add ix,de
        ld hl,road_nobj
        inc (hl)
        ld a,(hl)
        cp 32
        jr z,.done
.next:  ld a,(rd_j)
        sub 1
        jr nc,.lp
.done:  ld a,(road_nobj)
        ret

; ---------------------------------------------------------------------
; road_place: HL = a road_obj to fill, DE = the distance ahead (8.8
; slots from the camera): x, y and
; s between the two boundaries around it (linear), clip and j of the
; nearer. NC: not in view (nearer than boundary 0 or beyond 24). C =
; the lateral position (units).
;@ road_place(HL=rec:ptr<road_obj>, DE=dist:u16, C=x:i8) -> C=shown:bool
;@   clobbers AF BC DE HL IX
;@   cost 300..2000
;@   stack 8
; ---------------------------------------------------------------------
road_place:
        push hl
        pop ix
        ld a,c
        ld (rd_px),a
        ; j_f = d - 2 + f / 256 (8.8)
        ld a,(road_cam)
        add a,e
        ld e,a
        ld a,d
        adc a,0
        sub 2
        jr c,.no
        ld hl,road_far
        cp (hl)
        jr nc,.no
        ld (rd_j),a
        ld a,e
        ld (rd_t),a             ; t (the fraction)
        ; y = y_j + ((y_j+1 - y_j) * t) >> 8 (signed)
        ld b,$00
        call .lerp
        ld (ix+2),l
        ld (ix+3),h
        ld b,$40
        call .lerp
        push hl                 ; cx
        ld b,$C0
        call .lerp
        ld (ix+4),l
        ld (ix+5),h
        ld b,h
        ld c,l
        ld a,(rd_px)
        call rd_muls
        pop de
        add hl,de
        ld (ix+0),l
        ld (ix+1),h
        ld a,(rd_j)
        ld (ix+8),a
        add a,road_clip&255
        ld l,a
        ld h,road_clip/256
        ld a,(hl)
        ld (ix+6),a
        scf
        ret
.no:    or a
        ret
; .lerp: B = the value's offset in road_bnd: HL = v_j + ((v_j+1 - v_j) * t) >> 8
.lerp:  ld a,(rd_j)
        add a,b
        ld l,a
        ld h,road_bnd/256
        ld e,(hl)
        inc l
        ld c,(hl)
        set 5,l
        ld b,(hl)
        dec l
        ld d,(hl)               ; DE = v_j, BC = v_j+1
        push de
        ld h,b
        ld l,c
        or a
        sbc hl,de               ; the difference (16 bits)
        ld a,(rd_t)
        ld b,h                  ; |d| * t >> 8, signed
        bit 7,h
        jr z,.p
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        ld b,h
        ld c,l
        ld a,(rd_t)
        call mx_mul16x8u
        ld l,h
        ld h,a
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        jr .q
.p:     ld c,l
        call mx_mul16x8u
        ld l,h
        ld h,a
.q:     pop de
        add hl,de
        ret

rd_px       equ ROAD_TAB+$2C8
rd_t        equ ROAD_TAB+$2C9

; rd_clrow (internal): A = HL clamped to 64..road_top.
;@ rd_clrow(HL=y:i16) -> A=r:u8
;@   clobbers F C
;@   internal
rd_clrow:
        ld a,(road_top)
        ld c,a
        bit 7,h
        jr nz,.lo
        ld a,h
        or a
        jr nz,.hi
        ld a,l
        cp 64
        jr c,.lo
        cp c
        ret c
.hi:    ld a,c
        ret
.lo:    ld a,64
        ret

; rd_tables (internal): road_scale and road_recip made (once, by
; road_init): recip(n) = (65536 + n/2) / n (n 2-255; 0, 1: 0) and the
; scale at phase p, boundary j: (65536 + d) / 2d, d = (j + 2) * 32 -
; 2p - 1 (zx_gfx::road::scale: (262144 + dd/2) / dd, dd = 8d).
;@ rd_tables()
;@   clobbers AF BC DE HL IX
;@   internal
;@   stack 4
rd_tables:
        ld a,1
        ld (rd_made),a
        ld hl,0
        ld (road_recip),hl
        ld (road_recip+2),hl
        ld ix,road_recip+4
        ld c,2                  ; n
.r:     ld l,c
        srl l
        ld h,0
        push bc
        ld b,0
        call rd_div
        pop bc
        ld (ix+0),l
        ld (ix+1),h
        inc ix
        inc ix
        inc c
        jr nz,.r
        ld ix,road_scale
        ld e,0                  ; E = 2p
.p:     ld d,0                  ; D = j
.j:     ld a,d
        add a,2
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld c,e
        ld b,0
        or a
        sbc hl,bc
        dec hl                  ; d
        ld b,h
        ld c,l
        sla c
        rl b                    ; BC = 2d
        push de
        call rd_div
        pop de
        ld (ix+0),l
        ld (ix+1),h
        inc ix
        inc ix
        inc d
        ld a,d
        cp ROAD_SLOTS+1
        jr nz,.j
        ld bc,2*(31-ROAD_SLOTS)  ; (the unused words)
        add ix,bc
        ld a,e
        add a,2
        ld e,a
        cp 32
        jr nz,.p
        ret

; rd_div (internal): HL = (65536 + HL) / BC (BC 2..32767).
;@ rd_div(HL=lo:u16, BC=d:u16) -> HL=q:u16
;@   clobbers AF DE
;@   internal
rd_div:
        ld de,1
        ld a,16
.d:     add hl,hl
        ex de,hl
        adc hl,hl
        or a
        sbc hl,bc
        jr nc,.ok
        add hl,bc
        ex de,hl
        jr .n
.ok:    ex de,hl
        inc l
.n:     dec a
        jr nz,.d
        ret

rd_made:    db 0                ; 1: the tables are made
