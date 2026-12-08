; =====================================================================
; Ferrite Game Kit 2 - pixel graphics (gx_): plot, lines (clipped or
; not), circles, horizontal spans with fill patterns, in OR, XOR or
; clear mode, into any buffer in the screen's layout: screen 0 ($40),
; the 128K's second screen paged at $C000 ($C0), or an off-screen
; buffer at a multiple of $2000 (for example $A0 or $E0, 6144 bytes).
;
;       call gx_init            ; tables, OR mode, pattern $FF, screen 0
;       ld a,1
;       call gx_set_mode        ; XOR: draw a needle twice to erase it
;       ld hl,128*256+96        ; (x0, y0) = (128, 96)
;       ld de,150*256+70        ; (x1, y1) = (150, 70)
;       call gx_line
;
; Coordinates are bytes: x 0-255, y 0-191 (gx_line_clip and the clipped
; plot take more). Pixel (x, y) is bit 7 - (x & 7) of the byte at
; base*256 + the screen's row offset + x / 8.
;
; Modes (gx_set_mode) apply to gx_line, gx_line_clip, gx_pset,
; gx_circle and gx_rect: 0 = OR (set), 1 = XOR (flip), 2 = clear.
; gx_plot, gx_xplot and gx_unplot are fixed. Spans (gx_hline, gx_span2,
; gx_fill, gx_disc) replace pixels with a pattern byte, gx_pat (0
; clears, $FF sets, $AA/$55 on alternate rows shades).
;
; The routines patch their own code (the target's table page, the mode's
; opcodes): not reentrant. Do not draw from an interrupt hook while the
; main program draws.
;
;@ module pixel uses core
;@ reserve GX_TAB 1280 page fast
;@ const GX_OR
;@ const GX_XOR
;@ const GX_CLEAR
GX_OR       equ 0               ; gx_set_mode's modes (EQUs only)
GX_XOR      equ 1
GX_CLEAR    equ 2
;   GX_TAB   +$000 row offsets (low byte), y 0-191; +$0C0 the variables
;            +$100 row high bytes for screen 0 ($40); +$1C0 flood seeds (x)
;            +$200 row high bytes for the other target (gx_target);
;            +$2C0 flood seeds (y)
;            +$300 x / 8;  +$400 $80 >> (x & 7)
; =====================================================================

;@ var gx_mode:u8
;@ var gx_pat:u8
;@ var gx_pat2:u8
;@ var gx_view:u8[4]
gx_mode     equ GX_TAB+$C0      ; 0 OR, 1 XOR, 2 clear
gx_pat      equ GX_TAB+$C1      ; span pattern
gx_pat2     equ GX_TAB+$C2      ; gx_span2's right-hand pattern
gx_view     equ GX_TAB+$C3      ; x0, y0, x1, y1: gx_line_clip's window (inclusive)
gx_tgt      equ GX_TAB+$C7      ; the target's high byte
gx_hi2      equ GX_TAB+$C8      ; the target page +$200 holds (0 = none)
gx_cxy      equ GX_TAB+$C9      ; circles: centre y, x
gx_cp       equ GX_TAB+$D0      ; line clipping: P, Q, outside, inside,
gx_cq       equ GX_TAB+$D4      ; middle (x, y: i16 each)
gx_co       equ GX_TAB+$D8
gx_ci       equ GX_TAB+$DC
gx_cm       equ GX_TAB+$E0
gx_ck       equ GX_TAB+$E4      ; Q's outcode
gx_sg       equ GX_TAB+$E5      ; the line's direction: bit 0 x < 0, bit 1 y < 0
gx_ax       equ GX_TAB+$E6      ; the cut's axis (0 x, 2 y)
gx_lim      equ GX_TAB+$E7      ; its limit
gx_neg      equ GX_TAB+$E8      ; the computed coordinate decreases
gx_eo       equ GX_TAB+$E9      ; the end's computed coordinate (i16)
gx_dk       equ GX_TAB+$EB      ; |d| along the cut axis
gx_do       equ GX_TAB+$ED      ; |d| along the other
gx_vr       equ GX_TAB+$EF      ; view runs: the next character row, the last
gx_vn       equ GX_TAB+$F1      ; a part-third's run length
gx_vl       equ GX_TAB+$F2      ; its lines still to come
gx_vo       equ GX_TAB+$F3      ; the next one's offset (word)
gx_vfl      equ GX_TAB+$F5      ; the fill byte (the copy's source)
gx_vdst     equ GX_TAB+$F6      ; the copy's destination high byte
gx_fsp      equ GX_TAB+$F7      ; flood: seeds waiting
gx_fl       equ GX_TAB+$F8      ; the span's left end
gx_fr       equ GX_TAB+$F9      ; its right end
gx_fy       equ GX_TAB+$FA      ; its row
gx_fx       equ GX_TAB+$FB      ; the pixel being scanned
gx_fn       equ GX_TAB+$FC      ; the row being scanned
gx_seeds    equ GX_TAB+$1C0     ; 64 seeds: x here, y at +$100 (spare bytes)

; ---------------------------------------------------------------------
; gx_init: build the tables; OR mode, pattern $FF (gx_pat2 0), the view
; the whole screen, target screen 0 ($40). About 61,000 T.
;@ gx_init()
;@   clobbers AF BC HL
;@   stack 2
; ---------------------------------------------------------------------
gx_init:
        ld hl,GX_TAB            ; rows: low byte, high byte for $40
        ld c,0
.r:     ld a,c
        and $38
        rlca
        rlca
        ld (hl),a
        inc h
        ld a,c
        and $C0
        rrca
        rrca
        rrca
        ld b,a
        ld a,c
        and 7
        or b
        or $40
        ld (hl),a
        dec h
        inc l
        inc c
        ld a,c
        cp 192
        jr nz,.r
        ld hl,GX_TAB+$300       ; x / 8 and the pixel's bit
.x:     ld a,l
        rrca
        rrca
        rrca
        and 31
        ld (hl),a
        inc h
        ld a,l
        and 7
        ld b,a
        ld a,$80
        jr z,.m
.s:     rrca
        djnz .s
.m:     ld (hl),a
        dec h
        inc l
        jr nz,.x
        ld hl,gx_pat
        ld (hl),$FF
        inc l
        ld (hl),0               ; gx_pat2
        inc l
        ld (hl),0               ; view 0, 0, 255, 191
        inc l
        ld (hl),0
        inc l
        ld (hl),255
        inc l
        ld (hl),191
        xor a
        ld (gx_hi2),a
        call gx_set_mode
        ld a,$40
        ; (on into gx_target)

; ---------------------------------------------------------------------
; gx_target: A = the target's high byte ($40 screen 0, $C0 the 128K's
; second screen at $C000, or a $2000-aligned buffer). $40 has its own
; table; any other builds the second one (about 10,400 T) unless it
; already holds A, so switching between $40 and one other is cheap.
;@ gx_target(A=base:u8)
;@   clobbers AF BC HL
;@   cost 150..11000
;@   requires base & $1F = 0
; ---------------------------------------------------------------------
gx_target:
        ld (gx_tgt),a
        ld c,GX_TAB/256+1
        cp $40
        jr z,.set
        inc c
        ld hl,gx_hi2
        cp (hl)
        jr z,.set
        ld (hl),a
        sub $40
        ld b,a                  ; base - $40
        ld hl,GX_TAB+$100
.b:     ld a,(hl)
        add a,b
        inc h
        ld (hl),a
        dec h
        inc l
        ld a,l
        cp 192
        jr nz,.b
.set:   ld a,c
        ld (gx_plot.hp+1),a
        ld (gx_xplot.hp+1),a
        ld (gx_unplot.hp+1),a
        ld (gx_point.hp+1),a
        ld (gx_addr.hp+1),a
        ld (gx_pset.hp+1),a
        ld (gx_line.hp+1),a
        ld (gx_hline.hp+1),a
        ret

; gx_screen: target the screen the Kit draws into (scr_hi: $40, or $C0
; while double buffering draws into screen 1).
;@ gx_screen()
;@   clobbers AF BC HL
;@   cost 173..11023
;@   stack 0
gx_screen:
        ld a,(scr_hi)
        jp gx_target

; ---------------------------------------------------------------------
; gx_set_mode: A = 0 OR, 1 XOR, 2 clear, for lines, gx_pset, circles
; and rectangles.
;@ gx_set_mode(A=mode:u8)
;@   clobbers AF HL
;@   cost 188
;@   requires mode < 3
; ---------------------------------------------------------------------
gx_set_mode:
        ld (gx_mode),a
        ld l,a
        add a,a
        add a,l
        add a,gx_modes & 255
        ld l,a
        ld a,gx_modes / 256
        adc a,0
        ld h,a
        ld a,(hl)               ; OR / XOR / AND (HL)
        ld (gx_line.o1),a
        ld (gx_line.o2),a
        ld (gx_pset.o3),a
        inc hl
        ld a,(hl)               ; NOP / CPL: the mask, inverted to clear
        ld (gx_line.iv),a
        ld (gx_pset.iv),a
        inc hl
        ld a,(hl)               ; JR NC / JR C: the mask's wrap
        ld (gx_line.w1),a
        ld (gx_line.w2),a
        ret

gx_modes:
        db $B6,$00,$30          ; OR (HL), NOP, JR NC
        db $AE,$00,$30          ; XOR (HL), NOP, JR NC
        db $A6,$2F,$38          ; AND (HL), CPL, JR C

; ---------------------------------------------------------------------
; Points. A = x, E = y (0-191).
;
; gx_plot: set the pixel.
;@ gx_plot(A=x:u8, E=y:u8)
;@   clobbers AF BC HL
;@   cost 60..120
;@   requires y < 192
; ---------------------------------------------------------------------
gx_plot:
        ld c,a
        ld b,GX_TAB/256+3
        ld l,e
        ld h,GX_TAB/256
        ld a,(bc)
        add a,(hl)
.hp:    ld h,GX_TAB/256+1
        ld h,(hl)
        ld l,a
        inc b
        ld a,(bc)
        or (hl)
        ld (hl),a
        ret

; gx_xplot: flip the pixel.
;@ gx_xplot(A=x:u8, E=y:u8)
;@   clobbers AF BC HL
;@   cost 60..120
;@   requires y < 192
gx_xplot:
        ld c,a
        ld b,GX_TAB/256+3
        ld l,e
        ld h,GX_TAB/256
        ld a,(bc)
        add a,(hl)
.hp:    ld h,GX_TAB/256+1
        ld h,(hl)
        ld l,a
        inc b
        ld a,(bc)
        xor (hl)
        ld (hl),a
        ret

; gx_unplot: clear the pixel.
;@ gx_unplot(A=x:u8, E=y:u8)
;@   clobbers AF BC HL
;@   cost 60..120
;@   requires y < 192
gx_unplot:
        ld c,a
        ld b,GX_TAB/256+3
        ld l,e
        ld h,GX_TAB/256
        ld a,(bc)
        add a,(hl)
.hp:    ld h,GX_TAB/256+1
        ld h,(hl)
        ld l,a
        inc b
        ld a,(bc)
        cpl
        and (hl)
        ld (hl),a
        ret

; gx_point: NZ if the pixel is set.
;@ gx_point(A=x:u8, E=y:u8) -> NZ=set:bool
;@   clobbers AF BC HL
;@   cost 60..120
;@   requires y < 192
gx_point:
        ld c,a
        ld b,GX_TAB/256+3
        ld l,e
        ld h,GX_TAB/256
        ld a,(bc)
        add a,(hl)
.hp:    ld h,GX_TAB/256+1
        ld h,(hl)
        ld l,a
        inc b
        ld a,(bc)
        and (hl)
        ret

; gx_addr: HL = the byte holding pixel (x, y), A = its bit (a mask).
;@ gx_addr(A=x:u8, E=y:u8) -> HL=address:ptr, A=mask:u8
;@   clobbers F BC
;@   cost 50..120
;@   requires y < 192
gx_addr:
        ld c,a
        ld b,GX_TAB/256+3
        ld l,e
        ld h,GX_TAB/256
        ld a,(bc)
        add a,(hl)
.hp:    ld h,GX_TAB/256+1
        ld h,(hl)
        ld l,a
        inc b
        ld a,(bc)
        ret

; gx_pset: the pixel in the current mode; nothing if y >= 192.
;@ gx_pset(A=x:u8, E=y:u8)
;@   clobbers AF BC HL
;@   cost 26..109
gx_pset:
        ld c,a
        ld a,e
        cp 192
        ret nc
        ld b,GX_TAB/256+3
        ld l,e
        ld h,GX_TAB/256
        ld a,(bc)
        add a,(hl)
.hp:    ld h,GX_TAB/256+1
        ld h,(hl)
        ld l,a
        inc b
        ld a,(bc)
.iv:    nop                     ; CPL when clearing
.o3:    or (hl)                 ; OR / XOR / AND
        ld (hl),a
        ret

; ---------------------------------------------------------------------
; gx_down / gx_up: HL = the address one pixel row below / above (in the
; screen's layout; not past the buffer's top or bottom row).
;@ gx_down(HL=address:ptr) -> HL=address:ptr
;@   clobbers AF
;@   cost 26..65
;@ gx_up(HL=address:ptr) -> HL=address:ptr
;@   clobbers AF
;@   cost 30..69
; ---------------------------------------------------------------------
gx_down:
        inc h
        ld a,h
        and 7
        ret nz
        ld a,l
        add a,32
        ld l,a
        ret c
        ld a,h
        sub 8
        ld h,a
        ret

gx_up:
        dec h
        ld a,h
        cpl
        and 7
        ret nz
        ld a,l
        sub 32
        ld l,a
        ret c
        ld a,h
        add a,8
        ld h,a
        ret

; ---------------------------------------------------------------------
; gx_line: a line from (H, L) to (D, E) = (x0, y0) to (x1, y1), both
; ends included, in the current mode. Bresenham, drawn downwards (the
; ends are swapped if y1 < y0), the error starting at half the major
; delta: the same pixels whichever end comes first... except for lines
; with y0 = y1, drawn from H. XOR-safe: every pixel once.
;@ gx_line(HL=p0:u16, DE=p1:u16)
;@   clobbers AF BC DE HL
;@   cost 250..400 + 74..110 per pixel
;@   stack 4
;@   requires y0 < 192, y1 < 192
; ---------------------------------------------------------------------
gx_line:
        ld a,e
        sub l
        jr nc,.down
        ex de,hl                ; draw downwards: y0 <= y1
        neg
.down:  ld b,a                  ; B = dy
        ld a,d
        sub h                   ; dx
        ld c,$09                ; RRC C, INC L: to the right
        ld e,$2C
        jr nc,.right
        neg
        ld c,$01                ; RLC C, DEC L: to the left
        ld e,$2D
.right: ld d,a                  ; D = |dx|
        ld a,c
        ld (.xa+1),a
        ld (.xb+1),a
        ld a,e
        ld (.xi1),a
        ld (.xi2),a
        push bc
        push de
        ld a,h                  ; the first pixel (as gx_addr)
        ld e,l
        ld c,a
        ld b,GX_TAB/256+3
        ld l,e
        ld h,GX_TAB/256
        ld a,(bc)
        add a,(hl)
.hp:    ld h,GX_TAB/256+1
        ld h,(hl)
        ld l,a
        inc b
        ld a,(bc)
.iv:    nop                     ; CPL when clearing
        pop de
        pop bc
        ld c,a                  ; C = the pixel mask
        ld a,d
        cp b
        jr c,.ym                ; |dx| < dy: one pixel per row
        ld (.xd+1),a            ; one pixel per column
        ld e,b                  ; E = dy
        ld b,a
        inc b                   ; |dx| + 1 pixels (0 = 256)
        srl a
        ld d,a                  ; D = the error, |dx| / 2
.xl:    ld a,c
.o1:    or (hl)
        ld (hl),a
.xa:    rrc c
.w1:    jr nc,.x1               ; JR C when clearing (inverted mask)
.xi1:   inc l
.x1:    ld a,d
        sub e
        jr nc,.x2
.xd:    add a,0                 ; + |dx|
        ld d,a
        inc h                   ; one row down
        ld a,h
        and 7
        jr nz,.x3
        ld a,l
        add a,32
        ld l,a
        jr c,.x3
        ld a,h
        sub 8
        ld h,a
.x3:    djnz .xl
        ret
.x2:    ld d,a
        djnz .xl
        ret
.ym:    ld a,b
        ld (.yd+1),a
        ld e,d                  ; E = |dx|
        inc b                   ; dy + 1 pixels
        srl a
        ld d,a                  ; the error, dy / 2
.yl:    ld a,c
.o2:    or (hl)
        ld (hl),a
        inc h
        ld a,h
        and 7
        jr z,.yrow
.y1:    ld a,d
        sub e
        jr nc,.y2
.yd:    add a,0                 ; + dy
        ld d,a
.xb:    rrc c
.w2:    jr nc,.y3
.xi2:   inc l
.y3:    djnz .yl
        ret
.y2:    ld d,a
        djnz .yl
        ret
.yrow:  ld a,l
        add a,32
        ld l,a
        jr c,.y1
        ld a,h
        sub 8
        ld h,a
        jr .y1

; ---------------------------------------------------------------------
; gx_line_clip: the part of the line from (x0, y0) to (x1, y1) inside
; gx_view (x0, y0, x1, y1 inclusive), in the current mode. HL points at
; four i16: x0, y0, x1, y1 (any values). Cohen-Sutherland: both ends
; inside go straight to gx_line, both beyond one boundary draw nothing.
; Otherwise each end outside moves onto the boundary its outcode names
; (left, right, above, below first), the other coordinate computed from
; the original ends: e + d * |limit - e| / |d|, rounded (half up). An
; end takes at most two cuts, each about 1,100-2,000 T (less when the
; line is short). Exact model: zx_gfx::raster::clip_line.
;@ gx_line_clip(HL=y:ptr)
;@   clobbers AF BC DE HL
;@   cost 300..16200 + 74..110 per pixel
;@   stack 8
; ---------------------------------------------------------------------
gx_line_clip:
        push hl                 ; the fast way: all four coordinates
        ld b,(hl)               ; bytes within gx_view (about 300 T)
        inc hl
        ld a,(hl)
        inc hl
        ld c,(hl)
        inc hl
        or (hl)
        inc hl
        ld d,(hl)
        inc hl
        or (hl)
        inc hl
        ld e,(hl)
        inc hl
        or (hl)
        jr nz,.full             ; a high byte set
        ld hl,gx_view
        ld a,b
        cp (hl)
        jr c,.full              ; x0 < vx0
        ld a,d
        cp (hl)
        jr c,.full
        inc l
        ld a,c
        cp (hl)
        jr c,.full              ; y0 < vy0
        ld a,e
        cp (hl)
        jr c,.full
        inc l
        ld a,(hl)
        cp b
        jr c,.full              ; x0 > vx1
        cp d
        jr c,.full
        inc l
        ld a,(hl)
        cp c
        jr c,.full              ; y0 > vy1
        cp e
        jr c,.full
        pop hl
        ld h,b
        ld l,c
        jp gx_line
.full:  pop hl
        ld de,gx_cp
        ld bc,8
        ldir                    ; P0, Q0
        ld hl,gx_cq
        call .code
        ld (gx_ck),a            ; Q's outcode
        ld hl,gx_cp
        call .code
        ld b,a                  ; P's
        ld a,(gx_ck)
        ld c,a
        or b
        jp z,.in                ; both inside
        ld a,b
        and c
        ret nz                  ; both beyond one boundary
        push bc
        ld hl,(gx_cq+2)         ; |dy|, |dx| and their signs
        ld de,(gx_cp+2)
        or a
        sbc hl,de
        call .absd
        ld (gx_cm+2),hl
        sbc a,a
        and 2
        ld (gx_sg),a            ; bit 1: dy < 0
        ld hl,(gx_cq)
        ld de,(gx_cp)
        or a
        sbc hl,de
        call .absd
        ld (gx_cm),hl
        ld a,(gx_sg)
        adc a,0
        ld (gx_sg),a            ; bit 0: dx < 0
        ld hl,(gx_cp)           ; P' = P0
        ld (gx_co),hl
        ld hl,(gx_cp+2)
        ld (gx_co+2),hl
        pop bc
        ld a,b                  ; P's outcode
        ld b,4
.pl:    or a
        jr z,.q
        push bc
        ld e,a
        ld a,(gx_sg)
        ld c,a
        ld a,e
        ld hl,gx_cp
        ld de,gx_co
        call .cut
        ld hl,gx_co
        call .code
        pop bc
        ld e,a
        ld a,(gx_ck)
        and e
        ret nz                  ; now beyond Q's boundary: nothing
        ld a,e
        djnz .pl
        or a
        ret nz                  ; still outside after four cuts
.q:     ld hl,(gx_cq)           ; Q' = Q0
        ld (gx_ci),hl
        ld hl,(gx_cq+2)
        ld (gx_ci+2),hl
        ld a,(gx_ck)
        ld b,4
.ql:    or a
        jr z,.draw
        push bc
        ld e,a
        ld a,(gx_sg)
        xor 3                   ; from Q the line runs the other way
        ld c,a
        ld a,e
        ld hl,gx_cq
        ld de,gx_ci
        call .cut
        ld hl,gx_ci
        call .code
        pop bc
        djnz .ql
        or a
        ret nz
.draw:  ld a,(gx_co)
        ld h,a
        ld a,(gx_co+2)
        ld l,a
        ld a,(gx_ci)
        ld d,a
        ld a,(gx_ci+2)
        ld e,a
        jp gx_line
.in:    ld a,(gx_cp)
        ld h,a
        ld a,(gx_cp+2)
        ld l,a
        ld a,(gx_cq)
        ld d,a
        ld a,(gx_cq+2)
        ld e,a
        jp gx_line

; .code: A = the outcode of the point at HL (in GX_TAB's first page):
; 1 left, 2 right, 4 above, 8 below.
.code:  ld e,(hl)
        inc l
        ld a,(hl)
        inc l
        or a
        jr z,.cx
        ld c,1                  ; negative: left
        jp m,.cy
        ld c,2                  ; 256 and more: right
        jr .cy
.cx:    ld c,0
        ld a,(gx_view+2)
        cp e
        jr nc,.cx1
        ld c,2
        jr .cy
.cx1:   ld a,(gx_view)
        ld b,a
        ld a,e
        cp b
        jr nc,.cy
        ld c,1
.cy:    ld e,(hl)
        inc l
        ld a,(hl)
        or a
        jr z,.cy0
        ld a,4
        jp m,.cy1
        ld a,8
.cy1:   or c
        ret
.cy0:   ld a,(gx_view+3)
        cp e
        ld a,8
        jr c,.cy1
        ld a,(gx_view+1)
        ld b,a
        ld a,e
        cp b
        ld a,4
        jr c,.cy1
        ld a,c
        ret

; .absd: HL = |HL| after SBC HL,DE (the true, 17-bit difference's
; magnitude); carry = it was negative.
.absd:  jp po,.ab1
        jp p,.ab2               ; overflowed: the sign is inverted
        or a
        ret
.ab1:   jp m,.ab2
        or a
        ret
.ab2:   xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
        scf
        ret

; .cut: move the end at DE (its original at HL, outcode A, C = the
; signs of the line's direction from it: bit 0 x, bit 1 y) onto the
; boundary of A's lowest bit.
.cut:   push de
        ld b,a
        ld a,c
        ld (gx_neg),a
        ex de,hl                ; DE = the original end
        ld hl,gx_view
        rr b
        jr c,.kx                ; left: x = vx0
        ld l,gx_view+2 & 255
        rr b
        jr c,.kx                ; right: x = vx1
        ld l,gx_view+1 & 255
        rr b
        jr c,.ky                ; above: y = vy0
        ld l,gx_view+3 & 255    ; below: y = vy1
.ky:    ld a,(hl)
        ld (gx_lim),a
        ld a,(gx_neg)
        and 1                   ; x moves the other way
        ld (gx_neg),a
        ex de,hl
        ld e,(hl)
        inc l
        ld d,(hl)
        inc l
        ld (gx_eo),de           ; the coordinate computed: x
        ld e,(hl)
        inc l
        ld d,(hl)               ; DE = y, the one cut
        ld hl,(gx_cm+2)
        ld (gx_dk),hl
        ld hl,(gx_cm)
        ld (gx_do),hl
        ld a,2
        jr .k
.kx:    ld a,(hl)
        ld (gx_lim),a
        ld a,(gx_neg)
        and 2
        ld (gx_neg),a
        ex de,hl
        ld e,(hl)
        inc l
        ld d,(hl)               ; DE = x, the one cut
        inc l
        ld c,(hl)
        inc l
        ld b,(hl)
        ld (gx_eo),bc           ; the coordinate computed: y
        ld hl,(gx_cm)
        ld (gx_dk),hl
        ld hl,(gx_cm+2)
        ld (gx_do),hl
        xor a
.k:     ld (gx_ax),a
        ld a,(gx_lim)           ; |limit - e|
        ld l,a
        ld h,0
        or a
        sbc hl,de
        call .absd
        ex de,hl
        ld bc,(gx_do)
        call .mul               ; DEHL = |d other| * |limit - e|
        ld bc,(gx_dk)
        push bc
        srl b
        rr c
        add hl,bc               ; + |d cut| / 2
        jr nc,.k1
        inc de
.k1:    pop bc
        ld a,(gx_do+1)          ; 0: the quotient fits a byte
        call .div
        ld de,(gx_eo)
        ld a,(gx_neg)
        or a
        jr z,.k2
        ex de,hl
        or a
        sbc hl,de               ; e - q
        jr .k3
.k2:    add hl,de               ; e + q
.k3:    ex de,hl
        pop hl
        ld a,(gx_ax)
        or a
        ld a,(gx_lim)
        jr nz,.k4
        ld (hl),a               ; x = the limit, y computed
        inc l
        ld (hl),0
        inc l
        ld (hl),e
        inc l
        ld (hl),d
        ret
.k4:    ld (hl),e               ; x computed, y = the limit
        inc l
        ld (hl),d
        inc l
        ld (hl),a
        inc l
        ld (hl),0
        ret

; .mul: DEHL = BC * DE (unsigned; 8 steps when D = 0).
.mul:   ld hl,0
        ld a,d
        or a
        ld a,16
        jr nz,.m1
        ld d,e
        ld e,h
        ld a,8
.m1:    add hl,hl
        rl e
        rl d
        jr nc,.m2
        add hl,bc
        jr nc,.m2
        inc de
.m2:    dec a
        jr nz,.m1
        ret

; .div: HL = DEHL / BC, the quotient known to fit 16 bits (8 steps when
; A = 0: it fits a byte).
.div:   or a
        ld a,16
        jr nz,.d1
        ld d,e
        ld e,h
        ld h,l
        ld l,0
        ld a,8
.d1:    add hl,hl
        ex de,hl
        adc hl,hl
        jr c,.d3                ; 17 bits: more than BC
        and a
        sbc hl,bc
        jr nc,.d2
        add hl,bc
        ex de,hl
        dec a
        jr nz,.d1
        ret
.d3:    and a
        sbc hl,bc
.d2:    ex de,hl
        inc l
        dec a
        jr nz,.d1
        ret

; ---------------------------------------------------------------------
; The view's rows, all at once: gx_clear_view fills them, gx_copy_view
; copies them between buffers. Both work on whole character rows (those
; gx_view's y0..y1 meet), the full width; whole thirds as one run.
;
; gx_clear_view: A = the fill byte (0 clears), into the target. PUSH,
; from the top of each run down, with interrupts on: the lowest
; GX_GUARD bytes of each run (a multiple of 32; default 64, more than an
; interrupt pushes) are written with LD, so an interrupt's pushes only
; land on bytes not yet cleared. (An interrupt hook must not page out
; the target's bank meanwhile.) 4 KB: about 24,000 T (5.9 T a byte).
;@ gx_clear_view(A=fill:u8)
;@   clobbers AF BC DE HL
;@   cost 2600..6400 + 5..11 per byte
;@   stack 4
;@   sp guarded GX_GUARD
; ---------------------------------------------------------------------
        IFNDEF GX_GUARD
GX_GUARD    equ 64
        ENDIF
;@ config GX_GUARD 64
gx_clear_view:
        ld (gx_vfl),a
        call .start
.lp:    call .next
        ret c
        call .fill
        jr .lp

; .start / .next: the view's runs, one at a time. .next returns HL = a
; run's offset in the buffer, BC = its length (a multiple of 32); carry
; when there are no more. Whole thirds come as one run, a part of a
; third as eight (one per pixel line).
.start: ld a,(gx_view+1)
        rrca
        rrca
        rrca
        and 31
        ld (gx_vr),a            ; the next character row
        ld a,(gx_view+3)
        rrca
        rrca
        rrca
        and 31
        ld (gx_vr+1),a          ; the last
        xor a
        ld (gx_vl),a            ; no part-third lines pending
        ret
.next:  ld a,(gx_vl)
        or a
        jr z,.n0
.np:    dec a                   ; the next line of a part of a third
        ld (gx_vl),a
        ld hl,(gx_vo)
        inc h
        ld (gx_vo),hl
        dec h
        ld a,(gx_vn)
        ld c,a
        ld b,0
        or a
        ret
.n0:    ld hl,gx_vr
        ld c,(hl)
        inc l
        ld b,(hl)
        ld a,b
        cp c
        ret c                   ; done
        ld a,c                  ; E = the last row in this third
        or 7
        cp b
        jr c,.e1
        ld a,b
.e1:    ld e,a
        ld a,c
        and 7
        jr nz,.pt
        ld a,e
        and 7
        cp 7
        jr nz,.pt
.fl:    ld a,e                  ; a whole third: and the next?
        add a,8
        cp b
        jr z,.f1
        jr nc,.f2
.f1:    ld e,a
        jr .fl
.f2:    ld a,e                  ; one run: row C * 256, rows * 256 bytes
        inc a
        ld (gx_vr),a
        sub c
        ld h,c
        ld l,0
        ld b,a
        ld c,l
        or a
        ret
.pt:    ld a,e                  ; part of a third: eight runs
        inc a
        ld (gx_vr),a
        sub c
        rrca
        rrca
        rrca
        ld (gx_vn),a            ; rows * 32
        ld a,c
        and 7
        rrca
        rrca
        rrca
        ld l,a
        ld a,c
        and $18
        ld h,a
        ld (gx_vo),hl
        ld a,8
        jr .np

; .fill: BC bytes from offset HL of the target, with gx_vfl.
.fill:  ld a,(gx_tgt)           ; HL = the run's first byte
        add a,h
        ld h,a
        ld a,(gx_vfl)
        ld d,a
        ld e,a
        ld a,c                  ; BC - GX_GUARD: the part to PUSH
        sub GX_GUARD
        ld c,a
        jr nc,.o1
        dec b
.o1:    bit 7,b
        jr nz,.small            ; no longer than the guard: LD only
        ld a,b
        or c
        jr z,.small
        push hl
        ld a,GX_GUARD
        add a,l
        ld l,a
        jr nc,.o2
        inc h
.o2:    add hl,bc               ; the run's end
        ld a,c                  ; 32-byte blocks
        rlca
        rlca
        rlca
        and 7
        ld c,a
        ld a,b
        add a,a
        add a,a
        add a,a
        or c
        ld (.sp+1),sp
        ld sp,hl
        rra                     ; 64-byte blocks; an odd one first
        ld b,a
        jr nc,.p64
        inc b
        jr .p32
.p64:
        rept 16
        push de
        endr
.p32:
        rept 16
        push de
        endr
        djnz .p64
.sp:    ld sp,0
        pop hl
        ld a,GX_GUARD
        jr .ldf
.small: ld a,c
        add a,GX_GUARD
.ldf:   rlca                    ; 32-byte blocks
        rlca
        rlca
        and 7
        ret z
        ld b,a
.l32:
        rept 32
        ld (hl),e
        inc l
        endr
        djnz .l32
        ret

; gx_copy_view: the view's rows from the buffer at A*256 to the one at
; E*256 (both in the screen's layout, $2000-aligned, or $40 / $C0):
; LDI, 32 a check (16.3 T a byte; 4 KB about 67,000 T). No DI.
;@ gx_copy_view(A=src:u8, E=dst:u8)
;@   clobbers AF BC DE HL
;@   cost 1200..3700 + 16..17 per byte
;@   stack 2
;@   requires src & $1F = 0, dst & $1F = 0
gx_copy_view:
        ld (gx_vfl),a           ; (the source)
        ld a,e
        ld (gx_vdst),a
        call gx_clear_view.start
.lp:    call gx_clear_view.next
        ret c
        ld a,(gx_vfl)
        add a,h                 ; source
        ld d,h
        ld h,a
        ld a,(gx_vdst)
        add a,d
        ld d,a
        ld e,l
.c32:
        rept 32
        ldi
        endr
        jp pe,.c32
        jr .lp

; ---------------------------------------------------------------------
; gx_flood: set the clear pixels 4-connected to (x, y) = (A, E) inside
; gx_view, in the target: a scanline fill. A seed is popped; if still
; clear, its row's clear run is found and set (gx_hline), and the
; leftmost pixel of each clear run in the rows above and below is pushed
; (above first). Up to 64 seeds wait (in GX_TAB's spare bytes); more are
; dropped, so a very ragged region may keep clear parts. Slow (about
; 150 T a pixel tested): for title screens. Exact model:
; zx_gfx::raster::flood.
;@ gx_flood(A=x:u8, E=y:u8)
;@   clobbers AF BC DE HL
;@   stack 6
; ---------------------------------------------------------------------
gx_flood:
        ld hl,gx_view
        cp (hl)
        ret c                   ; x < vx0
        inc l
        ld d,a
        ld a,e
        cp (hl)
        ret c                   ; y < vy0
        inc l
        ld a,(hl)
        cp d
        ret c                   ; x > vx1
        inc l
        ld a,(hl)
        cp e
        ret c                   ; y > vy1
        ld hl,gx_seeds
        ld (hl),d               ; the first seed
        inc h
        ld (hl),e
        ld a,1
        ld (gx_fsp),a
        ld a,(gx_pat)
        push af
        ld a,$FF
        ld (gx_pat),a
.pop:   ld a,(gx_fsp)
        or a
        jp z,.done
        dec a
        ld (gx_fsp),a
        add a,gx_seeds & 255
        ld l,a
        ld h,gx_seeds / 256
        ld d,(hl)               ; x
        inc h
        ld e,(hl)               ; y
        ld a,e
        ld (gx_fy),a
        ld a,d
        push de
        call gx_point
        pop de
        jr nz,.pop              ; set since: nothing
        ld a,d
        ld (gx_fl),a
        ld (gx_fr),a
.left:  ld a,(gx_view)
        ld b,a
        ld a,(gx_fl)
        cp b
        jr z,.right
        dec a
        ld e,a
        push de
        ld a,(gx_fy)
        ld e,a
        ld a,d
        ld a,(gx_fl)
        dec a
        call gx_point
        pop de
        jr nz,.right
        ld hl,gx_fl
        dec (hl)
        jr .left
.right: ld a,(gx_view+2)
        ld b,a
        ld a,(gx_fr)
        cp b
        jr z,.fill
        inc a
        ld e,a
        ld a,(gx_fy)
        ld d,a
        ld a,e
        ld e,d
        call gx_point
        jr nz,.fill
        ld hl,gx_fr
        inc (hl)
        jr .right
.fill:  ld a,(gx_fr)
        ld e,a
        ld a,(gx_fy)
        ld c,a
        ld a,(gx_fl)
        call gx_hline
        ld a,(gx_fy)
        ld hl,gx_view+1
        cp (hl)
        jr z,.below
        dec a
        call .row
.below: ld a,(gx_fy)
        ld hl,gx_view+3
        cp (hl)
        jp z,.pop
        inc a
        call .row
        jp .pop
.done:  pop af
        ld (gx_pat),a
        ret

; .row: push a seed for each clear run of row A between gx_fl and gx_fr.
.row:   ld (gx_fn),a
        ld a,(gx_fl)
.r1:    ld (gx_fx),a
        ld hl,gx_fn
        ld e,(hl)
        call gx_point
        jr nz,.r3
        ld a,(gx_fsp)           ; clear: a seed, if there is room
        cp 64
        jr nc,.r2
        ld c,a
        inc a
        ld (gx_fsp),a
        ld a,c
        add a,gx_seeds & 255
        ld l,a
        ld h,gx_seeds / 256
        ld a,(gx_fx)
        ld (hl),a
        inc h
        ld a,(gx_fn)
        ld (hl),a
.r2:    ld a,(gx_fr)            ; past the run
        ld b,a
        ld a,(gx_fx)
        cp b
        ret nc
        inc a
        ld (gx_fx),a
        ld hl,gx_fn
        ld e,(hl)
        call gx_point
        jr z,.r2
.r3:    ld a,(gx_fr)
        ld b,a
        ld a,(gx_fx)
        cp b
        ret nc
        inc a
        jr .r1

; ---------------------------------------------------------------------
; gx_vline: a vertical line, x = A, from y E to y C (in the mode).
;@ gx_vline(A=x:u8, E=y0:u8, C=y1:u8)
;@   clobbers AF BC DE HL
;@   cost 270..420 + 74..110 per pixel
;@   stack 4
;@   requires y0 < 192, y1 < 192
gx_vline:
        ld h,a
        ld l,e
        ld d,a
        ld e,c
        jp gx_line

; ---------------------------------------------------------------------
; Spans: pixels x0..x1 (A..E, x0 <= x1) of row C replaced by gx_pat
; (gx_hline) or gx_pat2 (gx_hline2). About 160 T, plus 11 per byte
; between the two ends.
;@ gx_hline(A=x0:u8, E=x1:u8, C=y:u8)
;@   clobbers AF BC DE HL
;@   cost 200..350 + 11 per byte
;@   requires x0 <= x1, y < 192
;@ gx_hline2(A=x0:u8, E=x1:u8, C=y:u8)
;@   clobbers AF BC DE HL
;@   cost 200..360 + 11 per byte
;@   requires x0 <= x1, y < 192
; ---------------------------------------------------------------------
gx_hline2:
        ld b,a
        ld a,(gx_pat2)
        jr gx_hline.go
gx_hline:
        ld b,a
        ld a,(gx_pat)
.go:    ld (.pv+1),a
        ld a,b
        ld l,c                  ; row y
        ld h,GX_TAB/256
        ld b,GX_TAB/256+3
        ld c,a
        ld a,(bc)
        ld d,a                  ; D = x0 / 8
        add a,(hl)
.hp:    ld h,GX_TAB/256+1
        ld h,(hl)
        ld l,a                  ; HL = the first byte
        inc b
        ld a,(bc)
        add a,a
        dec a                   ; x0's bit and those right of it
        ld c,e
        ld e,a                  ; E = the left mask
        ld a,(bc)
        neg                     ; x1's bit and those left of it
        ld (.rm+1),a
        dec b
        ld a,(bc)               ; x1 / 8
        sub d
        jr nz,.wide
.rm:    ld a,0                  ; one byte: both masks
        and e
        ld e,a
.pv:    ld a,0                  ; (the pattern)
        xor (hl)
        and e
        xor (hl)
        ld (hl),a
        ret
.wide:  ld b,a                  ; B = bytes after the first (1-31)
        ld a,(.pv+1)
        ld d,a
        xor (hl)                ; the first byte
        and e
        xor (hl)
        ld (hl),a
        inc l
        ld a,b                  ; B - 1 whole bytes: into the run
        add a,a
        neg
        add a,62
        ld (.j+1),a
        ld a,d
.j:     jr $+2                  ; (displacement patched)
        rept 30
        ld (hl),a
        inc l
        endr
        ld a,(.rm+1)            ; the last byte
        ld e,a
        ld a,d
        xor (hl)
        and e
        xor (hl)
        ld (hl),a
        ret

; gx_span2: pixels x0..x1 of row C: those left of `split` (B) get
; gx_pat, the others gx_pat2 (a horizon: sky one side, ground the other).
;@ gx_span2(A=x0:u8, E=x1:u8, C=y:u8, B=split:u8)
;@   clobbers AF BC DE HL
;@   cost 150..800 + 11 per byte
;@   stack 6
;@   requires x0 <= x1, y < 192
gx_span2:
        ld d,a
        ld a,b
        cp d
        jr c,.allr              ; split <= x0: all gx_pat2
        jr z,.allr
        dec a                   ; the last pixel left of split
        cp e
        jr nc,.alll             ; split > x1: all gx_pat
        push bc
        push de
        ld e,a
        ld a,d
        call gx_hline
        pop de
        pop bc
        ld a,b
        jp gx_hline2
.allr:  ld a,d
        jp gx_hline2
.alll:  ld a,d
        jp gx_hline

; ---------------------------------------------------------------------
; Rectangles: HL points at x0, y0, x1, y1 (bytes, x0 <= x1, y0 <= y1).
;
; gx_rect: the outline, in the mode (each corner once: XOR-safe).
;@ gx_rect(HL=box:ptr)
;@   clobbers AF BC DE HL
;@   cost 300..1700 + 74..110 per pixel
;@   stack 10
;@   requires y1 < 192
; ---------------------------------------------------------------------
gx_rect:
        ld b,(hl)               ; x0
        inc hl
        ld c,(hl)               ; y0
        inc hl
        ld d,(hl)               ; x1
        inc hl
        ld e,(hl)               ; y1
        push de
        push bc
        ld h,b                  ; top: (x0, y0) - (x1, y0)
        ld l,c
        ld e,c
        call gx_line
        pop bc
        pop de
        ld a,e
        cp c
        ret z                   ; one row
        push de
        push bc
        ld h,b                  ; bottom: (x0, y1) - (x1, y1)
        ld l,e
        call gx_line
        pop bc
        pop de
        inc c                   ; the sides, between the two
        ld a,e
        dec a
        cp c
        ret c                   ; two rows: no sides
        ld e,a
        push de
        push bc
        ld a,b
        call gx_vline           ; (x0, y0+1) - (x0, y1-1)
        pop bc
        pop de
        ld a,d
        cp b
        ret z                   ; one column
        jp gx_vline

; gx_fill: the rectangle filled with gx_pat.
;@ gx_fill(HL=box:ptr)
;@   clobbers AF BC DE HL
;@   cost 20..40 + 300..440 per row + 11 per byte
;@   stack 6
;@   requires y1 < 192
gx_fill:
        ld b,(hl)               ; x0
        inc hl
        ld c,(hl)               ; y0
        inc hl
        ld d,(hl)               ; x1
        inc hl
        ld e,(hl)               ; y1
.row:   push bc
        push de
        ld a,b
        ld e,d
        call gx_hline
        pop de
        pop bc
        ld a,c
        cp e
        ret z
        inc c
        jr .row

; ---------------------------------------------------------------------
; gx_circle: a circle of radius A around (H, L) = (x, y), in the mode,
; each pixel once (XOR-safe). Midpoint algorithm. The whole circle must
; be on the screen horizontally; rows below 191 are left out.
;@ gx_circle(HL=centre:u16, A=r:u8)
;@   clobbers AF BC DE HL
;@   cost 50..400 + 100..300 per pixel
;@   stack 12
;@   requires x - r >= 0, x + r <= 255, y >= r, r < 128
; ---------------------------------------------------------------------
gx_circle:
        ld (gx_cxy),hl          ; y, then x
        or a
        jr nz,.go
        ld a,h                  ; radius 0: the centre
        ld e,l
        jp gx_pset
.go:    call gx_mid0
.l:     ld a,b
        cp c
        ret c                   ; y > x: done
        push de
        push bc
        call .four              ; (x, y)
        pop bc
        push bc
        ld a,b
        cp c
        jr z,.diag
        ld a,c                  ; (y, x)
        ld c,b
        ld b,a
        call .four
.diag:  pop bc
        pop de
        call gx_mid
        jr .l

; .four: the points (cx +- B, cy +- C), each once.
.four:  ld a,(gx_cxy+1)
        add a,b
        ld d,a                  ; D = cx + B
        ld a,(gx_cxy)
        add a,c
        ld e,a                  ; E = cy + C
        push bc
        push de
        ld a,d
        call gx_pset
        pop de
        pop bc
        ld a,b
        or a
        jr z,.f2
        push bc
        push de
        ld a,(gx_cxy+1)
        sub b
        call gx_pset            ; (cx - B, cy + C)
        pop de
        pop bc
.f2:    ld a,c
        or a
        ret z
        ld a,(gx_cxy)
        sub c
        ld e,a                  ; cy - C
        push bc
        push de
        ld a,d
        call gx_pset
        pop de
        pop bc
        ld a,b
        or a
        ret z
        ld a,(gx_cxy+1)
        sub b
        jp gx_pset

; gx_disc: a disc of radius A around (H, L), rows filled with gx_pat.
;@ gx_disc(HL=centre:u16, A=r:u8)
;@   clobbers AF BC DE HL
;@   cost 0..300 + 270..2700 per step
;@   stack 12
;@   requires x - r >= 0, x + r <= 255, y >= r, y + r < 192, r < 128
gx_disc:
        ld (gx_cxy),hl
        or a
        jr nz,.go
        ld a,h                  ; radius 0: the centre
        ld e,h
        ld c,l
        jp gx_hline
.go:    call gx_mid0
.l:     ld a,b
        cp c
        ret c
        push de
        push bc
        call .rows              ; rows cy +- y, half-width x
        pop bc
        push bc
        ld a,b                  ; rows cy +- x, half-width y
        ld b,c
        ld c,a
        call .rows
        pop bc
        pop de
        call gx_mid
        jr .l

; .rows: rows cy + C and cy - C (once if C = 0), x from cx - B to cx + B.
.rows:  ld a,(gx_cxy)
        add a,c
        call .row
        ld a,c
        or a
        ret z
        ld a,(gx_cxy)
        sub c
.row:   push bc
        ld c,a
        ld a,(gx_cxy+1)
        ld d,a
        add a,b
        ld e,a                  ; cx + B
        ld a,d
        sub b                   ; cx - B
        call gx_hline
        pop bc
        ret

; gx_mid0: the midpoint circle's start for radius A: B = x = r,
; C = y = 0, DE = the error, 1 - r.
;@ gx_mid0(A=r:u8) -> B=x:u8, C=y:u8, DE=err:i16
;@   clobbers AF HL
;@   cost 62
gx_mid0:
        ld b,a
        ld c,0
        ld e,a
        ld d,c
        ld hl,1
        or a
        sbc hl,de
        ex de,hl
        ret

; gx_mid: the midpoint circle's step: y + 1, and x - 1 if the error
; says so (B = x, C = y, DE = the error).
;@ gx_mid(B=x:u8, C=y:u8, DE=err:i16) -> B=x:u8, C=y:u8, DE=err:i16
;@   clobbers AF HL
;@   cost 77..97
gx_mid:
        inc c
        bit 7,d
        jr nz,.inc              ; error < 0: + 2y + 1
        dec b                   ; else x - 1, + 2(y - x) + 1
        ld a,c
        sub b
        ld l,a
        sbc a,a
        ld h,a
        jr .add
.inc:   ld l,c
        ld h,0
.add:   add hl,hl
        inc hl
        add hl,de
        ex de,hl
        ret
