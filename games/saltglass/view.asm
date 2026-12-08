; Saltglass: the view's hot loops in Z80 (main.c calls them every
; update): where each object is from the tank (for the radar and the
; view's culling), the radar's blips, and the horizon's panorama.
;@ var sg_x:u16[SG_N]
;@ var sg_z:u16[SG_N]
;@ var sg_live:u8[SG_N]
;@ var sg_r:i8[SG_N]
;@ var sg_f:i8[SG_N]
;@ var sg_on:u8[SG_N]
;@ var sg_cone:u8[SG_N]
;@ var sg_bl:u8[1+3*SG_N]
;@ var sg_px:u16
;@ var sg_pz:u16
;@ const SG_N
;@ const SG_NE
SG_NE       equ 3               ; the machines (big blips), then the cover
SG_N        equ 13
SG_HZ       equ 56              ; the horizon's row (main.c's HZ)
SG_RX       equ 216             ; the radar's centre (main.c's RADAR_X, _Y)
SG_RY       equ 148

; sg_locate: for each live object (sg_x, sg_z: 0-8191, the flat wraps)
; its place in the tank's frame for yaw A, in 128-unit steps: sg_r
; (right) and sg_f (forward), sg_on = 1 within 29 steps on both axes,
; sg_cone = 1 in the 90-degree view cone (with a margin for its size).
; The machines every call, the cover (static) half of it in turn.
;@ sg_locate(A=yaw:u8)
;@   clobbers AF BC DE HL
;@   cost 900..16000
;@   stack 8
sg_locate:
        ld c,a
        call mx_sin
        ld (sg_s),a
        ld a,c
        call mx_cos
        ld (sg_c),a
        ld hl,sg_phase          ; the cover: half of it each call
        ld a,(hl)
        xor 1
        ld (hl),a
        ld b,0
.obj:   ld a,b
        sub SG_NE
        jr c,.all               ; a machine: every call
        and 1
        ld hl,sg_phase
        xor (hl)
        jp nz,.next             ; the other half's turn
.all:   ld e,b
        ld d,0
        ld hl,sg_on
        add hl,de
        ld (hl),d
        ld hl,sg_cone
        add hl,de
        ld (hl),d
        ld hl,sg_live
        add hl,de
        ld a,(hl)
        or a
        jp z,.next
        ld hl,sg_x
        add hl,de
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ld de,(sg_px)
        call .step
        jp c,.next
        ld (sg_a),a
        ld e,b
        ld d,0
        ld hl,sg_z
        add hl,de
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ld de,(sg_pz)
        call .step
        jr c,.next
        ld (sg_b),a
        push bc
        ld a,(sg_c)             ; r = (a c - b s) / 128
        ld e,a
        ld a,(sg_a)
        call mx_mul8s
        push hl
        ld a,(sg_s)
        ld e,a
        ld a,(sg_b)
        call mx_mul8s
        ex de,hl
        pop hl
        or a
        sbc hl,de
        add hl,hl
        ld a,h
        ld (sg_rr),a
        ld a,(sg_s)             ; f = (a s + b c) / 128
        ld e,a
        ld a,(sg_a)
        call mx_mul8s
        push hl
        ld a,(sg_c)
        ld e,a
        ld a,(sg_b)
        call mx_mul8s
        pop de
        add hl,de
        add hl,hl
        ld a,h
        pop bc
        ld c,a                  ; C = f
        ld e,b
        ld d,0
        ld hl,sg_f
        add hl,de
        ld (hl),a
        ld a,(sg_rr)
        ld hl,sg_r
        add hl,de
        ld (hl),a
        ld hl,sg_on
        add hl,de
        ld (hl),1
        or a                    ; |r|
        jp p,.pos
        neg
.pos:   ld l,a
        ld a,c
        add a,3
        jp m,.next              ; f < -3: behind
        ld a,c
        add a,5
        cp l
        jr c,.next              ; |r| > f + 5: outside the cone
        ld hl,sg_cone
        add hl,de
        ld (hl),1
.next:  inc b
        ld a,b
        cp SG_N
        jp c,.obj
        ret
; .step: A = ((HL - DE + 4096) & 8191) / 128 - 32 (-32..31); carry when
; it is beyond 29 either way.
.step:  or a
        sbc hl,de
        ld de,4096
        add hl,de
        ld a,h
        and $1F
        ld h,a
        add hl,hl
        ld a,h
        sub 32-29               ; (A - 32) + 29: 0..58 within
        cp 59
        ccf
        ret c
        sub 29
        or a
        ret

; sg_radar: the blips XORed off where they were drawn and on where the
; objects are now (forward up, 128 units a pixel, within the scope):
; machines 2 x 2, cover a dot. On the screen (after w3_end).
;@ sg_radar()
;@   clobbers AF BC DE HL
;@   cost 200..9000
;@   stack 8
sg_radar:
        ld hl,sg_bl
        ld a,(hl)
        or a
        jr z,.new
        ld b,a
        inc hl
.e:     push bc
        ld a,(hl)
        inc hl
        ld e,(hl)
        inc hl
        ld c,(hl)
        inc hl
        push hl
        call .blip
        pop hl
        pop bc
        djnz .e
.new:   ld hl,sg_bl+1
        ld (sg_blp),hl
        xor a
        ld (sg_bl),a
        ld b,a
.o:     ld e,b
        ld d,0
        ld hl,sg_on
        add hl,de
        ld a,(hl)
        or a
        jr z,.nx
        ld hl,sg_r
        add hl,de
        ld c,(hl)               ; C = r
        ld hl,sg_f
        add hl,de
        ld a,(hl)               ; A = f
        ld d,a
        or a
        jp p,.f
        neg
.f:     cp 35
        jr nc,.nx
        ld l,a                  ; |f|
        ld a,c
        or a
        jp p,.r
        neg
.r:     cp 35
        jr nc,.nx
        add a,l
        cp 49
        jr nc,.nx               ; |r| + |f| > 48: beyond the scope
        ld a,SG_RY
        sub d
        ld e,a                  ; y = RY - f
        ld a,SG_RX
        add a,c                 ; x = RX + r
        ld c,0
        ld d,a
        ld a,b
        cp SG_NE
        ld a,d
        jr nc,.sm
        inc c                   ; a machine: big
.sm:    ld hl,(sg_blp)
        ld (hl),a
        inc hl
        ld (hl),e
        inc hl
        ld (hl),c
        inc hl
        ld (sg_blp),hl
        ld hl,sg_bl
        inc (hl)
        push bc
        call .blip
        pop bc
.nx:    inc b
        ld a,b
        cp SG_N
        jr c,.o
        ret
; .blip: XOR the blip at A = x, E = y (C = 1: 2 x 2).
.blip:  ld d,c
        push af
        call gx_xplot
        pop af
        bit 0,d
        ret z
        inc a
        push af
        call gx_xplot
        pop af
        inc e
        push af
        call gx_xplot
        pop af
        dec a
        jp gx_xplot

; sg_pano: the horizon's landmarks for yaw A: polylines of (direction in
; 256ths of a turn, height above the horizon) projected onto the view's
; columns (128 * tan), drawn with w3_line (clipped to the view).
;@ sg_pano(A=yaw:u8)
;@   clobbers AF BC DE HL
;@   cost 300..40000
;@   stack 14
sg_pano:
        ld (sg_yaw),a
        ld hl,sg_pano_data
.poly:  ld a,(hl)               ; points (0: the end)
        or a
        ret z
        ld b,a
        inc hl
        xor a
        ld (sg_have),a
.pt:    push bc
        ld a,(hl)
        inc hl
        ld c,(hl)               ; C = height
        inc hl
        push hl
        ld hl,sg_yaw
        sub (hl)                ; d = direction - yaw (signed)
        ld d,a
        add a,50
        cp 101
        jr nc,.off              ; |d| > 50
        ld a,d
        or a
        jp p,.right
        neg
        call .tan
        ex de,hl
        ld hl,128
        or a
        sbc hl,de
        jr .x
.right: call .tan
        ld de,128
        add hl,de
.x:     ld (sg_ln+4),hl
        ld a,SG_HZ
        sub c
        ld l,a
        ld h,0
        ld (sg_ln+6),hl
        ld a,(sg_have)
        or a
        jr z,.first
        ld hl,sg_ln
        call w3_line
.first: ld hl,(sg_ln+4)
        ld (sg_ln),hl
        ld hl,(sg_ln+6)
        ld (sg_ln+2),hl
        ld a,1
        ld (sg_have),a
        jr .nx
.off:   xor a
        ld (sg_have),a
.nx:    pop hl
        pop bc
        djnz .pt
        jr .poly
.tan:   ld l,a                  ; HL = sg_tan[A]
        ld h,0
        add hl,hl
        ld de,sg_tan
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ret

; 128 * tan(d / 256 of a turn), d = 0..50.
sg_tan: dw 0, 3, 6, 9, 13, 16, 19, 22, 25, 29, 32, 35, 39, 42, 46, 49, 53, 57, 61, 64
        dw 68, 73, 77, 81, 86, 90, 95, 100, 105, 110, 116, 122, 128, 134, 141, 148, 156
        dw 164, 173, 182, 192, 202, 214, 226, 239, 254, 271, 289, 309, 332, 358

; The panorama: per polyline its number of points, then (direction,
; height) pairs; 0 ends. North (0) is the way the tank faces at first.
sg_pano_data:
        ; the Brine Mesas, north-east: flat tops, broken shoulders
        db 12, 10,0, 13,8, 15,10, 18,20, 24,20, 26,13, 30,13, 33,22, 38,22, 40,9, 44,10, 48,0
        ; the dead refinery, south: stacks and a tank house
        db 4, 105,0, 106,26, 107,26, 108,0
        db 4, 110,0, 110,13, 116,13, 116,0
        db 4, 118,0, 118,36, 119,36, 120,0
        db 4, 122,0, 124,9, 128,9, 130,0
        ; the crater rim, west
        db 8, 172,0, 178,5, 186,8, 192,15, 200,14, 203,9, 212,7, 220,0
        ; the leaning spire, north-west
        db 4, 237,0, 238,31, 239,25, 240,0
        db 0

; sg_ground: the salt flat's crack marks for yaw A, on the view (between
; w3_begin and w3_end): a lattice every 256 units, with gaps from a fixed
; 16 x 16 mask (it repeats every 4096 units), drawn in perspective from
; 264 to 1016 units ahead (a 3-pixel dash within 384, 2 within 576, a
; dot beyond). They stream past as
; the tank drives and turns. The 8 x 8 lattice points round the tank are
; stepped with adds: R (right) and F (forward) in 1/16 units, the main
; and the second register set.
;@ sg_ground(A=yaw:u8)
;@   clobbers AF BC DE HL
;@   cost 3000..26000
;@   stack 16
sg_ground:
        ld c,a
        call mx_sin
        ld (sg_s),a
        ld a,c
        call mx_cos
        ld (sg_c),a
        ; the steps: across (i) 32 c, 32 s; down (j) -32 s, 32 c
        ld a,(sg_c)
        call .x32
        ld (sg_dri),hl
        ld (sg_dfj),hl
        ld a,(sg_s)
        call .x32
        ld (sg_dfi),hl
        ex de,hl
        ld hl,0
        or a
        sbc hl,de
        ld (sg_drj),hl
        ; the first point: 3 cells left and behind, in 8-unit steps
        ld a,(sg_px)
        call .base
        ld (sg_a),a
        ld a,(sg_px+1)
        sub 3
        and 15
        ld (sg_i0),a
        ld a,(sg_pz)
        call .base
        ld (sg_b),a
        ld a,(sg_pz+1)
        sub 3
        ld (sg_j0),a
        ld a,(sg_c)             ; R = a c - b s
        ld e,a
        ld a,(sg_a)
        call mx_mul8s
        push hl
        ld a,(sg_s)
        ld e,a
        ld a,(sg_b)
        call mx_mul8s
        ex de,hl
        pop hl
        or a
        sbc hl,de
        ld (sg_rrow),hl
        ld a,(sg_s)             ; F = a s + b c
        ld e,a
        ld a,(sg_a)
        call mx_mul8s
        push hl
        ld a,(sg_c)
        ld e,a
        ld a,(sg_b)
        call mx_mul8s
        pop de
        add hl,de
        ld (sg_frow),hl
        ld a,8
        ld (sg_jn),a
.row:   ld a,(sg_j0)            ; the row's 8 mask bits from bit i0
        and 15
        add a,a
        ld e,a
        ld d,0
        ld hl,sg_gmask
        add hl,de
        ld a,(hl)
        inc hl
        ld l,(hl)
        ld h,a
        ld a,(sg_i0)
        or a
        jr z,.rot0
        ld b,a
.rot:   add hl,hl
        jr nc,.rot1
        inc l
.rot1:  djnz .rot
.rot0:  ld c,h                  ; C: the mask, a bit a point
        ld b,8
        ld hl,(sg_frow)
        ld de,(sg_dfi)
        exx
        ld hl,(sg_rrow)
        ld de,(sg_dri)
        exx
        ; here: the second set holds R (HL) and its step; the main set
        ; F (HL), its step, B the count and C the mask
.pt:    sla c
        jr nc,.adv
        ld a,h                  ; F within 4224..16383 (F / 128 33..127)
        cp $40
        jr nc,.adv
        ld a,l
        rla
        ld a,h
        rla
        sub 33
        jr c,.adv
        ld (sg_fi),a
        exx
        ld a,h                  ; |R| < 16384
        add a,$40
        jp m,.adv2
        ld a,l
        rla
        ld a,h
        rla                     ; A = R / 128 (signed)
        exx
        ld e,a                  ; E: the side's sign
        or a
        jp p,.pos
        neg
.pos:   ld d,a                  ; D = |r|
        ld a,(sg_fi)
        add a,33
        cp d
        jr c,.adv0              ; |r| > f: outside the view
        jr z,.adv0
        call .mark
.adv0:  ld de,(sg_dfi)
.adv:   add hl,de
        exx
        add hl,de
        exx
        djnz .pt
        jr .rowend
.adv2:  exx
        jr .adv
.rowend:
        ld hl,(sg_rrow)         ; the next row
        ld de,(sg_drj)
        add hl,de
        ld (sg_rrow),hl
        ld hl,(sg_frow)
        ld de,(sg_dfj)
        add hl,de
        ld (sg_frow),hl
        ld hl,sg_j0
        inc (hl)
        ld hl,sg_jn
        dec (hl)
        jp nz,.row
        ret
; .mark: the mark for the point (D = |r|, E its sign, sg_fi)
.mark:
        push bc
        push de
        push hl
        ld a,(sg_fi)            ; x = 128 +- |r| K[f] / 64
        ld l,a
        ld h,0
        ld bc,sg_ktab
        add hl,bc
        ld a,(hl)
        push de
        ld e,d
        call mx_mul8u
        pop de
        add hl,hl
        add hl,hl
        ld a,e
        or a
        ld a,h
        jp m,.left
        add a,128
        jr .x
.left:  neg
        add a,128
.x:     ld d,a
        ld a,(sg_fi)
        ld l,a
        ld h,0
        ld bc,sg_ytab
        add hl,bc
        ld e,(hl)
        ld a,d
        call gx_plot
        ld a,(sg_fi)
        cp 72-33                ; nearer: a dash, nearest a longer one
        jr nc,.dot
        push af
        ld a,d
        inc a
        call nz,gx_plot
        pop af
        cp 48-33
        jr nc,.dot
        ld a,d
        dec a
        call gx_plot
.dot:   pop hl
        pop de
        pop bc
        ret
; .x32: HL = A (signed) * 32
.x32:   ld l,a
        add a,a
        sbc a,a
        ld h,a
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ret
; .base: A = -(768 + A) / 8 = -(96 + A / 8): the lattice's first point
; from the tank, in 8-unit steps (A: the low byte of its place)
.base:  rrca
        rrca
        rrca
        and 31
        add a,96
        neg
        ret
sg_dri: dw 0
sg_dfi: dw 0
sg_drj: dw 0
sg_dfj: dw 0
sg_rrow: dw 0
sg_frow: dw 0
sg_i0:  db 0
sg_j0:  db 0
sg_jn:  db 0
sg_fi:  db 0
sg_ytab:                        ; the row for F / 128 = 33..127
        db 103, 101, 100, 99, 98, 96, 95, 94, 93, 93, 92, 91, 90, 89, 89, 88
        db 87, 87, 86, 86, 85, 84, 84, 83, 83, 82, 82, 82, 81, 81, 80, 80
        db 80, 79, 79, 79, 78, 78, 78, 77, 77, 77, 76, 76, 76, 76, 75, 75
        db 75, 75, 75, 74, 74, 74, 74, 73, 73, 73, 73, 73, 73, 72, 72, 72
        db 72, 72, 72, 71, 71, 71, 71, 71, 71, 70, 70, 70, 70, 70, 70, 70
        db 70, 69, 69, 69, 69, 69, 69, 69, 69, 69, 68, 68, 68, 68, 68
sg_ktab:                        ; 8192 / (F / 128)
        db 248, 240, 234, 227, 221, 215, 210, 204, 199, 195, 190, 186, 182, 178, 174, 170
        db 167, 163, 160, 157, 154, 151, 148, 146, 143, 141, 138, 136, 134, 132, 130, 128
        db 126, 124, 122, 120, 118, 117, 115, 113, 112, 110, 109, 107, 106, 105, 103, 102
        db 101, 99, 98, 97, 96, 95, 94, 93, 92, 91, 90, 89, 88, 87, 86, 85
        db 84, 83, 82, 81, 81, 80, 79, 78, 78, 77, 76, 75, 75, 74, 73, 73
        db 72, 71, 71, 70, 70, 69, 68, 68, 67, 67, 66, 66, 65, 65, 64
sg_gmask:                       ; the marks: bit 15 - i of row j
        dw $FEFF, $C7B7, $FEF7, $6696, $9FFD, $5FFD, $DBEE, $DDF6
        dw $F3DF, $FF56, $FFBE, $7EED, $DE17, $DF96, $E3FF, $3FF7


sg_x:   ds 2*SG_N
sg_z:   ds 2*SG_N
sg_live: ds SG_N
sg_r:   ds SG_N
sg_f:   ds SG_N
sg_on:  ds SG_N
sg_cone: ds SG_N
sg_px:  dw 0
sg_pz:  dw 0
sg_s:   db 0
sg_c:   db 0
sg_a:   db 0
sg_b:   db 0
sg_rr:  db 0
sg_yaw: db 0
sg_have: db 0
sg_phase: db 0
sg_ln:  ds 8
sg_blp: dw 0
sg_bl:  ds 1+3*SG_N             ; the blips drawn: count, (x, y, big)
