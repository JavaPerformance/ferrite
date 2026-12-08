; =====================================================================
; Ferrite Game Kit 2 - vector pictures (vp_): a picture kept as drawing
; commands, drawn with the pixel module (gx_line, gx_flood): adventure
; pictures and title screens in a few hundred bytes instead of 6,912.
; Opt-in: include it after pixel.asm. The vector studio (Ferrite's
; graphics studio, U5.6) draws, previews and exports the pictures; its
; replay (vector_pic::replay) is this player's exact model.
;
;       call gx_init            ; OR mode, the whole screen as gx_view
;       ld hl,pic_castle        ; the exported bytes (gen/castle.asm)
;       call vp_draw
;
; The commands, one byte each and their operands:
;   $01-$3F n   n + 1 points (x, y): the pen to the first, lines on
;   $41-$7F n   the first point (x, y), then n steps of one byte each
;               (dx in the high nibble, dy in the low, -8..7)
;   $80 x y     gx_flood from (x, y)
;   $81 x y n   n characters in the ROM font, x a multiple of 8
;   $82 attr    the picture's colours: every attribute set to attr
;   $FF         the end
; Lines and fills go into gx_'s target in its mode; the text is ORed in;
; the attributes are always the screen's ($5800).
;
;@ module vecpic uses core pixel
;@ reserve VP_VARS 6
;   VP_VARS     the command pointer (2), the pen x, y, the steps left,
;               the text's x
; =====================================================================

vp_ptr      equ VP_VARS+0       ; the next byte
vp_x        equ VP_VARS+2       ; the pen
vp_y        equ VP_VARS+3
vp_n        equ VP_VARS+4       ; steps left in a polyline
vp_tx       equ VP_VARS+5       ; the text's next x

; ---------------------------------------------------------------------
; vp_draw: draw the picture at HL (the commands above, $FF at the end).
;@ vp_draw(HL=picture:ptr)
;@   clobbers AF BC DE HL
;@   stack 8
;@   requires pixel (gx_init called)
; ---------------------------------------------------------------------
vp_draw:
        ld (vp_ptr),hl
.next:  ld hl,(vp_ptr)
        ld a,(hl)
        inc hl
        cp $FF
        ret z
        cp $80
        jp z,.fill
        cp $81
        jp z,.text
        cp $82
        jp z,.attr
        ld c,a                  ; the op
        and $3F
        ld (vp_n),a
        ld a,(hl)
        ld (vp_x),a
        inc hl
        ld a,(hl)
        ld (vp_y),a
        inc hl
        ld (vp_ptr),hl
        bit 6,c
        jr nz,.short
.long:  ld hl,(vp_ptr)
        ld d,(hl)
        inc hl
        ld e,(hl)
        inc hl
        ld (vp_ptr),hl
        call .seg
        ld hl,vp_n
        dec (hl)
        jr nz,.long
        jp .next
.short: ld hl,(vp_ptr)
        ld c,(hl)
        inc hl
        ld (vp_ptr),hl
        ld a,c
        sra a
        sra a
        sra a
        sra a                   ; dx
        ld hl,vp_x
        add a,(hl)
        ld d,a
        ld a,c
        and $0F
        xor $08
        sub $08                 ; dy, sign extended
        inc hl
        add a,(hl)
        ld e,a
        call .seg
        ld hl,vp_n
        dec (hl)
        jr nz,.short
        jp .next
; a line from the pen to (D, E); the pen moves there
.seg:   ld hl,(vp_x)            ; L = x, H = y
        ld a,l
        ld l,h
        ld h,a                  ; H = x0, L = y0
        ld a,d
        ld (vp_x),a
        ld a,e
        ld (vp_y),a
        jp gx_line
.fill:  ld a,(hl)
        inc hl
        ld e,(hl)
        inc hl
        ld (vp_ptr),hl
        call gx_flood
        jp .next
.attr:  ld a,(hl)
        inc hl
        ld (vp_ptr),hl
        ld hl,$5800
        ld de,$5801
        ld bc,767
        ld (hl),a
        ldir
        jp .next
.text:  ld a,(hl)
        inc hl
        ld (vp_tx),a
        ld a,(hl)
        inc hl
        ld (vp_y),a
        ld a,(hl)
        inc hl
        ld (vp_n),a
        ld (vp_ptr),hl
        or a
        jp z,.next
.char:  ld hl,(vp_ptr)
        ld a,(hl)
        inc hl
        ld (vp_ptr),hl
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        ld de,$3C00             ; the ROM font: code * 8 + $3C00
        add hl,de
        ex de,hl                ; DE = the glyph
        ld a,(vp_y)
        ld c,a
        ld b,8
.row:   push bc
        push de
        ld a,(vp_tx)
        ld e,c
        call gx_addr            ; HL = the byte at (x, y)
        pop de
        ld a,(de)
        or (hl)
        ld (hl),a
        inc de
        pop bc
        inc c
        djnz .row
        ld hl,vp_tx
        ld a,(hl)
        add a,8
        ld (hl),a
        ld hl,vp_n
        dec (hl)
        jr nz,.char
        jp .next
