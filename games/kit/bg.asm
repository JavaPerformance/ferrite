; =====================================================================
; Ferrite Game Kit - background: a 32x24 map of glyphs (tiles), the
; background attributes, a change queue that keeps both screens of a
; double buffer up to date, and the cell restore used to erase sprites.
; =====================================================================
;@ module bg uses core screen sprites
;@ reserve TILEMAP 768 page fast
;@ reserve ATTRBG 768 page fast
;@ reserve BGQ 512 page fast
;@ var bg_map:u8[24][32] at TILEMAP
;@ var bg_attr:u8[24][32] at ATTRBG
;
; Configuration (all page aligned, 768 bytes each, below $C000):
;   TILEMAP    glyph per cell, row by row (index = row*32 + column)
;   ATTRBG     attribute per cell without sprites
;   BGQ        512 bytes: two lists of 128 queued cells
;   SPR_OWN0/1 768 bytes each (see sprites.asm): who painted each cell
;
; The map's cell index has the same low byte as the attribute address:
; for row r, column c the index is (r/8)*256 + ((r%8)*32 + c), and the
; attribute is at $5800 + the index. So one L serves the screen, the map
; and ATTRBG; only H differs.
;
; Changing the background: write the map / attribute with bg_set_glyph /
; bg_set_attr (or write TILEMAP/ATTRBG yourself and call bg_queue). The
; change reaches the screen at the next bg_apply (each screen of a double
; buffer gets it once). Variables at KIT_VARS+32..39:
bgq_cur     equ KIT_VARS+32     ; word: list being filled
bgq_n       equ KIT_VARS+34     ; byte: entries in it
bgq_prev    equ KIT_VARS+35     ; word: list applied last frame
bgq_pn      equ KIT_VARS+37     ; byte: entries in it
bgq_full    equ KIT_VARS+38     ; 1 = a list overflowed: refresh all attributes
BGQ_MAX     equ 128

; bg_init: empty queues. Clobbers AF, HL.
;@ bg_init()
;@   setup 50
;@   clobbers AF HL
bg_init:
        ld hl,BGQ
        ld (bgq_cur),hl
        inc h
        ld (bgq_prev),hl
        xor a
        ld (bgq_n),a
        ld (bgq_pn),a
        ld (bgq_full),a
        ret

; ---------------------------------------------------------------------
; bg_index: HL = index of cell B = column, C = row (H = row/8, L as the
; attribute address). Clobbers AF.  (60 T)
;@ bg_index(B=col:u8, C=row:u8) -> HL=index:u16
;@   inline
;@   clobbers AF
;@   cost 60
;@   pure
; ---------------------------------------------------------------------
bg_index:
        ld a,c
        rrca
        rrca
        rrca
        ld l,a
        and 3
        ld h,a
        ld a,l
        and $E0
        or b
        ld l,a
        ret

; ---------------------------------------------------------------------
; bg_set_glyph: A = glyph for cell B = column, C = row: map + queue (the
; glyph and its attribute are redrawn). Clobbers AF, HL.
;@ bg_set_glyph(A=glyph:u8, B=col:u8, C=row:u8)
;@   clobbers AF HL
;@   cost 245..283
;@   stack 4
; bg_set_attr:  A = attribute for cell B, C: ATTRBG + queue (nothing if
; unchanged). Clobbers AF, HL.
;@ bg_set_attr(A=colour:u8, B=col:u8, C=row:u8)
;@   clobbers AF HL
;@   cost 131..276
;@   stack 4
; bg_queue:     queue cell index HL (bit 7 of H set = redraw the glyph).
; Clobbers AF.
;@ bg_queue(HL=index:u16)
;@   clobbers AF
;@   cost 91..129
;@   stack 2
; ---------------------------------------------------------------------
bg_set_glyph:
        push af
        call bg_index
        ld a,h
        add a,TILEMAP/256
        ld h,a
        pop af
        ld (hl),a
        ld a,h
        sub TILEMAP/256
        or $80
        ld h,a
        jr bg_queue

bg_set_attr:
        push af
        call bg_index
        ld a,h
        add a,ATTRBG/256
        ld h,a
        pop af
        cp (hl)
        ret z                   ; unchanged
        ld (hl),a
        ld a,h
        sub ATTRBG/256
        ld h,a
bg_queue:
        push de
        ex de,hl
        ld a,(bgq_n)
        cp BGQ_MAX
        jr nc,.full
        inc a
        ld (bgq_n),a
        dec a
        add a,a
        ld hl,(bgq_cur)
        ld l,a
        ld (hl),e
        inc l
        ld (hl),d
        ex de,hl
        pop de
        ret
.full:  ld a,2
        ld (bgq_full),a
        ex de,hl
        pop de
        ret

; ---------------------------------------------------------------------
; bg_apply: draw the queued cells on the draw screen. With double
; buffering both the current and the previous frame's lists are drawn
; (the previous one already reached the other screen), then the lists
; rotate. Single buffer: the current list is drawn and emptied.
; Cost: 159 T with nothing queued (double buffered 300 T); a list with
; entries adds 100 T, 139 T per attribute (228 T under a sprite) and
; 548 T per glyph + attribute.
; Clobbers: AF, AF', BC, DE, HL.
;@ bg_apply()
;@   frame begin 40
;@   clobbers AF AF' BC DE HL
;@   stack 14
; ---------------------------------------------------------------------
bg_apply:
        ld a,(bgq_full)
        or a
        jr z,.lists
        dec a                   ; 2: this screen now, the other next frame
        ld (bgq_full),a
        call bg_refresh_attrs
.lists: ld a,(db_on)
        or a
        jr z,.single
        ld a,(bgq_pn)
        ld hl,(bgq_prev)
        call bg_draw_list
        ld a,(bgq_n)
        ld hl,(bgq_cur)
        call bg_draw_list
        ; rotate: prev <- cur, cur <- old prev (emptied)
        ld hl,(bgq_cur)
        ld de,(bgq_prev)
        ld (bgq_prev),hl
        ld (bgq_cur),de
        ld a,(bgq_n)
        ld (bgq_pn),a
        xor a
        ld (bgq_n),a
        ret
.single:
        IFNDEF SPR_EXT
        IFDEF SPR_CELLS
        IFDEF SPR_BACKDROP
        ld a,(machine)
        or a
        jr nz,.normal
        ENDIF
        xor a
        ld (bgq_full),a
        ret                     ; spr_render composes the queued cells
        ENDIF
        ENDIF
.normal:
        ld a,(bgq_n)
        ld hl,(bgq_cur)
        call bg_draw_list
        xor a
        ld (bgq_n),a
        ld (bgq_full),a
        ret

; bg_draw_list: A = entries, HL = list. Draws each queued cell; a cell
; painted by a sprite gets that sprite's colours (owner map, sprites.asm).
; 115 T plus 139 T per attribute (228 T under a sprite) and 548 T per
; glyph + attribute.
;@ bg_draw_list(A=count:u8, HL=list:ptr)
;@   internal
;@   clobbers AF AF' BC DE L
;@   stack 12
bg_draw_list:
        or a
        ret z
        ld b,a
        ld a,(draw_buf)
        or a
        ld a,SPR_OWN0/256-ATTRBG/256
        jr z,.o0
        ld a,SPR_OWN1/256-ATTRBG/256
.o0:    ld (.own+1),a           ; ATTRBG page -> owner page
        ld c,a
        ld a,(scr_hi)
        or $18
        sub ATTRBG/256
        sub c
        ld (.k+1),a             ; owner page -> screen attribute page
.ent:   ld e,(hl)
        inc l
        ld a,(hl)
        inc l
        bit 7,a
        jr nz,.glyph
.attr:  add a,ATTRBG/256
        ld d,a
        ld a,(de)               ; background attribute
        ex af,af'
        ld a,d
.own:   add a,0
        ld d,a
        ld a,(de)               ; owner (sprite slot | 1) or 0
        or a
        jr nz,.spr
        ex af,af'
.put:   ex af,af'
        ld a,d
.k:     add a,0                 ; (owner page - ATTRBG page folded in below)
        ld d,a
        ex af,af'
        ld (de),a
        djnz .ent
        ret
.spr:   ; under a sprite: (attribute AND S_AND) OR S_OR
        push hl
        and $E0
        ld l,a
        ld h,SPR_TAB/256
        ld a,l
        add a,S_AND
        ld l,a
        ex af,af'
        and (hl)
        inc l
        or (hl)
        pop hl
        jr .put
.glyph: and 3
        push hl
        push bc
        push de
        ld h,a
        ld l,e
        push af
        call bg_draw_cell
        pop af
        pop de
        pop bc
        pop hl
        jr .attr

; bg_draw_cell: redraw the glyph of cell index HL (H = 0-2). Keeps HL.
; Clobbers AF, DE.
;@ bg_draw_cell(HL=index:u16)
;@   internal
;@   clobbers AF DE
;@   cost 276
;@   stack 2
bg_draw_cell:
        push hl
        ld a,h
        add a,TILEMAP/256
        ld h,a
        ld e,(hl)
        ld d,GLYPHS/256
        ld a,h
        sub TILEMAP/256         ; row/8
        rlca
        rlca
        rlca                    ; (row/8)*8 = row & $18
        ld h,a
        ld a,(scr_hi)
        or h
        ld h,a
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        pop hl
        ret

; bg_refresh_attrs: copy all of ATTRBG to the draw screen's attributes
; (after a queue overflow). About 16000 T.
;@ bg_refresh_attrs()
;@   clobbers AF BC DE HL
;@   cost 16184
bg_refresh_attrs:
        ld a,(scr_hi)
        or $18
        ld d,a
        ld e,0
        ld hl,ATTRBG
        ld bc,768
        ldir
        ret

; ---------------------------------------------------------------------
; bg_draw_rows: draw map rows C .. C+E-1 (glyphs and ATTRBG) on the
; draw screen. About 325 T per cell (blank glyphs 235 T), uncontended:
; a full 32x22 map 165-230 kT, 2.4-3.3 frames.
; Clobbers AF, BC, DE, HL.
;@ bg_draw_rows(C=row:u8, E=rows:u8)
;@   clobbers AF BC DE HL
;@   stack 8
; ---------------------------------------------------------------------
bg_draw_rows:
        ld b,0
        ld d,32
; bg_restore: redraw a rectangle of cells (glyphs and attributes).
;   In:  B = first column, C = first row, D = columns, E = rows
;   Keeps B, D. Clobbers: AF, C, E, HL.
;@ bg_restore(B=col:u8, C=row:u8, D=cols:u8, E=rows:u8)
;@   clobbers AF C E HL
;@   stack 8
bg_restore:
        push bc
        push de
        call attr_restore
        pop de
        pop bc
        ld a,c
        rlca
        rlca
        rlca
        ld c,a                  ; pixel line of the first row
        ld a,e
        rlca
        rlca
        rlca
        ld e,a                  ; lines
        jr bg_lines

; ---------------------------------------------------------------------
; bg_restore_px: redraw the background pixels (not attributes) under a
; 16-line sprite: lines C .. C+15 of columns B .. B+D-1 (B = column, C =
; pixel line). Only those 16 lines are copied: the first and last cell
; rows are entered part way through unrolled copy code.
;   Keeps B, D. Clobbers: AF, C, E, HL.
;   Cost: 22 T per line per column (blank glyphs 11 T), about 90 T per
;   cell and 435 T per cell row: 3 columns of 16 lines 2483 T over 2
;   cell rows, 3180 T over 3 (blank glyphs 1919 / 2598 T).
;@ bg_restore_px(B=col:u8, C=y:u8, D=cols:u8)
;@   clobbers AF C E HL
;@   stack 8
; ---------------------------------------------------------------------
bg_restore_px:
        ld e,16
; bg_lines: E lines from pixel line C (1-255 lines, staying on screen).
;@ bg_lines(B=col:u8, C=y:u8, D=cols:u8, E=lines:u8)
;@   clobbers AF C E HL
;@   stack 8
;@   requires E = 1-255 lines, all on the screen
;@ patch bg_lines.cc -> fwd_copy bwd_copy
;@ patch bg_lines.cz -> fwd_zero bwd_zero
bg_lines:
.row:   ld a,c
        and 7                   ; first line in this cell row
        ld h,a
        add a,e
        cp 9
        jr c,.last              ; the range ends in this cell row
        ; lines h..7 forward
        ld a,8
        sub h
        push af                 ; lines done in this row
        ld a,h
        add a,a
        add a,a
        add a,fwd_copy&255
        ld (.cc+1),a
        ld a,fwd_copy/256
        adc a,0
        ld (.cc+2),a
        ld a,h
        add a,a
        add a,fwd_zero&255
        ld (.cz+1),a
        ld a,fwd_zero/256
        adc a,0
        ld (.cz+2),a
        jr .setup
.last:  ; lines h .. h+e-1, the last row: backward from line h+e-1
        ld a,h
        add a,e
        dec a                   ; last line (0-7)
        ld h,a
        ld a,e
        push af
        ld a,7
        sub h                   ; blocks to skip
        add a,a
        add a,a
        add a,bwd_copy&255
        ld (.cc+1),a
        ld a,bwd_copy/256
        adc a,0
        ld (.cc+2),a
        ld a,7
        sub h
        add a,a
        add a,bwd_zero&255
        ld (.cz+1),a
        ld a,bwd_zero/256
        adc a,0
        ld (.cz+2),a
.setup: ; H = first line to copy (0-7) within the row; patch D and H
        ld a,h
        add a,GLYPHS/256
        ld (.gd+1),a
        ld a,c
        and $F8                 ; cell row's first line
        and $C0
        rrca
        rrca
        rrca                    ; third * 8
        or h
        ld h,a
        ld a,(scr_hi)
        or h
        ld (.px+1),a
        ld a,c
        rrca
        rrca
        rrca
        ld l,a                  ; row: bits 0-4 = cell row
        and 3*8
        rrca
        rrca
        rrca                    ; row / 8
        add a,TILEMAP/256
        ld (.tm+1),a
        ld a,l
        rrca
        rrca
        rrca
        and $E0
        or b
        ld l,a                  ; L = (row % 8) * 32 + column
        push bc
        push de
        ld b,d
.cell:
.tm:    ld h,0
        ld a,(hl)
.px:    ld h,0
        or a
        jr z,.zero
        ld e,a
.gd:    ld d,0
.cc:    call 0
        inc l
        djnz .cell
        jr .rowend
.zero:
.cz:    call 0
        inc l
        djnz .cell
.rowend:
        pop de
        pop bc
        pop af                  ; lines done
        ld h,a
        add a,c
        ld c,a                  ; next pixel line
        ld a,e
        sub h
        ld e,a
        jp nz,.row
        ret

; Unrolled line copies: enter at line n's block. fwd_* copy lines n..7
; (DE = glyph line n, HL = screen line n), bwd_* lines n..0. The four
; share one 256-byte page (spr_unblit patches only the low byte).
; The contracts hold for every entry (fwd_copy + 4n, fwd_zero + 2n).
;@ fwd_copy(DE=glyph:ptr, HL=which:ptr)
;@   internal
;@   clobbers AF D H
;@   cost 24..178
;@ fwd_zero(A=fill:u8, HL=which:ptr)
;@   internal
;@   clobbers F H
;@   cost 17..94
;@ bwd_copy(DE=glyph:ptr, HL=which:ptr)
;@   internal
;@   clobbers AF D H
;@   cost 24..178
;@ bwd_zero(A=fill:u8, HL=which:ptr)
;@   internal
;@   clobbers F H
;@   cost 17..94
        align 128
fwd_copy:
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        ret
fwd_zero:                       ; A = 0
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
        ret
bwd_copy:
        ld a,(de)
        ld (hl),a
        dec d
        dec h
        ld a,(de)
        ld (hl),a
        dec d
        dec h
        ld a,(de)
        ld (hl),a
        dec d
        dec h
        ld a,(de)
        ld (hl),a
        dec d
        dec h
        ld a,(de)
        ld (hl),a
        dec d
        dec h
        ld a,(de)
        ld (hl),a
        dec d
        dec h
        ld a,(de)
        ld (hl),a
        dec d
        dec h
        ld a,(de)
        ld (hl),a
        ret
bwd_zero:
        ld (hl),a
        dec h
        ld (hl),a
        dec h
        ld (hl),a
        dec h
        ld (hl),a
        dec h
        ld (hl),a
        dec h
        ld (hl),a
        dec h
        ld (hl),a
        dec h
        ld (hl),a
        ret
        assert fwd_copy/256 == bwd_zero/256

; ---------------------------------------------------------------------
; attr_restore: copy ATTRBG to the draw screen for cells B, C, D x E.
; Keeps B, D. Clobbers AF, C, E, HL.  (45 T per cell + 147 T per row,
; + 5: 851 T for 3x3)
;@ attr_restore(B=col:u8, C=row:u8, D=cols:u8, E=rows:u8)
;@   clobbers AF C E HL
;@   stack 2
; ---------------------------------------------------------------------
attr_restore:
.row:   ld a,c
        rrca
        rrca
        rrca
        ld h,a
        and $E0
        or b
        ld l,a
        ld a,h
        and 3
        ld h,a
        add a,ATTRBG/256
        ld (.ab+1),a
        ld a,(scr_hi)
        or $18
        add a,h
        ld (.at+1),a
        push bc
        ld b,d
.cell:
.ab:    ld h,0
        ld a,(hl)
.at:    ld h,0
        ld (hl),a
        inc l
        djnz .cell
        pop bc
        inc c
        dec e
        jr nz,.row
        ret
