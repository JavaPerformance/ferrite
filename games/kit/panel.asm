; =====================================================================
; Ferrite Game Kit 2 - the panel (pn_): instruments from records, each
; drawn only when its value changed on the screen being drawn (both
; 128K screens tracked): digits through the glyph planes, bars and
; lights in attributes, a heading tape of glyphs (FLIGHT.md section
; 4.6; needles, the HUD, the attitude ball and the map come later).
;
;       ld hl,speed             ; a pn_inst: kind, cell, width, colours
;       ld de,(knots)
;       call pn_digits          ; (nothing if this screen shows it)
;       ld hl,throttle
;       ld a,(thr)
;       call pn_bar
;
;@ module panel uses core maths screen
;@ struct pn_inst 10
;@   field kind:u8 @0
;@   field col:u8 @1
;@   field row:u8 @2
;@   field width:u8 @3
;@   field ink:u8 @4
;@   field off:u8 @5
;@   field shown0:u16 @6
;@   field shown1:u16 @8
; pn_inst: kind (free for the game and the panel tool), the leftmost
; cell, the width in cells (digits, a bar's cells, a tape's glyphs), the
; colour (attribute) when on and when off; shown0 / shown1: what screen
; 0 / 1 shows ($FFFF at first: pn_reset).
; =====================================================================

PI_COL      equ 1
PI_ROW      equ 2
PI_W        equ 3
PI_INK      equ 4
PI_OFF      equ 5
PI_S0       equ 6

; pn2_shown (internal): HL = the inst: Z if this screen shows DE; else
; it is recorded as shown (HL kept).
;@ pn2_shown(HL=inst:ptr<pn_inst>, DE=value:u16) -> Z=same:bool
;@   clobbers AF BC
;@   cost 90..110
;@   internal
pn2_shown:
        push hl
        ld bc,PI_S0
        add hl,bc
        ld a,(scr_hi)
        cp $40
        jr z,.s
        inc hl
        inc hl
.s:     ld a,(hl)
        cp e
        jr nz,.d
        inc hl
        ld a,(hl)
        cp d
        jr z,.x
        dec hl
.d:     ld (hl),e
        inc hl
        ld (hl),d
        or 1                    ; NZ
.x:     pop hl
        ret

; ---------------------------------------------------------------------
; pn_reset: HL = an inst: drawn again on both screens next time.
;@ pn_reset(HL=inst:ptr<pn_inst>)
;@   clobbers AF DE
;@   cost 80
; ---------------------------------------------------------------------
pn_reset:
        push hl
        ld de,PI_S0
        add hl,de
        ld a,$FF
        ld (hl),a
        inc hl
        ld (hl),a
        inc hl
        ld (hl),a
        inc hl
        ld (hl),a
        pop hl
        ret

; ---------------------------------------------------------------------
; pn_digits: DE as width decimal digits (leading zeros), right-aligned.
;@ pn_digits(HL=inst:ptr<pn_inst>, DE=value:u16)
;@   clobbers AF AF' BC DE HL IY
;@   cost 100 + 1100..1500 per digit
;@   stack 14
; ---------------------------------------------------------------------
pn_digits:
        call pn2_shown
        ret z
        push hl
        pop iy
        ex de,hl
        ld a,(iy+PI_COL)
        add a,(iy+PI_W)
        dec a
        ld b,a                  ; the last digit's column
        ld c,(iy+PI_ROW)
        ld d,(iy+PI_W)
.d:     push de
        push bc
        ld e,10
        call mx_div16_8         ; HL / 10, A = the digit
        pop bc
        push hl
        add a,"0"
        ld e,(iy+PI_INK)
        call print_glyph
        pop hl
        dec b
        pop de
        dec d
        jr nz,.d
        ret

; ---------------------------------------------------------------------
; pn_bar: a bar of width cells, A (0-255) of it lit: the cells' colour
; on (ink) or off.
;@ pn_bar(HL=inst:ptr<pn_inst>, A=value:u8)
;@   clobbers AF BC DE HL IY
;@   cost 150 + 50 per cell
; ---------------------------------------------------------------------
pn_bar:
        push af
        push hl
        pop iy
        ld c,(iy+PI_W)          ; lit = (value x width + 128) / 256
        ld b,0
        push iy
        call mx_mul16x8u
        pop iy
        ld bc,128
        add hl,bc
        adc a,0
        ld e,h
        ld d,a                  ; DE = lit (high byte: the full bar)
        ld a,d
        or a
        jr z,.l
        ld e,(iy+PI_W)
.l:     pop af
        push iy
        pop hl
        ld d,0
        call pn2_shown
        ret z
        call pn2_attr
        ld b,(iy+PI_W)
.c:     ld a,e
        or a
        ld a,(iy+PI_OFF)
        jr z,.o
        dec e
        ld a,(iy+PI_INK)
.o:     ld (hl),a
        inc l
        djnz .c
        ret

; pn2_attr (internal): HL = the attribute of the inst's (IY) cell.
;@ pn2_attr()
;@   clobbers AF HL
;@   cost 90
;@   internal
pn2_attr:
        ld a,(iy+PI_ROW)
        rrca
        rrca
        rrca
        ld l,a
        and 3
        ld h,a
        ld a,l
        and $E0
        or (iy+PI_COL)
        ld l,a
        ld a,(scr_hi)
        or $18
        add a,h
        ld h,a
        ret

; ---------------------------------------------------------------------
; pn_light: the inst's cells lit (A <> 0: ink) or not (off).
;@ pn_light(HL=inst:ptr<pn_inst>, A=state:u8)
;@   clobbers AF BC DE HL IY
;@   cost 120 + 30 per cell
; ---------------------------------------------------------------------
pn_light:
        or a
        jr z,$+4
        ld a,1
        ld e,a
        ld d,0
        push hl
        pop iy
        call pn2_shown
        ret z
        call pn2_attr
        ld a,e
        or a
        ld a,(iy+PI_OFF)
        jr z,.o
        ld a,(iy+PI_INK)
.o:     ld b,(iy+PI_W)
.c:     ld (hl),a
        inc l
        djnz .c
        ret

; ---------------------------------------------------------------------
; pn_tape: a heading tape: width glyphs from the table at DE (256 /
; width... one glyph per 8 units of A: (A / 8 + i - width / 2) & 31 into
; the 32-glyph strip at DE), A the heading (256 a turn).
;@ pn_tape(HL=inst:ptr<pn_inst>, A=value:u8, DE=strip:ptr<const u8[]>)
;@   clobbers AF AF' BC DE HL IY
;@   cost 120 + 420 per glyph
;@   stack 12
; ---------------------------------------------------------------------
pn_tape:
        push de
        rrca
        rrca
        rrca
        and 31
        ld e,a
        ld d,0
        push hl
        pop iy
        push de
        call pn2_shown
        pop de
        pop hl
        ret z
        ld a,e
        ld e,(iy+PI_W)
        srl e
        sub e
        ld e,a                  ; E = the first glyph's index
        ld b,(iy+PI_COL)
        ld c,(iy+PI_ROW)
        ld d,(iy+PI_W)
.g:     push de
        push hl
        ld a,e
        and 31
        add a,l
        ld l,a
        jr nc,$+3
        inc h
        ld a,(hl)
        ld e,(iy+PI_INK)
        call print_glyph
        inc b
        pop hl
        pop de
        inc e
        dec d
        jr nz,.g
        ret
