; zxc runtime: BASIC graphics - PLOT, DRAW (lines and arcs), CIRCLE,
; POINT, ATTR, SCREEN$ - on the Game Kit's pixel routines (gx_init,
; gx_plot, gx_xplot, gx_unplot, gx_point, gx_line, gx_circle, gx_mid0,
; gx_mid, gx_set_mode from games/kit/pixel.asm, linked with the program:
; the Kit's own module, or the driver's copy with its tables, GX_TAB, in
; the zeroed data).
;
; BASIC's coordinates: (0, 0) is the bottom left, y up to __ZXC_GYMAX
; (the driver's EQU: 191, all 192 lines as zxbc; 175 with --sinclair, as
; the ROM), the screen row is __ZXC_GYMAX - y. COORDS ($5C7D: x, y) holds
; the last point as the ROM keeps it (DRAW is relative to it).
;
; Colours as the ROM's PLOT: a statement starts from the permanent
; colours with MASK_T OR $F8 (PAPER, BRIGHT and FLASH of the screen kept
; unless the statement sets them), then its own colour items; every cell
; a pixel is drawn in gets (screen AND MASK_T) OR (ATTR_T AND NOT
; MASK_T), with INK 9 / PAPER 9 (contrast) as the ROM's PO-ATTR. OVER 1
; flips pixels (XOR), INVERSE 1 clears them, both leave them alone (the
; attribute is still written).
;
; Out of range: report B (Integer out of range). The default PLOT, DRAW
; and CIRCLE check first and draw nothing; --sinclair's lines (the ROM's
; algorithm, __zxc_gdraw_s) stop at the edge as the ROM does.

G_COORDS        equ $5C7D
G_ATTR_T        equ $5C8F
G_MASK_T        equ $5C90
G_P_FLAG        equ $5C91

; __zxc_g_v: +0 x0, +1 row0 (the start), +2 x1, +3 row1 (the end),
; +4 the start pixel (0 clear, else set; a circle's radius), +5 1 if the
; walk's last pixel is the start, +6 the circle's centre (x, row at +6,
; +7), +8 1 once gx_init has run.

; ---------------------------------------------------------------------
; __zxc_gbegin: a graphics statement starts: the temporary colours are
; the permanent ones, MASK_T OR $F8, no PAPER 9 (the ROM's CLASS-09).
; The statement's colour items follow (__zxc_pr_char, as in PRINT).
;@ __zxc_gbegin()
;@   clobbers AF HL
; ---------------------------------------------------------------------
__zxc_gbegin:
        call __zxc_pr_begin
        ld hl,G_MASK_T
        ld a,(hl)
        or $F8
        ld (hl),a
        ld hl,G_P_FLAG
        res 6,(hl)
        ret

; __zxc_g_init: the Kit's tables, once (gx_init: about 61,000 T).
__zxc_g_init:
        ld a,(__zxc_g_v+8)
        or a
        ret nz
        inc a
        ld (__zxc_g_v+8),a
        jp gx_init

; __zxc_g_errb: report B, Integer out of range.
__zxc_g_errb:
        ld l,10
        jp __zxc_ferror

; __zxc_g_check: BC = x, DE = y (BASIC's): A = x, D = y, E = the screen
; row; report B outside the screen.
__zxc_g_check:
        ld a,b
        or d
        jp nz,__zxc_g_errb
        ld a,__ZXC_GYMAX
        sub e
        jp c,__zxc_g_errb
        ld d,e
        ld e,a
        ld a,c
        ret

; __zxc_g_attr_xy: the attribute of the cell holding pixel (A, E) (x,
; screen row), as PO-ATTR. Clobbers AF BC HL.
__zxc_g_attr_xy:
        ld c,a
        ld a,e
        and $38
        add a,a
        add a,a
        ld l,a
        ld a,c
        rrca
        rrca
        rrca
        and $1F
        or l
        ld l,a
        ld a,e
        rlca
        rlca
        and 3
        or $58
        ld h,a
; __zxc_g_attr_hl: the attribute at HL. Clobbers AF BC.
__zxc_g_attr_hl:
        ld a,(G_MASK_T)
        ld c,a
        ld a,(G_ATTR_T)
        ld b,a
        xor (hl)
        and c
        xor b
        ld c,a
        ld a,(G_P_FLAG)
        and $50
        jr nz,.nine
        ld (hl),c
        ret
.nine:  ld a,(G_P_FLAG)
        ld b,a
        ld a,c
        bit 6,b                 ; PAPER 9: white paper on dark ink
        jr z,.ink
        and $C7
        bit 2,a
        jr nz,.ink
        xor $38
.ink:   bit 4,b                 ; INK 9: black ink on light paper
        jr z,.put
        and $F8
        bit 5,a
        jr nz,.put
        xor $07
.put:   ld (hl),a
        ret

; __zxc_g_attrs_noop: Z if attribute writes change nothing (MASK_T $FF,
; no INK 9 / PAPER 9). Clobbers AF.
__zxc_g_attrs_noop:
        ld a,(G_P_FLAG)
        and $50
        ret nz
        ld a,(G_MASK_T)
        inc a
        ret

; __zxc_g_pixel: pixel (A, E) (x, screen row) by OVER / INVERSE, and its
; attribute. Clobbers AF BC HL (D, E kept).
__zxc_g_pixel:
        ld d,a
        ld a,(G_P_FLAG)
        and 5
        jr z,.or
        cp 4
        jr z,.clr
        jr nc,.attr             ; OVER 1 and INVERSE 1: unchanged
        ld a,d
        call gx_xplot
        jr .attr
.clr:   ld a,d
        call gx_unplot
        jr .attr
.or:    ld a,d
        call gx_plot
.attr:  ld a,d
        jp __zxc_g_attr_xy

; ---------------------------------------------------------------------
; __zxc_gplot: PLOT x, y.
;@ __zxc_gplot(BC=x:i16, DE=y:i16)
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
__zxc_gplot:
        call __zxc_g_check
        ld (G_COORDS),a
        ld c,a
        ld a,d
        ld (G_COORDS+1),a
        push bc
        push de
        call __zxc_g_init
        pop de
        pop bc
        ld a,c
        jp __zxc_g_pixel

; ---------------------------------------------------------------------
; __zxc_gpoint: POINT(x, y): 1 if the pixel is set.
;@ __zxc_gpoint(BC=x:i16, DE=y:i16) -> A=v:u8
;@   clobbers F BC DE HL
; ---------------------------------------------------------------------
__zxc_gpoint:
        call __zxc_g_check
        push af
        push de
        call __zxc_g_init
        pop de
        pop af
        call gx_point
        ld a,0
        ret z
        inc a
        ret

; __zxc_g_cell: BC = row, DE = column: HL = the cell's attribute
; address, A = row, E = column; report B outside the screen.
__zxc_g_cell:
        ld a,b
        or d
        jp nz,__zxc_g_errb
        ld a,c
        cp 24
        jp nc,__zxc_g_errb
        ld a,e
        cp 32
        jp nc,__zxc_g_errb
        ld l,c
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,l
        or e
        ld l,a
        ld a,h
        or $58
        ld h,a
        ld a,c
        ret

; ---------------------------------------------------------------------
; __zxc_gattr: ATTR(row, column): the cell's attribute.
;@ __zxc_gattr(BC=row:i16, DE=col:i16) -> A=v:u8
;@   clobbers F BC DE HL
; ---------------------------------------------------------------------
__zxc_gattr:
        call __zxc_g_cell
        ld a,(hl)
        ret

; ---------------------------------------------------------------------
; __zxc_gdraw: DRAW dx, dy: a line from COORDS, on gx_line's pixels (both
; ends drawn by gx_line, then the start pixel put back: DRAW never
; changes the point it starts from, as the ROM's), the attributes of the
; cells its other pixels are in; COORDS the end. Report B (nothing
; drawn) if the end is off the screen.
;@ __zxc_gdraw(BC=dx:i16, DE=dy:i16)
;@   clobbers AF BC DE HL
;@   stack 12
; ---------------------------------------------------------------------
__zxc_gdraw:
        ld a,(G_COORDS)
        ld l,a
        ld h,0
        add hl,bc               ; x1
        ld a,h
        or a
        jp nz,__zxc_g_errb
        ld a,(G_COORDS+1)
        ld c,l                  ; C = x1
        ld l,a
        ld h,0
        add hl,de               ; y1
        ld a,h
        or a
        jp nz,__zxc_g_errb
        ld a,__ZXC_GYMAX
        sub l
        jp c,__zxc_g_errb
        ld b,l                  ; B = y1
        ld hl,(G_COORDS)        ; L = x0, H = y0
        ld a,l
        cp c
        jr nz,.go
        ld a,h
        cp b
        ret z                   ; DRAW 0, 0: nothing
.go:    ld (__zxc_g_v),hl       ; x0, then y0 as a row:
        ld a,__ZXC_GYMAX
        sub h
        ld (__zxc_g_v+1),a
        ld a,c
        ld (__zxc_g_v+2),a
        ld (G_COORDS),a
        ld a,b
        ld (G_COORDS+1),a
        ld a,__ZXC_GYMAX
        sub b
        ld (__zxc_g_v+3),a
        call __zxc_g_init
        ; The pixels.
        ld a,(G_P_FLAG)
        and 5
        cp 5
        jr z,.attrs             ; OVER 1 and INVERSE 1
        cp 4                    ; 0 OR, 1 XOR, 4 clear: gx_set_mode's 0, 1, 2
        jr nz,.m
        ld a,2
.m:     ld hl,gx_mode
        cp (hl)
        call nz,gx_set_mode
        ld a,(__zxc_g_v)
        ld hl,(__zxc_g_v)
        ld e,h
        call gx_point
        ld a,0
        jr z,.sv
        inc a
.sv:    ld (__zxc_g_v+4),a
        ld a,(__zxc_g_v)        ; H = x0, L = row0; D = x1, E = row1
        ld h,a
        ld a,(__zxc_g_v+1)
        ld l,a
        ld a,(__zxc_g_v+2)
        ld d,a
        ld a,(__zxc_g_v+3)
        ld e,a
        call gx_line
        ld hl,(__zxc_g_v)
        ld e,h
        ld a,(__zxc_g_v+4)
        or a
        ld a,l
        jr z,.unset
        call gx_plot
        jr .attrs
.unset: call gx_unplot
.attrs: call __zxc_g_attrs_noop
        ret z
        jp __zxc_g_lattr

; __zxc_g_lattr: the attributes of the cells of gx_line's pixels from
; (x0, row0) to (x1, row1) in __zxc_g_v but the start (x0, row0). The
; walk repeats gx_line's: from the upper end down, the error u = major -
; 1 - error (u + minor >= major: a minor step), the attribute address
; following the pixel; a cell is written when the walk enters it.
__zxc_g_lattr:
        ld hl,(__zxc_g_v)       ; L = x0, H = row0
        ld de,(__zxc_g_v+2)     ; E = x1, D = row1
        ld a,d
        cp h
        ld a,0                  ; +5: 1 if the start is the walk's last
        jr nc,.order
        ex de,hl                ; from the end up: the start is last
        inc a
.order: ld (__zxc_g_v+5),a
        ; (L, H) = the upper end, (E, D) the other.
        ld a,d
        sub h
        ld b,a                  ; B = dy
        ld a,e
        sub l
        ld c,$14                ; inc d
        ld (.adx),a
        ld a,$2C                ; inc l
        jr nc,.right
        ld a,l
        sub e
        ld (.adx),a
        ld c,$15                ; dec d
        ld a,$2D                ; dec l
.right: ld (.lop),a              ; temporarily: the inc/dec l opcode
        ld a,c
        ld (.dop),a              ; the inc/dec d opcode
        ld a,(.adx)         ; A = |dx|
        ; D = x, E = row of the upper end; HL its attribute address.
        push af
        push bc
        ld d,l
        ld e,h
        ld a,d
        call .addr
        pop bc
        pop af
        cp b
        jr c,.ymaj
        ; x major: major = |dx| (A), minor = dy (B).
        ld (.xm1+1),a
        ld (.xm2+1),a
        ld (.xm3+1),a
        ld (.xm4+1),a
        ld c,a
        ld a,b
        ld (.xn1+1),a
        ld (.xn2+1),a
        ld a,(.dop)
        ld (.xd1),a
        ld a,(.lop)
        ld (.xl1),a
        ld b,c                  ; B = steps
        call .u0
        call .first
        jr z,.xrun
        ld a,b                  ; the start first: one step, then its cell
        push af
        ld b,1
        call .xloop
        call .write
        pop af
        dec a
        ret z
        ld b,a
.xrun:  jp .xloop
.ymaj:  ; y major: major = dy (B), minor = |dx| (A).
        ld (.yn1+1),a
        ld (.yn2+1),a
        ld a,b
        ld (.ym1+1),a
        ld (.ym2+1),a
        ld (.ym3+1),a
        ld (.ym4+1),a
        ld a,(.dop)
        ld (.yd1),a
        ld (.yd2),a
        ld a,(.lop)
        ld (.yl1),a
        ld (.yl2),a
        ld c,b
        call .u0
        call .first
        jr z,.yrun
        ld a,b
        push af
        ld b,1
        call .yloop
        call .write
        pop af
        dec a
        ret z
        ld b,a
.yrun:  jp .yloop

; .u0: C = major - 1 - major / 2 (C = major in), B = major kept.
.u0:    ld a,c
        srl a
        cpl
        add a,c                 ; major - major/2 - 1
        ld c,a
        ret
; .first: the start is the walk's first pixel: NZ (its cell waits for the
; next pixel); else its cell written now, Z.
.first: ld a,(__zxc_g_v+5)
        or a
        jr z,.nowr              ; the start first: NZ
        call .write
        xor a
        ret
.nowr:  inc a
        ret
; .write: the attribute at HL (BC, DE, HL kept).
.write: push bc
        call __zxc_g_attr_hl
        pop bc
        ret
; .cross: a new cell: written, unless it is the last step and the last
; pixel is the start.
.cross: ld a,b
        dec a
        jr nz,.write
        ld a,(__zxc_g_v+5)
        or a
        jr z,.write
        ret
; .addr: HL = the attribute address of pixel (A, E). Keeps DE.
.addr:  push de
        call __zxc_g_addr
        pop de
        ret

.adx: db 0
.dop:   db 0
.lop:   db 0

; x major: D = x, E = row, C = u, B = steps left.
.xloop:
        ld a,d
.xd1:   inc d                   ; (patched: inc d / dec d)
        xor d
        and $F8
        jr nz,.xcross
        ld a,c
.xn1:   add a,0                 ; (patched: + minor)
        jr c,.xdg
.xm1:   cp 0                    ; (patched: major)
        jr c,.xax
.xdg:
.xm2:   sub 0
        ld c,a
        inc e
        ld a,e
        and 7
        jr nz,.xnext
        ld a,l
        add a,32
        ld l,a
        jr nc,.xc1
        inc h
.xc1:   call .cross
        jr .xnext
.xax:   ld c,a
.xnext: djnz .xloop
        ret
.xcross:
.xl1:   inc l                   ; (patched: inc l / dec l)
        ld a,c
.xn2:   add a,0
        jr c,.xdg2
.xm3:   cp 0
        jr c,.xax2
.xdg2:
.xm4:   sub 0
        ld c,a
        inc e
        ld a,e
        and 7
        jr nz,.xw
        ld a,l
        add a,32
        ld l,a
        jr nc,.xw
        inc h
        jr .xw
.xax2:  ld c,a
.xw:    call .cross
        djnz .xloop
        ret

; y major: D = x, E = row, C = u, B = steps left.
.yloop:
        inc e
        ld a,e
        and 7
        jr z,.ycross
        ld a,c
.yn1:   add a,0
        jr c,.ydg
.ym1:   cp 0
        jr c,.yax
.ydg:
.ym2:   sub 0
        ld c,a
        ld a,d
.yd1:   inc d
        xor d
        and $F8
        jr z,.ynext
.yl1:   inc l
        call .cross
        jr .ynext
.yax:   ld c,a
.ynext: djnz .yloop
        ret
.ycross:
        ld a,l
        add a,32
        ld l,a
        jr nc,.yc0
        inc h
.yc0:   ld a,c
.yn2:   add a,0
        jr c,.ydg2
.ym3:   cp 0
        jr c,.yax2
.ydg2:
.ym4:   sub 0
        ld c,a
        ld a,d
.yd2:   inc d
        xor d
        and $F8
        jr z,.yw
.yl2:   inc l
        jr .yw
.yax2:  ld c,a
.yw:    call .cross
        djnz .yloop
        ret

; __zxc_g_addr: HL = the attribute address of pixel (A, E) (x, row).
; Clobbers AF C.
__zxc_g_addr:
        ld c,a
        ld a,e
        and $38
        add a,a
        add a,a
        ld l,a
        ld a,c
        rrca
        rrca
        rrca
        and $1F
        or l
        ld l,a
        ld a,e
        rlca
        rlca
        and 3
        or $58
        ld h,a
        ret

; ---------------------------------------------------------------------
; __zxc_gcircle: CIRCLE x, y, r: gx_circle's midpoint circle (radius 0:
; the centre), the attributes of its cells; COORDS (x + r, y). Report B
; (nothing drawn) unless the whole circle is on the screen.
;@ __zxc_gcircle(BC=x:i16, DE=y:i16, HL=r:i16)
;@   clobbers AF BC DE HL
;@   stack 20
; ---------------------------------------------------------------------
__zxc_gcircle:
        ld a,h
        or a
        jp nz,__zxc_g_errb
        push hl
        call __zxc_g_check      ; A = x, D = y, E = row
        pop hl
        ld b,a
        sub l
        jp c,__zxc_g_errb       ; x - r < 0
        ld a,b
        add a,l
        jp c,__zxc_g_errb       ; x + r > 255
        ld (G_COORDS),a
        ld a,d
        ld (G_COORDS+1),a
        ld a,e
        sub l
        jp c,__zxc_g_errb       ; above the top
        ld a,d
        sub l
        jp c,__zxc_g_errb       ; below the bottom (y - r < 0)
        ld a,b
        ld (__zxc_g_v+6),a
        ld a,e
        ld (__zxc_g_v+7),a
        ld a,l
        ld (__zxc_g_v+4),a      ; r
        call __zxc_g_init
        ld a,(G_P_FLAG)
        and 5
        cp 5
        jr z,.attrs
        cp 4
        jr nz,.m
        ld a,2
.m:     ld hl,gx_mode
        cp (hl)
        call nz,gx_set_mode
        ld a,(__zxc_g_v+6)
        ld h,a
        ld a,(__zxc_g_v+7)
        ld l,a
        ld a,(__zxc_g_v+4)
        call gx_circle
.attrs: call __zxc_g_attrs_noop
        ret z
        ld a,(__zxc_g_v+4)
        or a
        jr nz,.walk
        ld a,(__zxc_g_v+7)
        ld e,a
        ld a,(__zxc_g_v+6)
        jp __zxc_g_attr_xy
.walk:  call gx_mid0            ; B = x, C = y, DE = error
.step:  ld a,b
        cp c
        ret c
        push de
        push bc
        call .four
        pop bc
        push bc
        ld a,c
        ld c,b
        ld b,a
        call .four
        pop bc
        pop de
        call gx_mid
        jr .step
; .four: the cells of (cx +- B, row +- C).
.four:  ld a,(__zxc_g_v+6)
        add a,b
        ld d,a
        ld a,(__zxc_g_v+6)
        sub b
        ld h,a                  ; D = cx + B, H = cx - B
        ld a,(__zxc_g_v+7)
        add a,c
        ld e,a
        ld a,(__zxc_g_v+7)
        sub c
        ld l,a                  ; E = row + C, L = row - C
        push hl
        push de
        ld a,d
        call .one
        pop de
        pop hl
        push hl
        push de
        ld a,h
        call .one
        pop de
        pop hl
        push hl
        push de
        ld e,l
        ld a,d
        call .one
        pop de
        pop hl
        ld e,l
        ld a,h
.one:   push bc
        call __zxc_g_attr_xy
        pop bc
        ret

; ---------------------------------------------------------------------
; __zxc_gdraw_s: DRAW dx, dy as the ROM's DRAW-LINE (--sinclair): its
; pixels (the error from half the larger distance, the start not
; plotted), each plotted with its attribute and COORDS as it goes; report
; B before a pixel off the screen, or if |dx| or |dy| > 255.
;@ __zxc_gdraw_s(BC=dx:i16, DE=dy:i16)
;@   clobbers AF BC DE HL
;@   stack 12
; ---------------------------------------------------------------------
__zxc_gdraw_s:
        call __zxc_g_init
        ; |dx| in C with the step in __zxc_g_v+2, |dy| in E with +3.
        ld a,1
        bit 7,b
        jr z,.px
        xor a
        sub c
        ld c,a
        sbc a,a
        sub b
        ld b,a
        ld a,-1
.px:    ld (__zxc_g_v+2),a
        ld a,b
        or a
        jp nz,__zxc_g_errb
        ld a,1
        bit 7,d
        jr z,.py
        xor a
        sub e
        ld e,a
        sbc a,a
        sub d
        ld d,a
        ld a,-1
.py:    ld (__zxc_g_v+3),a
        ld a,d
        or a
        jp nz,__zxc_g_errb
        ; H = the larger, L = the smaller; diagonal steps (sx, sy),
        ; straight ones along the larger.
        ld a,c
        cp e
        jr c,.ybig
        or a
        ret z                   ; DRAW 0, 0
        ld h,c
        ld l,e
        ld a,(__zxc_g_v+2)
        ld (__zxc_g_v+4),a      ; straight: (sx, 0)
        xor a
        ld (__zxc_g_v+5),a
        jr .go
.ybig:  ld h,e
        ld l,c
        xor a
        ld (__zxc_g_v+4),a      ; straight: (0, sy)
        ld a,(__zxc_g_v+3)
        ld (__zxc_g_v+5),a
.go:    ld b,h                  ; B = steps
        ld a,h
        srl a                   ; the error: half the larger
.loop:  add a,l
        jr c,.diag
        cp h
        jr c,.straight
.diag:  sub h
        ld c,a
        ld de,(__zxc_g_v+2)     ; E = sx, D = sy
        jr .step
.straight:
        ld c,a
        ld de,(__zxc_g_v+4)
.step:  push bc
        push hl
        ld hl,(G_COORDS)        ; L = x, H = y
        ld a,l                  ; out of 0-255: a carry adding +1, none
        add a,e                 ; adding -1 ($FF)
        ld l,a
        sbc a,a
        bit 7,e
        jr z,.x1
        cpl
.x1:    or a
        jr nz,.oob
        ld a,h
        add a,d
        ld h,a
        sbc a,a
        bit 7,d
        jr z,.y1
        cpl
.y1:    or a
        jr nz,.oob
        ld a,__ZXC_GYMAX
        sub h
        jr c,.oob
        ld (G_COORDS),hl
        ld e,a                  ; the row
        ld a,l
        call __zxc_g_pixel
        pop hl
        pop bc
        ld a,c
        djnz .loop
        ret
.oob:   jp __zxc_g_errb
