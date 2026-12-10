; =====================================================================
; Ferrite Game Kit - sprites: masked, pre-shifted 16x16 software sprites
; over the background map (bg.asm), with attribute colouring.
; =====================================================================
;@ module sprites uses core bg util
;@ config SPR_SLOTS 8
;@ config SPR_PAINT
;@ config SPR_STILL
;@ config SPR_INTERLEAVE
;@ config SPR_CELLS
;@ config SPR_BACKDROP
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
; By default the fixed-sprite renderer sorts slots that need work by their
; topmost old or new scanline. Its first pass restores the map under
; their old images. Its second draws those still visible, in sorted order.
; On a single screen the beam can reach a row between those passes. With
; double buffering the old positions belong to the buffer being drawn,
; which can differ from the one currently on display.
;
; Two build options change the single-screen path. SPR_INTERLEAVE erases
; one sprite, repairs previously drawn neighbours touched by that erase,
; then draws the sprite. SPR_CELLS takes precedence when both are set.
; It copies the previous update's changed cells to the display and
; composes this update's cells in shadow RAM for the next call.
; SPR_EXT dispatches to the animated renderer in sprite_frames.asm.
;
; Erasing a sprite that left its cells or was hidden restores its cells'
; background attributes. A sprite entering new cells or changing colour
; paints (ATTRBG AND S_AND) OR S_OR. S_AND = $FF with S_OR = 0 leaves
; the background colour alone.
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
; Animated slots use their own renderer. The two single-screen options
; below apply only when the fixed-size renderer owns the frame.
        IFNDEF SPR_EXT
        IFDEF SPR_CELLS
SPR_USE_CELLS equ 1
        IFDEF SPR_BACKDROP
SPR_USE_BACKDROP equ 1
        ENDIF
        ENDIF
        ENDIF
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
        IFDEF SPR_USE_CELLS
        ld hl,spr_cl            ; nothing noted
        ld (spr_ctail),hl
        IFDEF SPR_USE_BACKDROP
        xor a
        ld (spr_cready),a
        ENDIF
        ENDIF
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
        IFDEF SPR_EXT
        call memset
        jp spr2_clear           ; Sprites: its records, XOR objects, particles
        ELSE
        jp memset
        ENDIF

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
        IFDEF SPR_EXT
        res 5,(ix+S_FLAGS)      ; a fixed-size slot again (sprite_frames.asm: SPR_V2)
        ENDIF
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
;@   stack 22
;@   requires between db_begin and db_end, after bg_apply
;@   ei
; ---------------------------------------------------------------------
spr_render:
        IFDEF SPR_EXT
        ei                      ; (interrupts on after it, as without)
        jp spr2_render          ; Animated sprites (sprite_frames.asm)
        ELSE
        IFDEF SPR_USE_CELLS
        IFDEF SPR_USE_BACKDROP
        ld a,(machine)
        ELSE
        ld a,(db_on)
        ENDIF
        or a
        call z,spr_cwrite       ; single screen: last frame's cells, now
.cwdone:
        ENDIF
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
        IFDEF SPR_USE_CELLS
        IFDEF SPR_USE_BACKDROP
        ld a,(machine)
        ELSE
        ld a,(db_on)
        ENDIF
        or a
        jp z,spr_cells          ; single screen: compose the changed cells
        ENDIF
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
        ; Default on a single screen and always used here with double buffering.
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
        ENDIF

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
;@   stack 8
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
.sort:
        IFNDEF SPR_USE_BACKDROP
        ld de,spr_order+1
        ld b,SPR_SLOTS-1
        ENDIF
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
        IFDEF SPR_USE_BACKDROP
        ld a,(machine)
        or a
        call z,.crossed
        ENDIF
        ld a,(hl)
        inc l
        ld (hl),a
        dec l
        jr .j
.stop:  inc l
.put:   ld (hl),c
        IFDEF SPR_USE_BACKDROP
        ; The prefix was sorted before this insertion. Resume the cheap
        ; adjacent-key scan at its end, keeping its previous maximum.
        pop bc
        ld h,SPR_TAB/256
        djnz .chk
        ELSE
        inc e
        pop bc
        djnz .i
        ENDIF
        ret

        IFDEF SPR_USE_BACKDROP
; C and (HL) are the two slots which exchanged priority. If they cover
; a common cell, repaint them even if neither moved out of its own cell.
.crossed:
        push hl
        push de
        ld e,(hl)
        ld d,SPR_TAB/256
        ld l,c
        ld h,d
        bit 0,(hl)
        jr z,.back
        ld a,(de)
        rrca
        jr nc,.back
        inc l
        inc e
        ld a,(de)
        and $F8
        ld b,a
        ld a,(hl)
        and $F8
        sub b
        add a,16
        cp 33
        jr nc,.back
        inc l
        inc e
        ld a,(de)
        and $F8
        ld b,a
        ld a,(hl)
        and $F8
        sub b
        add a,16
        cp 33
        jr nc,.back
        ld l,c
        set 3,(hl)
        dec e
        dec e
        ld l,e
        set 3,(hl)
.back:  pop de
        pop hl
        ret
        ENDIF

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

        IFDEF SPR_USE_CELLS
; ---------------------------------------------------------------------
; SPR_CELLS (opt-in; single screen, the 48K): compose the changed cells,
; then write them in the next frame's top border, so the beam shows each
; sprite whole (docs/kit/BEAMRACE-48K.md, fourth attempt). The double
; buffer (128K) is unchanged.
;  * spr_render notes, for each sprite that changed, a rectangle of cells
;    for its pixels (its old and new places together, 2-4 x 2-4) and,
;    when its colour cells move, its colours change, or it appears or
;    goes, one for its colours (old and new 3 x 3 together). bg_apply
;    leaves its queued cells to spr_render, which notes them too.
;  * The noted cells are composed in the shadow screen at $C000-$DAFF
;    (the screen's layout): the map's glyphs, then each sprite over them
;    in draw order (spr_blit: masked); the colour cells get ATTRBG, then
;    each painting sprite over them in draw order (spr_colour: the last
;    one wins, as owner).
;  * The next spr_render, called right after frame_sync, first copies
;    the noted cells (pixels, attributes) to the screen in the order
;    noted (sprites by top line): in the top border, before the beam
;    reaches the picture. A sprite shows one frame after it was set.
; All cell modes need $C000-$DAFF for the composed image. Without a
; backdrop SPR_CMEM defaults to $E000 and needs 1144 bytes. SPR_BACKDROP
; names an additional 6144-byte clean bitmap. Its lists reuse MIRROR_BUF
; and SPR_OWN1 on the single screen. Keep sprite art outside both bitmaps.
; Under SPR_CELLS the owner maps are right for the noted cells only.
        IFNDEF SPR_CMEM
        IFDEF SPR_USE_BACKDROP
SPR_CMEM equ MIRROR_BUF         ; the 48K never pages a bank through this buffer
        ELSE
SPR_CMEM equ $E000
        ENDIF
        ENDIF
SPR_CSH   equ $C0               ; the shadow screen's page
spr_ctail equ SPR_CMEM          ; word: the end of the list
spr_ccol  equ SPR_CMEM+2        ; byte: colour rectangles noted this frame (spr_cxl)
spr_cl    equ SPR_CMEM+8        ; (col, row, width, kind | height); backdrop can note both ends of a jump
        IFDEF SPR_USE_BACKDROP
spr_cxl   equ SPR_OWN1          ; the unused second display's owner map
        ELSE
spr_cxl   equ SPR_CMEM+600      ; 136 x the colour boxes (first col, row, last col, row)

        ENDIF

; spr_cwrite: copy the cells noted last frame to the screen, in order,
; and empty the list. Clobbers AF, BC, DE, HL.
;@ spr_cwrite()
;@   internal
;@   clobbers AF BC DE HL
;@   stack 16
spr_cwrite:
        ld hl,spr_cl
.e:     ld a,(spr_ctail)
        cp l
        jr nz,.go
        ld a,(spr_ctail+1)
        cp h
        jr z,.done
.go:    ld b,(hl)
        inc hl
        ld c,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld a,(hl)
        inc hl
        push hl
        IFDEF SPR_USE_BACKDROP
        cp $40
        jr c,.span
        ENDIF
        bit 6,a
        jr z,.at
        bit 7,a
        jr nz,.both
        and $3F
        ld e,a
        call spr_ccopy
        pop hl
        jr .e
        IFDEF SPR_USE_BACKDROP
.span:  ld e,a
        ld d,SPR_CSH
        ld a,($40-SPR_CSH)&255
        call spr_span3
        pop hl
        jr .e
        ENDIF
.at:    and $1F
        ld e,a
        call spr_cacopy
        pop hl
        jr .e
.both:  and $3F
        ld e,a
        push bc
        push de
        call spr_ccopy
        pop de
        pop bc
        call spr_cacopy
        pop hl
        jr .e
.done:  ld hl,spr_cl
        ld (spr_ctail),hl
        ret

; spr_cells: spr_render's single-screen path with SPR_CELLS (after the
; keys and the sort): note, compose. Clobbers AF, BC, DE, HL, IX.
;@ spr_cells()
;@   internal
;@   clobbers AF BC DE HL IX
;@   ei
;@   stack 22
spr_cells:
        IFDEF SPR_USE_BACKDROP
        ld a,(spr_cready)
        or a
        call z,spr_cstart
        ENDIF
        xor a
        ld (spr_ccol),a
        ld hl,spr_cl            ; (spr_cwrite emptied it; a first frame too)
        ld (spr_ctail),hl
        ld hl,spr_order
.n:     ld a,(hl)
        ld ixl,a
        ld a,SPR_TAB/256
        ld ixh,a
        push hl
        IFDEF SPR_USE_BACKDROP
        bit 1,(ix+S_FLAGS)
        call nz,spr_restore16
        ENDIF
        call spr_cnote1
        pop hl
        inc l
        ld a,l
        cp (spr_order+SPR_SLOTS)&255
        jr nz,.n
        call spr_cqueue
        ; the background of the noted cells
        ld hl,spr_cl
.b:     ld a,(spr_ctail)
        cp l
        jr nz,.b1
        ld a,(spr_ctail+1)
        cp h
        jr z,.spr
.b1:    ld b,(hl)
        inc hl
        ld c,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld a,(hl)
        inc hl
        IFDEF SPR_USE_BACKDROP
        bit 7,a
        jr z,.b                 ; old sprite pixels are already restored
        bit 5,a
        jr nz,.b                ; colour update already restored its vacated cells
        push hl
        bit 6,a
        jr z,.attr
        ld e,1                  ; the queue carries individual glyphs
        push bc
        push de
        call spr_cglyph
        pop de
        pop bc
        jr .paintbg
.attr:  and $3F
        ld e,a
.paintbg: call spr_cattr0
        ELSE
        push hl
        ld e,a
        and $3F
        ld l,a
        ld a,e
        ld e,l
        cp $80
        jr nc,.colour
        call spr_cbg            ; pixels only
        jr .nextbox
.colour: cp $C0
        jr c,.reset
        push bc
        push de
        call spr_cbg            ; queued tile and its attribute
        pop de
        pop bc
.reset: call spr_cattr0
.nextbox:
        ENDIF
        pop hl
        jr .b
        ; the sprites over them, in draw order
.spr:   ld a,SPR_CSH
        ld (scr_hi),a
        ld hl,spr_order
.d:     ld a,(hl)
        ld ixl,a
        push hl
        bit 0,(ix+S_FLAGS)
        jr z,.dn                ; not shown
        IFNDEF SPR_USE_BACKDROP
        ld a,(ix+S_KEY)
        or a
        jr nz,.dr               ; changed: its cells are noted
        ld b,(ix+S_X)
        ld c,(ix+S_Y)
        call spr_cpxr
        ld a,$40
        call spr_cmeets
        jr z,.dc                ; no noted pixels under it
        ENDIF
.dr:    ld b,(ix+S_X)
        ld c,(ix+S_Y)
        ld l,(ix+S_GFX)
        ld h,(ix+S_GFX+1)
        IFDEF SPR_USE_BACKDROP
        call spr_cblit
        ELSE
        call spr_blit
        ENDIF
.dc:    ld a,(spr_ccol)
        or a
        jr z,.dn                ; no colour cells noted this frame
        ld a,(ix+S_KEY)
        and 2
        jr nz,.dp               ; its own colour cells are noted
        ld b,(ix+S_X)
        ld c,(ix+S_Y)
        call spr_ccor
        call spr_cmeetc
        jr z,.dn
        IFDEF SPR_USE_BACKDROP
        ld d,3
        ld a,e
        sub c
        inc a
        ld e,a
        call spr_cxadd           ; later overlapping layers may need repaint
        call spr_cpaint
        jr .dn
        ENDIF
.dp:    ld b,(ix+S_X)
        ld c,(ix+S_Y)
        call spr_rect
        call spr_cpaint
.dn:    pop hl
        inc l
        ld a,l
        cp (spr_order+SPR_SLOTS)&255
        jr nz,.d
        ld a,$40
        ld (scr_hi),a
        ret

        IFDEF SPR_USE_BACKDROP
; Restore the old colour footprint minus the new one. The painter
; recomputes every new cell from ATTRBG in draw order. In the common
; one-cell move only a row or a column of old attributes needs clearing.
; A = previous flags, IX = slot. Large jumps arrive as hide then show.
;@ spr_cleave()
;@   internal
;@   clobbers AF BC DE HL
;@   stack 2
spr_cleave:
        bit 1,a
        ret z                   ; newly shown, no old cells
        bit 0,a
        jr z,.all
        ld a,(ix+S_AND)
        inc a
        jr nz,.moving
        ld a,(ix+S_OR)
        or a
        jr z,.all               ; changed to a transparent colour
.moving:
        ld a,(ix+S_X0)
        xor (ix+S_X)
        and $F8
        ld b,a
        ld a,(ix+S_Y0)
        xor (ix+S_Y)
        and $F8
        or a
        jr z,.horizontal
        ld a,b
        or a
        jr nz,.all              ; diagonal crossing: clear the old 3x3
        call .oldrect
        ld a,(ix+S_Y0)
        cp (ix+S_Y)
        jr c,.top
        ld a,c
        add a,2
        cp 24
        ret nc                  ; old bottom row was clipped
        ld c,a
.top:   ld e,1
        jp spr_cattr0
.horizontal:
        ld a,b
        or a
        ret z                   ; identical cells will all be repainted
        call .oldrect
        ld a,(ix+S_X0)
        cp (ix+S_X)
        jr c,.left
        inc b
        inc b
.left:  ld d,1
        jp spr_cattr0
.all:   call .oldrect
        jp spr_cattr0
.oldrect:
        ld b,(ix+S_X0)
        ld c,(ix+S_Y0)
        jp spr_rect

spr_cready equ SPR_CMEM+3
        assert SPR_BACKDROP >= $5B00 && SPR_BACKDROP <= $E800 && (SPR_BACKDROP & $7FF) == 0
        assert (SPR_BACKDROP + 6144 <= $C000) || (SPR_BACKDROP >= $DB00)
; Set up the 48K shadow after the game has drawn its initial screen.
;@ spr_cstart()
;@   internal
;@   clobbers AF BC DE HL
spr_cstart:
        ld hl,$4000
        ld de,SPR_BACKDROP
        ld bc,6144
        ldir
        ld hl,$4000
        ld de,$C000
        ld bc,6912
        ldir
        ld a,1
        ld (spr_cready),a
        ret

; A queued glyph is one cell. Keep its clean and composite pixels in step.
;@ spr_cglyph()
;@   internal
;@   clobbers AF DE HL
;@   stack 4
spr_cglyph:
        push bc
        call spr_cbg
        pop bc
        call cell_pix
        ld a,h
        and $1F
        or $C0
        ld h,a
        add a,(SPR_BACKDROP/256-$C0)&255
        ld d,a
        ld e,l
        rept 7
        ld a,(hl)
        ld (de),a
        inc h
        inc d
        endr
        ld a,(hl)
        ld (de),a
        ret

; Copy only the 16 scanlines the old sprite could have changed.
;@ spr_restore16()
;@   internal
;@   clobbers AF BC DE HL
;@   stack 2
spr_restore16:
        ld a,(ix+S_X0)
        rrca
        rrca
        rrca
        and $1F
        ld b,a
        ld c,(ix+S_Y0)
        ld d,SPR_BACKDROP/256
        ld e,16
        ld a,(SPR_CSH-SPR_BACKDROP/256)&255

; Copy a strip three bytes wide and at least 16 scanlines tall. The
; first and last partial character rows share an unrolled eight-line
; kernel with the complete rows between them. The same routine restores
; the old backdrop and publishes the finished pixels to the display.
; B = column, C = scanline, D = source page, E = lines, A = page delta.
;@ spr_span3()
;@   internal
;@   clobbers AF BC DE HL
;@   stack 2
spr_span3:
        ld (.delta+1),a
        ld a,c
        and 7
        ld h,a                   ; scanline within the first cell
        add a,e
        ld e,a
        rrca
        rrca
        rrca
        and $1F
        dec a
        ld (.count+1),a          ; complete middle rows
        ld a,e
        and 7
        neg
        add a,8
        call .offset
        add a,2
        ld (.tailoff+1),a
        ld a,h
        call .offset
        ld (.first+1),a
        ld a,c
        rrca
        rrca
        rrca
        and $18
        or h
        add a,d
        ld h,a
.delta: add a,0
        ld d,a
        ld a,c
        rlca
        rlca
        and $E0
        or b
.count: ld b,0
        ld c,$FF                ; LDI/LDD never borrow into the row count
        call .partial
        call .cross
.middle: call .eight
        call .cross
        djnz .middle
.tailoff: jr .eight
.partial:
.first: jr .eight
.eight:
        ; LDD on the last byte avoids carrying into H/D at column 31.
        rept 8
        ld l,a
        ld e,a
        ldi
        ldi
        ldd
        inc h
        inc d
        endr
        ret
.cross: add a,32
        ret c
        ld l,a
        ld a,h
        sub 8
        ld h,a
        ld a,d
        sub 8
        ld d,a
        ld a,l
        ret

.offset: add a,a
        ld l,a
        add a,a
        add a,a
        add a,l                 ; ten instruction bytes per scanline
        ret

; Draw the standard mask/data pairs into the composed bitmap. The row
; table indexes an unrolled eight-line blit. Enter at y modulo eight,
; handle the Spectrum address discontinuity once per character row,
; then enter the same code for the final partial row.
;@ spr_cblit()
;@   internal
;@   clobbers AF B DE HL
;@   stack 4
;@   ei
spr_cblit:
        ld a,b
        and 7
        add a,a
        ld e,a
        ld d,0
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        push de
        ld a,c
        and 7
        ld h,a
        ld e,a
        ld d,0
        push hl
        ld hl,.entries
        add hl,de
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld (.first+1),de
        ld a,c
        neg
        and 7
        add a,a
        ld e,a
        ld d,0
        ld hl,.entries
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld (.last+1),de
        pop hl
        ld a,c
        rrca
        rrca
        rrca
        and $18
        or h
        or $C0
        ld h,a
        ld a,c
        rlca
        rlca
        and $E0
        ld l,a
        ld a,b
        rrca
        rrca
        rrca
        and $1F
        or l
        ld l,a
        ld a,c
        and 7
        ld b,2
        jr z,.aligned
        inc b
.aligned:
        pop de
        ld (.sp+1),sp
        di
        ex de,hl
        ld sp,hl
        ex de,hl
.first: jp .rows
.entries:
        dw .rows,.rows+1*.stride,.rows+2*.stride,.rows+3*.stride
        dw .rows+4*.stride,.rows+5*.stride,.rows+6*.stride,.rows+7*.stride
.rows:
        rept 8
        rept 2
        pop de
        ld a,(hl)
        and e
        or d
        ld (hl),a
        inc l
        endr
        pop de
        ld a,(hl)
        and e
        or d
        ld (hl),a
        dec l
        dec l
        inc h
        endr
.stride equ ($-.rows)/8
        dec b
        jr z,.done
        ld a,l
        add a,32
        ld l,a
        jr c,.third
        ld a,h
        sub 8
        ld h,a
.third: ld a,b
        cp 2
        jp z,.rows
.last:  jp .rows
.done:
.sp:    ld sp,0
        ei
        ret

        ENDIF
; spr_cnote1: note slot IX's cells if it changed, and record where the
; screen will show it. S_KEY: 0 unchanged, 1 pixels noted, 3 colours too.
; Clobbers AF, BC, DE, HL.
;@ spr_cnote1(IX=slot_ptr:ptr<sprite>)
;@   internal
;@   clobbers AF BC DE HL
;@   stack 18
spr_cnote1:
        ld (ix+S_KEY),0
        ld a,(ix+S_FLAGS)
        ld (.f+1),a
        and 3
        ret z                   ; neither shown nor drawn
        cp 3
        jr nz,.one              ; appears (1) or goes (2)
        ld d,(ix+S_X)
        ld b,(ix+S_X0)
        ld e,(ix+S_Y)
        ld c,(ix+S_Y0)
        ld a,(.f+1)
        and 8
        jr nz,.two              ; new colours
        ld a,d
        cp b
        jr nz,.two
        ld a,e
        cp c
        jr nz,.two
        ld a,(ix+S_GFX)
        cp (ix+S_G0)
        jr nz,.two
        ld a,(ix+S_GFX+1)
        cp (ix+S_G0+1)
        ret z
        ; old and new: B, D = least and most x; C, E = least and most y
.two:
        IFDEF SPR_USE_BACKDROP
        ; A teleport dirties two small footprints. Publishing the empty
        ; space between them could cost almost a full screen transfer.
        ld a,b
        sub d
        add a,8
        cp 17
        jr nc,.jump
        ld a,c
        sub e
        add a,8
        cp 17
        jr c,.near
.jump:  push de                 ; emit a disappearance at the old position
        ld a,(.f+1)
        push af
        res 0,a
        ld (.f+1),a
        call .pt
        pop af
        res 1,a                 ; then an appearance at the new position
        ld (.f+1),a
        pop bc
        jr .pt
.near:
        ENDIF
        ld a,d
        cp b
        jr nc,.x1
        ld d,b
        ld b,a
.x1:    ld a,e
        cp c
        jr nc,.box
        ld e,c
        ld c,a
        jr .box
.one:   rrca
        jr nc,.old
        ld b,(ix+S_X)           ; appears: the new place
        ld c,(ix+S_Y)
        jr .pt
.old:   ld b,(ix+S_X0)          ; goes: the old place
        ld c,(ix+S_Y0)
.pt:    ld d,b
        ld e,c
.box:   ld (ix+S_KEY),1
        ; colour cells too: when they move (if it paints), new colours, or
        ; it appears or goes
        ld a,(.f+1)
        and 3
        cp 3
        jr nz,.col
        ld a,(.f+1)
        and 8
        jr nz,.col
        ld a,b
        xor d
        and $F8
        jr nz,.mv
        ld a,c
        xor e
        and $F8
        jr z,.px
.mv:    ld a,(ix+S_AND)
        inc a
        jr nz,.col
        ld a,(ix+S_OR)
        or a
        jr z,.px                ; it paints nothing
.col:   ld (ix+S_KEY),3
        ; columns B/8 .. D/8 + 2, rows C/8 .. E/8 + 2 (at most 23)
        push bc
        push de
        ld a,b
        rrca
        rrca
        rrca
        and $1F
        ld b,a
        ld a,d
        rrca
        rrca
        rrca
        and $1F
        add a,3
        sub b
        ld d,a
        ld a,c
        rrca
        rrca
        rrca
        and $1F
        ld c,a
        ld a,e
        rrca
        rrca
        rrca
        and $1F
        add a,2
        cp 24
        jr c,.r
        ld a,23
.r:     sub c
        inc a
        ld e,a
        call spr_cxadd
        IFDEF SPR_USE_BACKDROP
        push bc
        push de
        ld a,(.f+1)
        call spr_cleave
        pop de
        pop bc
        ld a,e
        or $A0                  ; publish only; exposed cells already reset
        ELSE
        ld a,e
        or $80
        ENDIF
        ld hl,(spr_ctail)
        ld (hl),b
        inc hl
        ld (hl),c
        inc hl
        ld (hl),d
        inc hl
        ld (hl),a
        inc hl
        ld (spr_ctail),hl
        pop de
        pop bc
        ; pixels: columns B/8 .. (D+15)/8, rows C/8 .. (E+15)/8
.px:    ld a,b
        rrca
        rrca
        rrca
        and $1F
        ld b,a
        ld a,d
        add a,15
        rrca
        rrca
        rrca
        and $1F
        sub b
        inc a
        ld d,a
        IFDEF SPR_USE_BACKDROP
        ; A small horizontal move usually touches three bytes per line.
        ; Publish exactly the changed scanlines instead of rounding both
        ; ends out to whole character rows.
        ld a,d
        cp 3
        jr nz,.cellbox
        ld a,e
        sub c
        cp 32
        jr nc,.cellbox
        add a,16
        jr .store
.cellbox:
        ENDIF
        ld a,c
        rrca
        rrca
        rrca
        and $1F
        ld c,a
        ld a,e
        add a,15
        rrca
        rrca
        rrca
        and $1F
        sub c
        inc a
        or $40
.store: ld hl,(spr_ctail)
        ld (hl),b
        inc hl
        ld (hl),c
        inc hl
        ld (hl),d
        inc hl
        ld (hl),a
        inc hl
        ld (spr_ctail),hl
        ; the record: where the screen will show it
.f:     ld a,0
        and %11110101           ; drawn and repaint bits off
        bit 0,a
        jr z,.hid
        or 2                    ; drawn on screen 0 (where the copy puts it)
        ld (ix+S_FLAGS),a
        ld a,ixl
        ld l,a
        ld e,a
        ld h,SPR_TAB/256
        ld d,h
        inc l                   ; S_X, S_Y
        ld a,e
        add a,S_X0
        ld e,a
        ldi
        ldi                     ; -> S_X0, S_Y0
        inc e
        inc e                   ; S_G0
        ldi
        ldi                     ; S_GFX -> S_G0
        ret
.hid:   ld (ix+S_FLAGS),a
        ret

; spr_cpxr: B = x, C = y -> the pixel cells B..D (columns), C..E (rows).
; spr_ccor: the colour cells (3 x 3, cut at the bottom). Clobber AF.
;@ spr_cpxr(B=x:u8, C=y:u8) -> B=col:u8, C=row:u8, D=last_col:u8, E=last_row:u8
;@   internal
;@   clobbers AF
;@   pure
spr_cpxr:
        ld a,b
        add a,15
        rrca
        rrca
        rrca
        and $1F
        ld d,a
        ld a,c
        add a,15
        rrca
        rrca
        rrca
        and $1F
        ld e,a
        jr spr_ctl
;@ spr_ccor(B=x:u8, C=y:u8) -> B=col:u8, C=row:u8, D=last_col:u8, E=last_row:u8
;@   internal
;@   clobbers AF
;@   pure
spr_ccor:
        ld a,b
        rrca
        rrca
        rrca
        and $1F
        add a,2
        ld d,a
        ld a,c
        rrca
        rrca
        rrca
        and $1F
        add a,2
        cp 24
        jr c,.r
        ld a,23
.r:     ld e,a
; spr_ctl: B = x, C = y -> B = column, C = row. Clobbers AF.
;@ spr_ctl(B=x:u8, C=y:u8) -> B=col:u8, C=row:u8
;@   internal
;@   clobbers AF
;@   pure
spr_ctl:
        ld a,b
        rrca
        rrca
        rrca
        and $1F
        ld b,a
        ld a,c
        rrca
        rrca
        rrca
        and $1F
        ld c,a
        ret

; spr_cnote: add cells B, C, D x E to the list, A = 64 (pixels) or 128
; (colours). Keeps BC, DE. Clobbers AF, HL.
;@ spr_cnote(B=col:u8, C=row:u8, D=cols:u8, E=rows:u8, A=kind:u8)
;@   internal
;@   clobbers AF HL
spr_cnote:
        or e
        ld hl,(spr_ctail)
        ld (hl),b
        inc hl
        ld (hl),c
        inc hl
        ld (hl),d
        inc hl
        ld (hl),a
        inc hl
        ld (spr_ctail),hl
        ret

; spr_cmeets: does the box B..D, C..E (cells, inclusive) share a cell with
; a noted rectangle of kind A (64 or 128)? NZ if so. Keeps BC, DE.
; Clobbers AF, HL.
;@ spr_cmeets(B=col:u8, C=row:u8, D=last_col:u8, E=last_row:u8, A=kind:u8) -> NZ=meets:bool
;@   internal
;@   clobbers AF HL
spr_cmeets:
        ld (.k+1),a
        ld hl,spr_cl
.e:     ld a,(spr_ctail)
        cp l
        jr nz,.t
        ld a,(spr_ctail+1)
        cp h
        ret z                   ; none: Z
.t:     inc hl
        inc hl
        inc hl
        ld a,(hl)
.k:     and 0
        jr z,.no3
        ld a,(hl)               ; rows | kind
        and $3F
        dec hl
        dec hl
        add a,(hl)              ; row + rows: one past its last row
        dec a
        cp c
        jr c,.no1               ; its last row < C
        ld a,e
        cp (hl)
        jr c,.no1               ; E < its first row
        inc hl
        ld a,(hl)               ; cols
        dec hl
        dec hl
        add a,(hl)              ; col + cols
        dec a
        cp b
        jr c,.no0               ; its last col < B
        ld a,d
        cp (hl)
        jr c,.no0               ; D < its first col
        or 1                    ; NZ
        ret
.no0:   inc hl
.no1:   inc hl
        inc hl
.no3:   inc hl
        jr .e

; spr_cqueue: bg_apply's queued cells (left by it with SPR_CELLS on a
; single screen) as 1 x 1 rectangles: colours, and pixels for a glyph.
; Empties the queue. Clobbers AF, BC, DE, HL.
;@ spr_cqueue()
;@   internal
;@   clobbers AF BC DE HL
;@   stack 8
spr_cqueue:
        ld a,(bgq_n)
        or a
        ret z
        ld hl,(bgq_cur)
.q:     push af
        ld a,(hl)               ; index low: (row & 7) * 32 + col
        inc l
        ld e,(hl)               ; third, bit 7: the glyph changed
        inc l
        push hl
        ld b,a
        and $E0
        rlca
        rlca
        rlca
        ld c,a
        ld a,e
        and 3
        add a,a
        add a,a
        add a,a
        or c
        ld c,a                  ; row
        ld a,b
        and $1F
        ld b,a                  ; col
        ld d,1
        ld a,e
        ld e,1
        and $80
        rra
        or $80                  ; colours, and pixels for a glyph
        call spr_cnote
        call spr_cxadd
        pop hl
        pop af
        dec a
        jr nz,.q
        ld (bgq_n),a
        ret

; spr_cbg: lay the map's glyphs on cells B, C, D x E of the shadow.
; Clobbers AF, BC, DE, HL.
;@ spr_cbg(B=col:u8, C=row:u8, D=cols:u8, E=rows:u8)
;@   internal
;@   clobbers AF BC DE HL
spr_cbg:
        ld a,c
        rrca
        rrca
        rrca
        ld c,a
        and $E0
        or b
        ld l,a                  ; the first cell's index, low byte
        ld a,c
        and 3
        ld c,a                  ; third
        ld a,d
        ld (.nc+1),a
        ld a,e
        ld (.nr+1),a
.row:   ld a,c
        add a,TILEMAP/256
        ld (.tm+1),a
        ld a,c
        add a,a
        add a,a
        add a,a
        or SPR_CSH
        ld h,a                  ; the shadow, line 0
        ld a,l
        ld (.l0+1),a
.nc:    ld b,0
.cell:
.tm:    ld d,0
        ld e,l
        ld a,(de)               ; the glyph
        ld e,a
        ld d,GLYPHS/256
        rept 7
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        endr
        ld a,(de)
        ld (hl),a
        ld a,h
        sub 7
        ld h,a
        inc l
        djnz .cell
.l0:    ld a,0
        add a,32
        ld l,a
        jr nc,.same
        inc c                   ; the next third
.same:
.nr:    ld a,0
        dec a
        ld (.nr+1),a
        jr nz,.row
        ret

; spr_cpaint: paint slot IX's colour cells B, C, 3 x E (from spr_rect)
; in the shadow: (ATTRBG AND S_AND) OR S_OR, and own them. With
; SPR_PAINT this is spr_colour. Clobbers AF, C, E, HL.
;@ spr_cpaint(IX=slot_ptr:ptr<sprite>, B=col:u8, C=row:u8, D=cols:u8, E=rows:u8)
;@   internal
;@   clobbers AF C E HL
;@   stack 6
spr_cpaint:
        IFDEF SPR_PAINT
        jp spr_colour
        ELSE
        ld a,(ix+S_AND)
        ld (.a1+1),a
        ld (.a2+1),a
        ld (.a3+1),a
        inc a
        jr nz,.go
        ld a,(ix+S_OR)
        or a
        ret z                   ; AND $FF, OR 0: leave the colours alone
.go:    push bc
        push de
        ld a,(ix+S_OR)
        ld (.o1+1),a
        ld (.o2+1),a
        ld (.o3+1),a
        ld a,ixl
        inc a
        ld (.m1+1),a
        ld (.m2+1),a
        ld (.m3+1),a
        ld a,e
        ld (.nr+1),a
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
        ld l,a                  ; the index's low byte
        ld a,h
        or SPR_CSH|$18
        ld d,a                  ; DE: the shadow's attributes
        ld a,h
        add a,SPR_OWN0/256
        ld b,a                  ; BC: the owners
        ld a,h
        add a,ATTRBG/256
        ld h,a                  ; HL: ATTRBG
.row:   ld e,l
        ld c,l
        ld a,(hl)
.a1:    and 0
.o1:    or 0
        ld (de),a
.m1:    ld a,0
        ld (bc),a
        inc l
        inc e
        inc c
        ld a,(hl)
.a2:    and 0
.o2:    or 0
        ld (de),a
.m2:    ld a,0
        ld (bc),a
        inc l
        inc e
        inc c
        ld a,(hl)
.a3:    and 0
.o3:    or 0
        ld (de),a
.m3:    ld a,0
        ld (bc),a
        ld a,l
        add a,30
        ld l,a
        jr nc,.nx
        inc h
        inc d
        inc b
.nx:
.nr:    ld a,0
        dec a
        ld (.nr+1),a
        jr nz,.row
        pop de
        pop bc
        ret
        ENDIF

; spr_cattr0: cells B, C, D x E of the shadow get ATTRBG (LDIR a row),
; and nobody owns them. Clobbers AF, BC, DE, HL.
;@ spr_cattr0(B=col:u8, C=row:u8, D=cols:u8, E=rows:u8)
;@   internal
;@   clobbers AF BC DE HL
;@   stack 2
spr_cattr0:
        ld a,d
        cp 5
        jr nc,.wide
        ld a,4
        sub d
        ld l,a
        add a,a
        add a,a
        add a,a
        sub l                   ; seven instruction bytes per cell
        ld (.skip+1),a
        ld a,e
        ld (.rows+1),a
        ld a,c
        rrca
        rrca
        rrca
        ld l,a
        and 3
        ld h,a
        or SPR_CSH|$18
        ld d,a
        ld a,h
        add a,SPR_OWN0/256
        ld c,a
        ld a,l
        and $E0
        or b
        ld l,a
        ld b,c
        ld a,h
        add a,ATTRBG/256
        ld h,a
.line:  ld e,l
        ld c,l
        push hl
.skip:  jr .four
.four:
        rept 4
        ld a,(hl)
        ld (de),a
        xor a
        ld (bc),a
        inc l
        inc e
        inc c
        endr
        pop hl
        ld a,l
        add a,32
        ld l,a
        jr nc,.same
        inc h
        inc d
        inc b
.same:
.rows:  ld a,0
        dec a
        ld (.rows+1),a
        jr nz,.line
        ret
.wide:
        ld a,d
        ld (.c+1),a
        ld (.c2+1),a
        ld a,e
        ld (.nr+1),a
        ld a,c
        rrca
        rrca
        rrca
        ld l,a
        and 3
        ld h,a
        or SPR_CSH|$18
        ld d,a                  ; the shadow's attributes
        ld a,h
        add a,ATTRBG/256
        ld h,a
        ld a,l
        and $E0
        or b
        ld l,a
.row:   ld e,l
        push hl
.c:     ld bc,0
        ldir
        pop hl
        push hl
        ld a,h
        add a,(SPR_OWN0/256-ATTRBG/256)&$FF
        ld h,a
.c2:    ld b,0
        xor a
.z:     ld (hl),a
        inc l
        djnz .z
        pop hl
        ld a,l
        add a,32
        ld l,a
        jr nc,.nc
        inc h
        inc d
.nc:
.nr:    ld a,0
        dec a
        ld (.nr+1),a
        jr nz,.row
        ret

; spr_cmeetc: does the box B..D, C..E (cells, inclusive) share a cell with
; a colour rectangle noted this frame? NZ if so. Keeps BC, DE. Clobbers
; AF, HL.
;@ spr_cmeetc(B=col:u8, C=row:u8, D=last_col:u8, E=last_row:u8) -> NZ=meets:bool
;@   internal
;@   clobbers AF HL
spr_cmeetc:
        ld a,(spr_ccol)
        or a
        ret z
        ld (.n+1),a
        ld hl,spr_cxl
.e:     ld a,d
        cp (hl)                 ; D < its first col
        jr c,.n0
        inc hl
        ld a,e
        cp (hl)                 ; E < its first row
        jr c,.n1
        inc hl
        ld a,(hl)
        cp b                    ; its last col < B
        jr c,.n2
        inc hl
        ld a,(hl)
        cp c                    ; its last row < C
        jr c,.n3
        or 1                    ; NZ
        ret
.n0:    inc hl
.n1:    inc hl
.n2:    inc hl
.n3:    inc hl
.n:     ld a,0
        dec a
        ld (.n+1),a
        jr nz,.e
        ret

; spr_cxadd: add the colour box B, C, D x E (E rows) to spr_cxl.
; Keeps BC, DE. Clobbers AF, HL.
;@ spr_cxadd(B=col:u8, C=row:u8, D=cols:u8, E=rows:u8)
;@   internal
;@   clobbers AF HL
;@   stack 2
spr_cxadd:
        ld hl,spr_ccol
        ld a,(hl)
        inc (hl)
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        push de
        ld de,spr_cxl
        add hl,de
        pop de
        ld (hl),b
        inc hl
        ld (hl),c
        inc hl
        ld a,b
        add a,d
        dec a
        ld (hl),a
        inc hl
        ld a,c
        add a,e
        dec a
        ld (hl),a
        ret

; spr_ccopy: copy cells B, C, D x E from the shadow to the
; screen, a row of cells at a time, line by line (LDI). Clobbers AF, BC,
; DE, HL.
;@ spr_ccopy(B=col:u8, C=row:u8, D=cols:u8, E=rows:u8)
;@   internal
;@   clobbers AF BC DE HL
;@   stack 8
spr_ccopy:
        ld a,d
        cp 5
        jr c,.small
        ; Wide rectangles are published four columns at a time. The
        ; short copy returns before we advance to the next slice.
        push bc
        push de
        ld d,4
        call .four
        pop de
        pop bc
        ld a,b
        add a,4
        ld b,a
        ld a,d
        sub 4
        ld d,a
        jr spr_ccopy
.small: ld hl,spr_cc3
        cp 3
        jr z,.s
        ld hl,spr_cc2
        cp 2
        jr z,.s
        cp 4
        jr nz,.one
.four:  ld hl,spr_cc4
        jr .s
.one:
        ld hl,spr_cc1
.s:     ld (.call+1),hl
        ld a,c
        and $18
        or SPR_CSH
        ld h,a                  ; the shadow, line 0
        xor SPR_CSH^$40
        ld d,a                  ; the screen, line 0
        ld a,c
        rrca
        rrca
        rrca
        and $E0
        or b                    ; low byte (A, for every line)
        ld b,e                  ; rows
.row:   ld c,$FF                ; LDI/LDD do not borrow into B in one row
.call:  call spr_cc3
        add a,32
        jr c,.nt                ; the next third: H, D are right
        ld e,a
        ld a,h
        sub 8
        ld h,a
        ld a,d
        sub 8
        ld d,a
        ld a,e
.nt:    djnz .row
        ret
; 8 lines of 1-4 bytes: HL shadow, DE screen, A = low byte (kept).
; Clobbers BC, H, D, E, L.
;@ spr_cc1(A=low:u8, HL=src:ptr, DE=dst:ptr)
;@   internal
;@   clobbers F DE HL
spr_cc1:
        rept 8
        ld l,a
        ld e,a
        ld a,(hl)
        ld (de),a
        ld a,l
        inc h
        inc d
        endr
        ret
;@ spr_cc2(A=low:u8, HL=src:ptr, DE=dst:ptr)
;@   internal
;@   clobbers F BC DE HL
spr_cc2:
        rept 8
        ld l,a
        ld e,a
        ldi
        ldd
        inc h
        inc d
        endr
        ret
;@ spr_cc3(A=low:u8, HL=src:ptr, DE=dst:ptr)
;@   internal
;@   clobbers F BC DE HL
spr_cc3:
        rept 8
        ld l,a
        ld e,a
        ldi
        ldi
        ldd
        inc h
        inc d
        endr
        ret
;@ spr_cc4(A=low:u8, HL=src:ptr, DE=dst:ptr)
;@   internal
;@   clobbers F BC DE HL
spr_cc4:
        rept 8
        ld l,a
        ld e,a
        ldi
        ldi
        ldi
        ldd
        inc h
        inc d
        endr
        ret

; spr_cacopy: copy the attributes of cells B, C, D x E from the shadow to
; the screen (LDIR a row). Clobbers AF, BC, DE, HL.
;@ spr_cacopy(B=col:u8, C=row:u8, D=cols:u8, E=rows:u8)
;@   internal
;@   clobbers AF BC DE HL
spr_cacopy:
        ld a,d
        ld (.c+1),a
        neg
        add a,32
        ld (.s+1),a             ; from a row's end to the next row's start
        ld a,e
        ld (.nr+1),a
        ld a,c
        rrca
        rrca
        rrca
        ld l,a
        and 3
        or SPR_CSH|$18
        ld h,a
        xor $80
        ld d,a
        ld a,l
        and $E0
        or b
        ld l,a
        ld e,a
.row:
.c:     ld bc,0
        ldir
        ld a,l
.s:     add a,0
        ld l,a
        ld e,a
        jr nc,.nc
        inc h
        inc d
.nc:
.nr:    ld a,0
        dec a
        ld (.nr+1),a
        jr nz,.row
        ret

        ENDIF
