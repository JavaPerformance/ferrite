; =====================================================================
; Ferrite Game Kit 2 - scaled sprites for the road (rsp_): an object
; drawn at the size its distance gives, from up to 8 pre-drawn sizes
; made by zx_gfx::road::make_scaled (area-averaged from one master
; image, the mask dilated by a pixel so every size keeps an outline),
; each in 4 pre-shifts (2-pixel steps), masked, clipped at the view's
; sides and top and at the crest row in front of it. Kit 10,
; docs/kit2/ROAD.md §4.4. On Kit 3's frame idea, for the road: drawn
; into road.asm's drawing screen (the hidden screen, or the 48K's
; shadow) after road_draw.
;
;       call road_collect       ; road_objs, far to near
;   each:
;       ld hl,pole              ; the object (make_scaled's rsp_obj)
;       ld de,road_objs+10*i    ; where (road_obj: x, y, s, clip)
;       call rsp_draw           ; C: drawn
;
; Object: db sizes; per size, largest first: dw the least scale (8.8 px
; a unit) it is used from, dw its frame. Frame: db bytes a row (with
; the shift's extra byte), rows, the anchor's x (px from the left, the
; base's centre), 0; then 4 shifts x rows x bytes x (mask, data): mask
; bit 1 keeps the screen.
;
; Tests: crates/ferrite-games/tests/kit10.rs (against
; zx_gfx::road::draw_scaled, byte for byte; the costs).
;
;@ module scale uses core road
;@ struct rsp_obj 1
;@   field sizes:u8 @0
;@ var rsp_last:u8 readonly
rsp_last    equ ROAD_TAB+$2D0       ; the size drawn last (0 = the largest; $FF none)
rsp_wb      equ ROAD_TAB+$2D1       ; the frame's bytes a row
rsp_h       equ ROAD_TAB+$2D2
rsp_n       equ ROAD_TAB+$2D3       ; bytes drawn a row
rsp_r       equ ROAD_TAB+$2D4       ; the row being drawn, the last
rsp_r1      equ ROAD_TAB+$2D5
rsp_col     equ ROAD_TAB+$2D6       ; the first column drawn
rsp_src     equ ROAD_TAB+$2D7       ; (2)
rsp_x0      equ ROAD_TAB+$2D9       ; (2) the frame's left edge
rsp_top     equ ROAD_TAB+$2DB       ; (2) its top row

; ---------------------------------------------------------------------
; rsp_draw: HL = an object, DE = where (a road_obj: x, y the base row,
; s the scale, clip the first row hidden by the ground in front). The
; size for s, drawn masked into the drawing screen. C: drawn; NC: too
; small or out of view.
;@ rsp_draw(HL=obj:ptr<rsp_obj>, DE=rec:ptr<road_obj>) -> C=drawn:bool
;@   clobbers AF BC DE HL IX
;@   cost 400..12000
;@   stack 6
; ---------------------------------------------------------------------
rsp_draw:
        push de
        pop ix                  ; IX = the record
        ld a,$FF
        ld (rsp_last),a
        ld b,(hl)               ; the sizes
        inc hl
        ld c,0
.sz:    ld e,(hl)               ; the least scale of this size
        inc hl
        ld d,(hl)
        inc hl
        push hl
        ld l,(ix+4)
        ld h,(ix+5)
        or a
        sbc hl,de
        pop hl
        jr nc,.got
        inc hl
        inc hl
        inc c
        djnz .sz
        or a
        ret                     ; too small
.got:   ld a,c
        ld (rsp_last),a
        ld e,(hl)
        inc hl
        ld d,(hl)
        ex de,hl                ; HL = the frame
        ld a,(hl)
        ld (rsp_wb),a
        inc hl
        ld a,(hl)
        ld (rsp_h),a
        inc hl
        ld e,(hl)               ; the anchor
        inc hl
        inc hl
        push hl                 ; the shifts' data
        ld d,0
        ld l,(ix+0)
        ld h,(ix+1)
        or a
        sbc hl,de
        ld (rsp_x0),hl          ; x0 = x - anchor
        ; the top row: y - rows + 1
        ld a,(rsp_h)
        ld e,a
        ld l,(ix+2)
        ld h,(ix+3)
        or a
        sbc hl,de
        inc hl
        ld (rsp_top),hl
        ; the last row: min(y, clip - 1, ROAD_BOT)
        ld l,(ix+2)
        ld h,(ix+3)
        bit 7,h
        jp nz,.none
        ld a,h
        or a
        ld a,ROAD_BOT
        jr nz,.r1
        ld a,l
        cp ROAD_BOT+1
        jr c,.r1
        ld a,ROAD_BOT
.r1:    ld b,a
        ld a,(ix+6)
        or a
        jp z,.none
        dec a
        cp b
        jr nc,.r2
        ld b,a
.r2:    ld a,b
        ld (rsp_r1),a
        ; the first row: max(top, 64)
        ld hl,(rsp_top)
        bit 7,h
        jr nz,.t64
        ld a,h
        or a
        jp nz,.none
        ld a,l
        cp 64
        jr nc,.t1
.t64:   ld a,64
.t1:    ld (rsp_r),a
        ld c,a
        ld a,(rsp_r1)
        cp c
        jp c,.none
        ld hl,rd_sclean         ; the plain sky written over on this screen
        ld a,(road_tgt)
        rla
        jr nc,.m0
        inc hl
.m0:    ld a,c
        cp (hl)
        jr nc,.m1
        ld (hl),a
.m1:
        ; skipped rows: (first - top) * bytes * 2
        ld a,c
        ld hl,(rsp_top)
        sub l                   ; (first - top fits a byte: rows <= 255)
        ld c,a
        ; the shift: ((x0 & 7) >> 1) * rows * bytes * 2, + skipped
        ld a,(rsp_wb)
        add a,a
        ld e,a                  ; E = bytes * 2
        ld a,c
        call mx_mul8u           ; HL = skipped * bytes * 2 (BC DE clobbered)
        push hl
        ld a,(rsp_wb)
        add a,a
        ld e,a
        ld a,(rsp_h)
        call mx_mul8u           ; HL = a shift's size
        ld a,(rsp_x0)
        and 6
        rrca
        ld b,a
        ex de,hl
        ld hl,0
        inc b
        jr .sh1
.sh0:   add hl,de
.sh1:   djnz .sh0
        pop de
        add hl,de
        pop de
        add hl,de               ; HL = the first row's data
        ; columns: x0 >> 3 (signed) .. + bytes - 1, within 0..31
        push hl
        ld hl,(rsp_x0)
        sra h
        rr l
        sra h
        rr l
        sra h
        rr l                    ; HL = the first column
        ld a,(rsp_wb)
        ld c,a                  ; C = bytes
        ld b,0                  ; B = bytes skipped at the left
        bit 7,h
        jr z,.c1
        ld a,h                  ; columns < 0: skip -col (if < bytes)
        inc a
        jr nz,.cn
        ld a,l
        neg
        cp c
        jr nc,.cn
        ld b,a
        xor a
        jr .c2
.c1:    ld a,h
        or a
        jr nz,.cn
        ld a,l
        cp 32
        jr nc,.cn
.c2:    ld (rsp_col),a          ; the first column drawn
        neg                     ; n = min(bytes - skipped, 32 - col)
        add a,32
        ld e,a
        ld a,c
        sub b
        cp e
        jr c,.c3
        ld a,e
.c3:    ld (rsp_n),a
        ld (.n+1),a             ; (the row loop's constants: immediates)
        ld c,a                  ; the source's step after a row: 2 (bytes - n)
        ld a,(rsp_wb)
        sub c
        add a,a
        ld (.skip+1),a
        ld a,(rsp_col)
        ld (.col+1),a
        ld a,(road_tgt)
        ld (.tgt+1),a
        ld a,(rsp_r1)
        ld (.last+1),a
        pop hl
        ld a,b                  ; + skipped * 2
        add a,a
        ld e,a
        ld d,0
        add hl,de
        ld (rsp_src),hl
        ; the rows: C = the row, HL = its data
        ld a,(rsp_r)
        ld c,a
.row:   ld b,road_rowlo/256
        ld a,(bc)
.col:   add a,0
        ld e,a
        inc b
        ld a,(bc)
.tgt:   add a,0
        ld d,a                  ; DE = the screen
.n:     ld b,0
.b:     ld a,(de)
        and (hl)
        inc hl
        or (hl)
        inc hl
        ld (de),a
        inc e
        djnz .b
.skip:  ld de,0                 ; (D = 0: the step < 256)
        add hl,de
        ld a,c
.last:  cp 0
        jr z,.done
        inc c
        jr .row
.done:  scf
        ret
.cn:    pop hl
        or a
        ret
.none:  pop hl
        or a
        ret
