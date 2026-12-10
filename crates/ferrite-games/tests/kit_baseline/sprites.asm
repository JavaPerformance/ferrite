; =====================================================================
; Ferrite Game Kit - sprites: masked, pre-shifted 16x16 software sprites
; over the background map (bg.asm), with attribute colouring.
; =====================================================================
;@ module sprites uses core bg util
;@ config SPR_SLOTS 8
;@ config SPR_PAINT
;@ config SPR_STILL
;@ config SPR_INTERLEAVE
;@ reserve SPR_TAB 32*SPR_SLOTS page fast
;@ reserve SPR_OWN0 768 page contended
;@ reserve SPR_OWN1 768 page contended
;
; A sprite frame is a table of 8 words, one per x & 7, each pointing at
; a pre-shifted copy: 16 lines of 3 (mask, data) byte pairs (96 bytes),
; mask 1 = transparent: screen = (screen AND mask) OR data. A sprite with
; only 4 shifts lists each copy twice. (zx-gfx: Sprite::preshift +
; export::sprite_bytes with Layout::MASKED; ferrite-games emits them.)
;
; Slots: SPR_SLOTS (1-8) slots of 32 bytes at SPR_TAB (page aligned,
; below $C000). The game sets S_X, S_Y, S_GFX and the show flag (spr_set,
; spr_hide, or directly); colours go through spr_set/spr_paint so the
; kit knows to repaint. Bytes 16-31 (S_USER) of a slot are the game's.
;
; spr_render (once per frame) takes the sprites in order of their top
; line (old or new position), and for each:
;   * erase: the 16 background lines under the old image are redrawn from
;     the map (spr_unblit); if it left its cells (or was hidden), the cells
;     it had painted go back to ATTRBG; sprites already drawn this frame
;     near it are drawn again (their pixels may have been wiped);
;   * draw: the masked graphic at its new position; its cells are painted
;     when it moved into other cells or its colours changed:
;        attribute = (ATTRBG AND S_AND) OR S_OR   (S_AND $FF, S_OR 0: none)
; On a single screen (48K) erase and draw follow each other, top to
; bottom, so the work runs down the screen ahead of the beam (the picture
; starts 14336 T after the interrupt; a sprite can only flicker if the
; beam reaches its lines during the few thousand T-states between its
; erase and its draw). Double buffered (128K), nothing being drawn is on
; show, so all sprites are erased first and then drawn (no neighbour
; redraws needed); each screen keeps its own record of where it drew
; every sprite.
;
; Limits: 0 <= x <= 239, 0 <= y <= 176 (clamped), no clipping, height 16.
; Interrupts are off while a graphic is drawn (about 2470 T).
;
;@ struct sprite SPR_SIZE
;@   field flags:u8 @S_FLAGS
;@   field x:u8 @S_X
;@   field y:u8 @S_Y
;@   field gfx:ptr @S_GFX
;@   field and_mask:u8 @S_AND readonly by spr_paint
;@   field or_mask:u8 @S_OR readonly by spr_paint
;@   field key:u8 @S_KEY readonly by spr_render
;@   field user:u8[16] @S_USER
;@ var spr:sprite[SPR_SLOTS] at SPR_TAB
;@ const S_FLAGS
;@ const S_X
;@ const S_Y
;@ const S_GFX
;@ const S_AND
;@ const S_OR
;@ const S_KEY
;@ const S_USER
;@ const SPR_SIZE
;@ const SPR_SHOW flag
;@ const SPR_OWN_INK
;@ const SPR_OWN_ATTR
;@ const SPR_CELL
SPR_SHOW    equ 1       ; S_FLAGS: shown
SPR_OWN_INK equ $F8     ; AND mask: the sprite's ink and bright on the cell's paper
SPR_OWN_ATTR equ 0      ; AND mask: the whole attribute is the sprite's (OR)
SPR_CELL    equ $FF     ; AND mask (with OR 0): the cells keep their colours
S_FLAGS equ 0       ; bit 0 show, 1/2 drawn on screen 0/1, 3/4 repaint 0/1,
                    ; 6 unchanged this frame (spr_render's own)
S_X     equ 1
S_Y     equ 2
S_GFX   equ 3       ; word: frame table
S_AND   equ 5
S_OR    equ 6
S_KEY   equ 7       ; sort key (top line, $FF = nothing to do)
S_X0    equ 8       ; where screen 0 shows it (x, y)
S_Y0    equ 9
S_X1    equ 10      ; where screen 1 shows it
S_Y1    equ 11
S_G0    equ 12      ; word: the frame screen 0 shows (record + 4)
S_G1    equ 14      ; word: the frame screen 1 shows
S_USER  equ 16      ; 16 bytes for the game (16-31)
SPR_SIZE equ 32

spr_dbit  equ KIT_VARS+40   ; drawn bit of the draw screen (2 or 4)
spr_roff  equ KIT_VARS+41   ; S_X0 or S_X1
spr_rbit  equ KIT_VARS+42   ; repaint bit (8 or 16)
spr_tmp   equ KIT_VARS+44
spr_ndone equ KIT_VARS+43   ; slots processed this frame (in spr_order)
spr_paintf equ KIT_VARS+47
spr_order equ KIT_VARS+88   ; 8 bytes: slots (address low byte) in draw order

; ---------------------------------------------------------------------
; spr_clear: forget every slot (hidden, drawn nowhere). Use when the
; screen has been redrawn. Clobbers AF, BC, DE, HL.
;@ spr_clear()
;@   setup 60
;@   clobbers AF BC DE HL
;@   stack 2
; ---------------------------------------------------------------------
spr_clear:
        ld hl,SPR_TAB
        ld bc,SPR_SLOTS*SPR_SIZE
.c:     ld (hl),0
        inc hl
        dec bc
        ld a,b
        or c
        jr nz,.c
        ld hl,spr_order
        xor a
        ld b,SPR_SLOTS
.o:     ld (hl),a
        inc hl
        add a,SPR_SIZE
        djnz .o
        ld hl,SPR_OWN0          ; nobody has painted anything
        ld bc,768
        xor a
        call memset
        ld hl,SPR_OWN1
        ld bc,768
        xor a
        jp memset

; ---------------------------------------------------------------------
; spr_slot: A = slot -> IX. Clobbers AF.
;@ spr_slot(A=slot:u8) -> IX=slot_ptr:ptr<sprite>
;@   inline
;@   clobbers AF
;@   cost 45
;@   pure
; spr_set: A = slot, B = x, C = y, HL = frame, D = attr AND, E = attr OR:
;          show it there. Out: IX = slot. Clobbers AF.
;@ spr_set(A=slot:u8, B=x:u8, C=y:u8, HL=frame:ptr, D=and_mask:u8, E=or_mask:u8) -> IX=slot_ptr:ptr<sprite>
;@   clobbers AF
;@   cost 225..312
;@   stack 2
; spr_paint: IX = slot, D = AND, E = OR: new colours (repainted).
; Clobbers AF.
;@ spr_paint(IX=slot_ptr:ptr<sprite>, D=and_mask:u8, E=or_mask:u8)
;@   clobbers AF
;@   cost 64..151
; spr_hide: A = slot: erase it from the screen(s). Out: IX. Clobbers AF.
;@ spr_hide(A=slot:u8) -> IX=slot_ptr:ptr<sprite>
;@   clobbers AF
;@   cost 95
;@   stack 2
; ---------------------------------------------------------------------
spr_slot:
        rrca
        rrca
        rrca                    ; * 32
        ld ixl,a
        ld a,SPR_TAB/256
        ld ixh,a
        ret

spr_set:
        call spr_slot
        ld (ix+S_X),b
        ld (ix+S_Y),c
        ld (ix+S_GFX),l
        ld (ix+S_GFX+1),h
        set 0,(ix+S_FLAGS)
spr_paint:
        ld a,(ix+S_AND)
        cp d
        jr nz,.ch
        ld a,(ix+S_OR)
        cp e
        ret z
.ch:    ld (ix+S_AND),d
        ld (ix+S_OR),e
        ld a,(ix+S_FLAGS)
        or %00011000            ; repaint on both screens
        ld (ix+S_FLAGS),a
        ret

spr_hide:
        call spr_slot
        res 0,(ix+S_FLAGS)
        ret

; ---------------------------------------------------------------------
; spr_render: erase and redraw all sprites on the draw screen. Call once
; per frame between db_begin and db_end, after bg_apply (48K: as soon
; after frame_sync as possible).
;   Clobbers: AF, BC, DE, HL, IX (IY kept).
;   Cost (measured, README): about 600 T + per moving sprite ~5000 T.
;@ spr_render()
;@   frame begin 50
;@   clobbers AF BC DE HL IX
;@   stack 16
;@   requires between db_begin and db_end, after bg_apply
;@   ei
; ---------------------------------------------------------------------
spr_render:
        ld a,(draw_buf)
        or a
        ld a,2
        jr z,.s0
        ld a,4
.s0:    ld (spr_dbit),a
        add a,a
        add a,a
        ld (spr_rbit),a
        ld a,(draw_buf)
        add a,a
        add a,S_X0
        ld (spr_roff),a
        ; keys: top line of the old or new image ($FF: nothing to do)
        ld a,(spr_dbit)
        ld (.kdb+1),a
        ld a,(spr_roff)
        inc a
        ld (.kro+1),a
        ld a,(spr_rbit)
        ld (.krb+1),a
        ld hl,SPR_TAB
        ld b,SPR_SLOTS
.key:   ld e,$FF
        ld a,(hl)
        ld c,a
.kdb:   and 0
        jr nz,.old
        bit 0,c                 ; shown, not yet on this screen: paint it
        jr z,.k2
        ld a,c
.krb:   or 0
        ld (hl),a
        jr .k1
.old:   ld a,l
.kro:   add a,0
        ld l,a
        ld e,(hl)               ; old y
        and $E0
        ld l,a
.k1:    bit 0,c
        jr z,.k2
        inc l
        inc l
        ld a,(hl)               ; new y
        dec l
        dec l
        cp e
        jr nc,.k2
        ld e,a
.k2:    ld a,l
        or S_KEY
        ld l,a
        ld (hl),e
        ld a,l
        add a,SPR_SIZE-S_KEY
        ld l,a
        djnz .key
        call spr_still
        call spr_sort
        IFDEF SPR_INTERLEAVE
        ld a,(db_on)
        or a
        jr nz,.two
        ELSE
        jr .two
        ENDIF
        ; single screen: one pass, top to bottom: erase a sprite, redraw
        ; neighbours already drawn this frame whose pixels that erase
        ; touched, draw it (short erase-to-draw windows: beam racing)
        xor a
        ld (spr_ndone),a
        ld hl,spr_order
.p1:    ld a,(hl)
        ld ixl,a
        ld a,SPR_TAB/256
        ld ixh,a
        ld a,(ix+S_KEY)
        inc a
        jr z,.end
        push hl
        ld a,(spr_dbit)
        and (ix+S_FLAGS)
        jr z,.nerase
        call spr_erase
        call spr_fixup
.nerase:
        bit 0,(ix+S_FLAGS)
        call nz,spr_draw
        pop hl
        ld a,(spr_ndone)
        inc a
        ld (spr_ndone),a
        inc l
        ld a,l
        cp (spr_order+SPR_SLOTS)&255
        jr nz,.p1
.end:   ret
        ; double buffered (nothing is on show): erase all, then draw all
.two:   ld hl,spr_order
.t1:    ld a,(hl)
        ld ixl,a
        ld a,SPR_TAB/256
        ld ixh,a
        ld a,(ix+S_KEY)
        inc a
        jr z,.t1end
        ld a,(spr_dbit)
        and (ix+S_FLAGS)
        jr z,.t1n
        push hl
        call spr_erase
        pop hl
.t1n:   inc l
        ld a,l
        cp (spr_order+SPR_SLOTS)&255
        jr nz,.t1
.t1end: ld hl,spr_order
.t2:    ld a,(hl)
        ld ixl,a
        ld a,SPR_TAB/256
        ld ixh,a
        ld a,(ix+S_KEY)
        inc a
        ret z
        bit 0,(ix+S_FLAGS)
        jr z,.t2n
        push hl
        call spr_draw
        pop hl
.t2n:   inc l
        ld a,l
        cp (spr_order+SPR_SLOTS)&255
        jr nz,.t2
        ret

; spr_still (only if the game defines SPR_STILL: it pays off when many
; sprites stand still): sprites this screen already shows at the same
; place with the same frame, not to be repainted, and with no changing sprite
; within 24 pixels of them (old or new position), are left alone this
; frame (key $FF). About 120 T per sprite + 55 T per (unchanged sprite,
; changing position) pair. Clobbers AF, BC, DE, HL, IX.
;@ spr_still()
;@   internal
;@   clobbers AF BC DE HL IX
;@   stack 4
spr_pts   equ KIT_VARS+200  ; 12 x (x, y): positions of changing sprites
spr_npts  equ KIT_VARS+48
spr_still:
        IFNDEF SPR_STILL
        ret                     ; off unless the game defines SPR_STILL
        ENDIF
        ld ix,SPR_TAB
        ld b,SPR_SLOTS
        ld c,0                  ; unchanged candidates
        xor a
        ld (spr_npts),a
.c:     res 6,(ix+S_FLAGS)
        ld a,(ix+S_KEY)
        inc a
        jp z,.cn                ; idle
        push bc
        ld a,(spr_dbit)
        and (ix+S_FLAGS)
        jr z,.mover             ; not on this screen yet
        call spr_old            ; HL = record, B, C = where it is
        ld a,(ix+S_FLAGS)
        rrca
        jr nc,.mold             ; hidden: its old place changes
        ld a,(spr_rbit)
        and (ix+S_FLAGS)
        jr nz,.mold
        ld a,(ix+S_X)
        cp b
        jr nz,.mold
        ld a,(ix+S_Y)
        cp c
        jr nz,.mold
        ld a,l
        add a,4
        ld l,a
        ld a,(ix+S_GFX)
        cp (hl)
        jr nz,.mold
        inc l
        ld a,(ix+S_GFX+1)
        cp (hl)
        jr nz,.mold
        pop bc
        set 6,(ix+S_FLAGS)      ; unchanged
        inc c
        jr .cn
.mold:  call .point             ; old position (B, C)
.mover: bit 0,(ix+S_FLAGS)
        jr z,.mdone
        ld b,(ix+S_X)
        ld c,(ix+S_Y)
        call .point             ; new position
.mdone: pop bc
.cn:    ld de,SPR_SIZE
        add ix,de
        dec b
        jp nz,.c
        ld a,c
        or a
        ret z
        ; each unchanged sprite against the changing positions
        ld ix,SPR_TAB
        ld b,SPR_SLOTS
.s:     bit 6,(ix+S_FLAGS)
        jr z,.sn
        push bc
        ld b,(ix+S_X)
        ld c,(ix+S_Y)
        ld a,(spr_npts)
        or a
        jr z,.still
        ld e,a
        ld hl,spr_pts
.p:     ld a,(hl)
        inc l
        sub b
        jr nc,.p1
        neg
.p1:    cp 24
        jr nc,.pn
        ld a,(hl)
        sub c
        jr nc,.p2
        neg
.p2:    cp 24
        jr c,.move              ; too close: draw it as usual
.pn:    inc l
        dec e
        jr nz,.p
.still: ld (ix+S_KEY),$FF       ; left alone this frame
        jr .sp
.move:  res 6,(ix+S_FLAGS)
.sp:    pop bc
.sn:    ld de,SPR_SIZE
        add ix,de
        djnz .s
        ret
; .point: add (B, C) to spr_pts. Keeps BC.
.point: ld a,(spr_npts)
        cp 12
        ret nc
        inc a
        ld (spr_npts),a
        dec a
        add a,a
        add a,spr_pts&255
        ld l,a
        ld h,spr_pts/256
        ld (hl),b
        inc l
        ld (hl),c
        ret

; spr_sort: insertion sort of spr_order by S_KEY (nearly sorted from the
; last frame, so close to one pass). Clobbers AF, BC, DE, HL.
;@ spr_sort()
;@   internal
;@   clobbers AF BC DE HL
;@   stack 4
spr_sort:
        assert SPR_SLOTS >= 2 && SPR_SLOTS <= 8
        ; already in order? (the usual case)
        ld de,spr_order
        ld b,SPR_SLOTS-1
        ld h,SPR_TAB/256
        ld a,(de)
        or S_KEY
        ld l,a
        ld c,(hl)               ; previous key
.chk:   inc e
        ld a,(de)
        or S_KEY
        ld l,a
        ld a,(hl)
        cp c
        jr c,.sort
        ld c,a
        djnz .chk
        ret
.sort:  ld de,spr_order+1
        ld b,SPR_SLOTS-1
.i:     push bc
        ld a,(de)
        ld c,a                  ; slot to insert
        or S_KEY
        ld l,a
        ld h,SPR_TAB/256
        ld a,(hl)
        ld (spr_tmp),a          ; its key
        ld h,d
        ld l,e
.j:     ld a,l
        cp spr_order&255
        jr z,.put
        dec l
        ld a,(hl)
        or S_KEY
        push hl
        ld l,a
        ld h,SPR_TAB/256
        ld b,(hl)               ; key of the one before
        pop hl
        ld a,(spr_tmp)
        cp b
        jr nc,.stop             ; key >= previous: place it after
        ld a,(hl)
        inc l
        ld (hl),a
        dec l
        jr .j
.stop:  inc l
.put:   ld (hl),c
        inc e
        pop bc
        djnz .i
        ret

; spr_old: HL = the draw screen's record of slot IX, B = x, C = y.
; Clobbers AF.
;@ spr_old(IX=slot_ptr:ptr<sprite>) -> HL=record:ptr, BC=xy:u16
;@   internal
;@   inline
;@   clobbers AF
;@   cost 69
spr_old:
        ld a,(spr_roff)
        add a,ixl
        ld l,a
        ld a,ixh
        ld h,a
        ld b,(hl)
        inc l
        ld c,(hl)
        dec l
        ret

; spr_erase: erase slot IX from the draw screen (pass 1).
; Clobbers AF, BC, DE, HL.
;@ spr_erase(IX=slot_ptr:ptr<sprite>)
;@   internal
;@   clobbers AF BC DE HL
;@   stack 12
spr_erase:
        call spr_old
        push bc
        call spr_unblit
        pop bc
        ld a,(ix+S_FLAGS)
        rrca
        jr c,.shown
        ld a,(spr_dbit)         ; hidden: no longer drawn here
        cpl
        and (ix+S_FLAGS)
        ld (ix+S_FLAGS),a
        jr .attr
.shown: ; still in the same cells?
        ld a,(ix+S_X)
        xor b
        and $F8
        jr nz,.moved
        ld a,(ix+S_Y)
        xor c
        and $F8
        ret z
.moved: ld a,(spr_rbit)         ; repaint it at its new cells
        or (ix+S_FLAGS)
        ld (ix+S_FLAGS),a
        ld a,(ix+S_AND)         ; a sprite that never paints owns no cells
        inc a
        jr nz,.attr
        ld a,(ix+S_OR)
        or a
        ret z
.attr:  call spr_rect
        jp spr_unpaint

; spr_fixup: slot IX was just erased at its recorded position: sprites
; drawn earlier this frame whose pixels that erase may have touched
; (within 24 pixels across and 16 down) are drawn again (pixels only:
; their colours are untouched). Keeps IX. Clobbers AF, BC, DE, HL.
;@ spr_fixup(IX=slot_ptr:ptr<sprite>)
;@   internal
;@   clobbers AF BC DE HL
;@   stack 8
;@   ei
spr_fixup:
        ld a,(spr_ndone)
        or a
        ret z
        ld (.cnt+1),a
        call spr_old            ; B, C = where IX was
        push ix
        ld hl,spr_order
.j:     ld a,(hl)
        ld ixl,a
        push hl
        ld a,(spr_dbit)
        and (ix+S_FLAGS)
        jr z,.n
        push bc
        call spr_old            ; where j is drawn (this frame)
        ld d,b
        ld e,c
        pop bc
        ld a,d
        sub b
        jr nc,.x
        neg
.x:     cp 24
        jr nc,.n
        ld a,e
        sub c
        jr nc,.y
        neg
.y:     cp 16
        jr nc,.n
        push bc
        ld b,d
        ld c,e
        ld l,(ix+S_GFX)
        ld h,(ix+S_GFX+1)
        call spr_blit
        pop bc
.n:     pop hl
        inc l
.cnt:   ld a,0
        dec a
        ld (.cnt+1),a
        jr nz,.j
        pop ix
        ret

; spr_draw: draw slot IX on the draw screen (pass 2).
; Clobbers AF, BC, DE, HL.
;@ spr_draw(IX=slot_ptr:ptr<sprite>)
;@   internal
;@   clobbers AF BC DE HL
;@   stack 6
;@   ei
spr_draw:
        ld a,(ix+S_FLAGS)
        ld c,a
        ld a,(spr_rbit)
        and c
        ld (spr_paintf),a       ; paint?
        cpl
        and c
        ld c,a
        ld a,(spr_dbit)
        or c
        ld (ix+S_FLAGS),a       ; drawn here, repaint flag cleared
        call spr_old
        ld b,(ix+S_X)
        ld c,(ix+S_Y)
        ld (hl),b               ; record the new position and frame
        inc l
        ld (hl),c
        inc l
        inc l
        inc l
        ld a,(ix+S_GFX)
        ld (hl),a
        inc l
        ld a,(ix+S_GFX+1)
        ld (hl),a
        push bc
        ld l,(ix+S_GFX)
        ld h,(ix+S_GFX+1)
        call spr_blit
        pop bc
        call spr_rect
        ld a,(spr_paintf)
        or a
        jp nz,spr_colour
        ret

; spr_rect: B = x, C = y -> B = column, C = row, D = columns, E = rows
; of the cells a sprite colours: always 3x3 from the cell holding its
; top-left pixel (cut at the bottom of the screen), so its colours move
; only when it enters a new cell column or row. Clobbers AF.
;@ spr_rect(B=x:u8, C=y:u8) -> B=col:u8, C=row:u8, D=cols:u8, E=rows:u8
;@   clobbers AF
;@   cost 86..105
;@   pure
spr_rect:
        ld a,b
        rrca
        rrca
        rrca
        and $1F
        ld b,a
        ld d,3
        ld a,c
        rrca
        rrca
        rrca
        and $1F
        ld c,a
        ld e,3
        cp 22
        ret c
        ld a,24
        sub c
        ld e,a
        ret

; ---------------------------------------------------------------------
; spr_unblit: redraw the background pixels under a 16x16 sprite drawn at
; B = x, C = y, from TILEMAP: only the 16 lines it covered, entering the
; unrolled copies of bg.asm part way for the first and last cell rows.
; Clobbers: AF, BC, DE, L.  1667 T at x, y multiples of 8 (2 columns,
; 2 cell rows), 2719 T with 3 and 3; blank cells 1307 / 2173 T.
;@ spr_unblit(B=x:u8, C=y:u8)
;@   internal
;@   clobbers AF BC DE L
;@   stack 8
; ---------------------------------------------------------------------
spr_unblit:
        ld a,b
        and 7
        ld a,2
        jr z,.w2
        inc a
.w2:    ld (.cnt+1),a
        ld a,c
        and $38
        add a,a
        add a,a
        ld l,a
        ld a,b
        rrca
        rrca
        rrca
        and $1F
        or l
        ld l,a                  ; (row % 8) * 32 + column
        ld a,c
        rlca
        rlca
        and 3
        ld b,a                  ; third
        ld a,c
        and 7
        ld c,a                  ; first line in the first row
        call .fwd               ; lines k..7
        call .down
        ld a,c
        or a
        jr z,.fwd               ; aligned: the second row whole, done
        xor a
        call .fwd               ; middle row whole
        call .down
        ld a,c
        dec a                   ; last row: lines k-1..0
        ; backward copy from line A
        push bc
        push hl
        ld e,a
        add a,GLYPHS/256
        ld (.gd+1),a
        ld a,7
        sub e
        ld d,a                  ; blocks to skip
        add a,a
        add a,a
        add a,bwd_copy&255
        ld (.cp+1),a
        ld a,d
        add a,a
        add a,bwd_zero&255
        ld (.zp+1),a
        jr .cells
; forward copy from line A to 7
.fwd:   push bc
        push hl
        ld e,a
        add a,GLYPHS/256
        ld (.gd+1),a
        ld a,e
        add a,a
        add a,a
        add a,fwd_copy&255
        ld (.cp+1),a
        ld a,e
        add a,a
        add a,fwd_zero&255
        ld (.zp+1),a
.cells: ld a,b
        add a,TILEMAP/256
        ld (.tm+1),a
        ld a,b
        rlca
        rlca
        rlca
        or e
        ld d,a
        ld a,(scr_hi)
        or d
        ld (.sh+1),a
.cnt:   ld b,0
.cell:
.tm:    ld h,0
        ld a,(hl)
.sh:    ld h,0
        or a
        jr z,.z
        ld e,a
.gd:    ld d,0
.cp:    call fwd_copy           ; low byte patched (all copies share a page)
        inc l
        djnz .cell
        pop hl
        pop bc
        ret
.z:
.zp:    call fwd_zero
        inc l
        djnz .cell
        pop hl
        pop bc
        ret
; next cell row: L + 32, carrying into the third
.down:  ld a,l
        add a,32
        ld l,a
        ret nc
        inc b
        ret

; ---------------------------------------------------------------------
; Owner maps: SPR_OWN0 / SPR_OWN1 (page aligned, 768 bytes each, below
; $C000) record, per screen, which sprite painted each cell (slot address
; low byte + 1, 0 = none), so background changes (bg_apply) and effects
; can give a covered cell its sprite's colours instead of wiping them.
;
; spr_colour: paint cells B, C, D x E for slot IX:
; (ATTRBG AND S_AND) OR S_OR on the draw screen. Keeps B, D.
; Clobbers AF, C, E, HL.
; If the game defines SPR_PAINT (a page-aligned table: one byte per
; glyph, 0 = keep the cell's own colours), cells whose TILEMAP glyph is
; not paintable (walls, scenery) keep ATTRBG: the sprite takes their
; colour instead of recolouring them. Without SPR_PAINT: 175 T + 219 T
; per row + 76 T per cell (3x3: 1516 T).
;@ spr_colour(IX=slot_ptr:ptr<sprite>, B=col:u8, C=row:u8, D=cols:u8, E=rows:u8)
;@   clobbers AF C E HL
;@   stack 6
; ---------------------------------------------------------------------
spr_colour:
        ld a,(ix+S_OR)
        ld (.or+1),a
        ld a,(ix+S_AND)
        ld (.and+1),a
        inc a
        jr nz,.go
        ld a,(ix+S_OR)
        or a
        ret z                   ; AND $FF, OR 0: leave the colours alone
.go:    ld a,ixl
        inc a
        ld (.me+1),a
        call spr_ownpage
        ld (.ow+1),a
.row:   call .row1
        inc c
        dec e
        jr nz,.row
        ret
.row1:  ld a,c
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
        IFDEF SPR_PAINT
        sub ATTRBG/256-TILEMAP/256
        ld (.tm+1),a
        ENDIF
        ld a,(scr_hi)
        or $18
        add a,h
        ld (.at+1),a
        ld a,h
.ow:    add a,0
        ld (.on+1),a
        push bc
        push de
        ld b,d
.cell:
.ab:    ld h,0
        IFDEF SPR_PAINT
        ld c,(hl)
.tm:    ld h,0
        ld e,(hl)
        ld d,SPR_PAINT/256
        ld a,(de)
        or a
        ld a,c
        jr z,.keep
        ELSE
        ld a,(hl)
        ENDIF
.and:   and 0
.or:    or 0
.on:    ld h,0
.me:    ld (hl),0               ; this cell is ours
.at:    ld h,0
        ld (hl),a
.next:  inc l
        djnz .cell
        pop de
        pop bc
        ret
        IFDEF SPR_PAINT
.keep:  ld h,a
        ld a,(.on+1)
        ld e,a
        ld a,h
        ld h,e
        ld (hl),0               ; scenery: nobody's
        jr .at
        ENDIF

; spr_ownpage: A = the draw screen's owner map page. Clobbers F.
;@ spr_ownpage() -> A=page:u8
;@   internal
;@   clobbers F
;@   cost 35..46
spr_ownpage:
        ld a,(draw_buf)
        or a
        ld a,SPR_OWN0/256
        ret z
        ld a,SPR_OWN1/256
        ret

; spr_unpaint: slot IX leaves cells B, C, D x E: those it still owns go
; back to ATTRBG on the draw screen (cells another sprite painted since
; keep that sprite's colours). Keeps B, D. Clobbers AF, C, E, HL.
;@ spr_unpaint(IX=slot_ptr:ptr<sprite>, B=col:u8, C=row:u8, D=cols:u8, E=rows:u8)
;@   internal
;@   clobbers AF C E HL
;@   stack 4
spr_unpaint:
        ld a,ixl
        inc a
        ld (.me+1),a
        call spr_ownpage
        ld (.ow+1),a
.row:   call .row1
        inc c
        dec e
        jr nz,.row
        ret
.row1:  ld a,c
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
        ld a,h
.ow:    add a,0
        ld (.on+1),a
        push bc
        ld b,d
.cell:
.on:    ld h,0
        ld a,(hl)
.me:    cp 0
        jr nz,.skip             ; not ours (any more)
        ld (hl),0
.ab:    ld h,0
        ld a,(hl)
.at:    ld h,0
        ld (hl),a
.skip:  inc l
        djnz .cell
        pop bc
        ret

; spr_cell_attr: A = the attribute cell (third D, low byte E) should show
; on the draw screen: ATTRBG, or the colours of the sprite painted there.
; Keeps BC, DE. Clobbers F, HL.
;@ spr_cell_attr(D=third:u8, E=low:u8) -> A=colour:u8
;@   internal
;@   clobbers F HL
;@   cost 140..189
;@   stack 4
spr_cell_attr:
        ld a,d
        add a,ATTRBG/256
        ld h,a
        ld l,e
        ld a,(hl)
        push af
        call spr_ownpage
        add a,d
        ld h,a
        ld a,(hl)
        or a
        jr z,.bg
        and $E0
        add a,S_AND
        ld l,a
        ld h,SPR_TAB/256
        pop af
        and (hl)
        inc l
        or (hl)
        ret
.bg:    pop af
        ret

; ---------------------------------------------------------------------
; spr_blit: draw a masked pre-shifted 16x16 graphic.
;   In:  B = x (0-239), C = y (0-176), HL = frame table (8 words)
;   Clobbers: AF, BC, DE, HL. Interrupts are enabled on return.
;   Cost: 2666-2688 T (by the character-row crossings), uncontended.
;@ spr_blit(B=x:u8, C=y:u8, HL=frame:ptr)
;@   internal
;@   clobbers AF B DE HL
;@   cost 2666..2688
;@   ei
;@   requires x 0-239, y 0-176
; ---------------------------------------------------------------------
spr_blit:
        ld a,b
        and 7
        add a,a
        add a,l
        ld l,a
        jr nc,.t
        inc h
.t:     ld e,(hl)
        inc hl
        ld d,(hl)               ; DE = the copy for this shift
        ld a,c
        and 7
        ld h,a
        ld a,c
        rra
        rra
        rra
        and $18
        or h
        ld h,a
        ld a,(scr_hi)
        or h
        ld h,a
        ld a,c
        rla
        rla
        and $E0
        ld l,a
        ld a,b
        rrca
        rrca
        rrca
        and $1F
        or l
        ld l,a
        ld (.sp+1),sp
        di
        ex de,hl
        ld sp,hl
        ex de,hl
        ld b,16
.line:  pop de
        ld a,(hl)
        and e
        or d
        ld (hl),a
        inc l
        pop de
        ld a,(hl)
        and e
        or d
        ld (hl),a
        inc l
        pop de
        ld a,(hl)
        and e
        or d
        ld (hl),a
        dec l
        dec l
        inc h
        ld a,h
        and 7
        jr z,.cross
        djnz .line
        jr .done
.cross: ld a,l
        add a,32
        ld l,a
        jr c,.third
        ld a,h
        sub 8
        ld h,a
.third: djnz .line
.done:
.sp:    ld sp,0
        ei
        ret
