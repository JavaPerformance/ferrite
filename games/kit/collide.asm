; =====================================================================
; Ferrite Game Kit - collision (col_): hitboxes of animated sprite slots
; (each frame's header: sprite_frames.asm), points, and the tile map.
;
;       call col_update         ; once a frame, after moving the sprites:
;                               ; every slot's hitbox as it is now
;       ld a,0                  ; the ship (slot 0) against slots 1-6:
;       ld e,1                  ; the first slot in 1..6 whose hitbox
;       ld c,6                  ; overlaps the ship's, $FF for none
;       call col_scan
;       ld hl,(bullet_x)        ; which slot (of the range col_range set)
;       ld de,(bullet_y)        ; a point is in: $FF none
;       call col_find
;
; A slot's hitbox is its frame's (box_x, box_y from the hotspot, box_w x
; box_h), mirrored with the frame when the slot is drawn mirrored at run
; time (spr_flip); a fixed-size slot's is its 16 x 16 image. Hidden slots
; hit nothing. Positions are i16; boxes must stay within +-16,000.
;
; The tests (col_hit, col_point, col_find, col_scan) use the hitboxes as
; col_update found them: working them out once a frame (about 400 T a
; shown slot) makes each test about 150 T. Testing what the screen
; shows (col_update right after drawing) is usually what a game wants.
;
;@ module collide uses core sprites sprite_frames
;@ reserve COL_VARS 16 fast
;@ reserve COL_BOX 8*SPR_SLOTS align 64 fast
; =====================================================================
        assert SPR_SLOTS <= 8

col_first   equ COL_VARS+0      ; col_find's range: first slot,
col_count   equ COL_VARS+1      ;   how many
COL_N       equ COL_VARS+2      ; col_update's slot
COL_PX      equ COL_VARS+3      ; word: the point tested (x)
COL_PY      equ COL_VARS+5      ; word: (y)
COL_A       equ COL_VARS+7      ; 7: a hitbox, as in COL_BOX
; COL_BOX + 8 x slot: +0 $FF hidden (0 shown), +1 x0 (i16), +3 width,
; +4 y0 (i16), +6 height (the box is x0 .. x0 + width - 1).

; ---------------------------------------------------------------------
; col_update: every slot's hitbox as it is now, for the tests (call it
; once a frame, after moving the sprites, before testing).
;@ col_update()
;@   clobbers AF AF' BC DE HL
;@   stack 4
; ---------------------------------------------------------------------
col_update:
        xor a
.s:     ld (COL_N),a
        call col2_get           ; COL_A: the slot's box
        ld a,(COL_N)
        call col2_ent
        ex de,hl
        ld hl,COL_A
        ldi
        ldi
        ldi
        ldi
        ldi
        ldi
        ldi
        ld a,(COL_N)
        inc a
        cp SPR_SLOTS
        jr nz,.s
        ret

; col2_ent (internal): HL = slot A's entry in COL_BOX.
;@ col2_ent(A=slot:u8) -> HL=entry:ptr
;@   clobbers AF
;@   cost 40
;@   pure
;@   internal
col2_ent:
        add a,a
        add a,a
        add a,a
        add a,COL_BOX&255
        ld l,a
        ld h,COL_BOX/256
        ret

; col2_get (internal): slot A's hitbox now into COL_A (as in COL_BOX:
; +0 $FF when the slot is hidden, the rest then undefined).
;@ col2_get(A=slot:u8)
;@   clobbers AF AF' BC DE HL
;@   stack 2
;@   internal
col2_get:
        rrca
        rrca
        rrca
        ld l,a
        ld h,SPR_TAB/256
        ld a,(hl)
        rra
        jr nc,.hid
        ld a,(hl)
        bit 5,a                 ; SPR_V2
        jr z,.k1
        ex af,af'               ; A' = the flags (SPR_FLIPPED: bit 7)
        ld h,SPR_XTAB/256       ; X, Y: SPR_XTAB + the slot
        ld e,(hl)
        inc l
        ld d,(hl)
        inc l
        ld c,(hl)
        inc l
        ld b,(hl)               ; L = the slot + 3 = its S_GFX
        push bc                 ; Y
        ld h,SPR_TAB/256
        ld a,(hl)
        inc l
        ld h,(hl)
        add a,FH_BX
        ld l,a
        jr nc,.g1
        inc h                   ; HL = the frame's box
.g1:    ld b,(hl)               ; B = bx
        inc hl
        ld c,(hl)               ; C = by
        inc hl
        ld a,(hl)
        ld (COL_A+3),a          ; the width
        inc hl
        ld a,(hl)
        ld (COL_A+6),a          ; the height
        ex af,af'
        rla
        jr nc,.g2
        ld a,(COL_A+3)          ; mirrored: bx = 1 - bx - width
        add a,b
        neg
        inc a
        ld b,a
.g2:    ex de,hl                ; x0 = X + bx (i8)
        ld a,b
        ld e,a
        rla
        sbc a,a
        ld d,a
        add hl,de
        ld (COL_A+1),hl
        pop hl                  ; y0 = Y + by (i8)
        ld a,c
        ld e,a
        rla
        sbc a,a
        ld d,a
        add hl,de
        ld (COL_A+4),hl
        xor a
        ld (COL_A),a            ; shown
        ret
.hid:   ld a,$FF
        ld (COL_A),a
        ret
.k1:    inc l                   ; a fixed-size slot: S_X, S_Y, 16 x 16
        ld a,(hl)
        ld (COL_A+1),a
        inc l
        ld a,(hl)
        ld (COL_A+4),a
        xor a
        ld (COL_A),a
        ld (COL_A+2),a
        ld (COL_A+5),a
        ld a,16
        ld (COL_A+3),a
        ld (COL_A+6),a
        ret

; ---------------------------------------------------------------------
; col_hit: did the hitboxes of slots a and b overlap (both shown) at
; col_update?
;@ col_hit(A=slot_a:u8, E=slot_b:u8) -> NZ=hit:bool
;@   clobbers AF BC DE HL
;@   stack 6
; ---------------------------------------------------------------------
col_hit:
        push de
        call col2_seta
        pop de
        jr c,col2_none
        ld a,e
        call col2_ent
        jp col2_over

; col2_none (internal): Z, no hit (the tests' exit).
;@ col2_none() -> NZ=hit:bool
;@   clobbers AF
;@   cost 14
;@   internal
col2_none:
        xor a
        ret

; col2_seta (internal): slot A's hitbox into COL_A. Carry: hidden.
;@ col2_seta(A=slot:u8) -> C=hidden:bool
;@   clobbers AF BC DE HL
;@   stack 2
;@   internal
col2_seta:
        call col2_ent
        ld a,(hl)
        add a,1                 ; carry: $FF, hidden
        ret c
        ld de,COL_A
        ld bc,7
        ldir
        ret

; ---------------------------------------------------------------------
; col_point: was the point x, y inside slot's hitbox (slot shown) at
; col_update?
;@ col_point(A=slot:u8, DE=x:i16, BC=y:i16) -> NZ=hit:bool
;@   clobbers AF DE HL
;@   stack 2
; ---------------------------------------------------------------------
col_point:
        ld (COL_PX),de
        ld (COL_PY),bc
        call col2_ent
; col2_pin (internal): is the point COL_PX, COL_PY in entry HL's box?
;@ col2_pin(HL=entry:ptr) -> NZ=hit:bool
;@   clobbers AF DE L
;@   cost 22..205
;@   internal
col2_pin:
        ld a,(hl)
        inc a
        ret z                   ; hidden: Z
        inc l
        ld de,(COL_PX)          ; x - x0: 0 .. width - 1?
        ld a,e
        sub (hl)
        ld e,a
        inc l
        ld a,d
        sbc a,(hl)
        jr nz,col2_none
        inc l
        ld a,e
        cp (hl)
        jr nc,col2_none
        inc l
        ld de,(COL_PY)          ; y - y0: 0 .. height - 1?
        ld a,e
        sub (hl)
        ld e,a
        inc l
        ld a,d
        sbc a,(hl)
        jr nz,col2_none
        inc l
        ld a,e
        cp (hl)
        jr nc,col2_none
        or $FF                  ; NZ
        ret

; ---------------------------------------------------------------------
; col_range: col_find looks at slots first .. first + count - 1.
;@ col_range(A=first:u8, E=count:u8)
;@   clobbers HL
;@   cost 40
; ---------------------------------------------------------------------
col_range:
        ld hl,col_first
        ld (hl),a
        inc hl
        ld (hl),e
        ret

; ---------------------------------------------------------------------
; col_find: the first slot of the range (col_range) whose hitbox held
; the point x, y at col_update; $FF if none.
;@ col_find(HL=x:i16, DE=y:i16) -> A=slot:u8
;@   clobbers F BC DE HL
;@   stack 2
; ---------------------------------------------------------------------
col_find:
        ld (COL_PX),hl
        ld (COL_PY),de
        ld a,(col_count)
        or a
        jr z,.none
        ld b,a
        ld a,(col_first)
        ld c,a
.s:     ld a,c
        call col2_ent
        call col2_pin
        ld a,c
        ret nz
        inc c
        djnz .s
.none:  ld a,$FF
        ret

; ---------------------------------------------------------------------
; col_scan: the first slot of first .. first + count - 1 (not slot
; itself) whose hitbox overlapped slot's at col_update; $FF if none.
;@ col_scan(A=slot:u8, E=first:u8, C=count:u8) -> A=other:u8
;@   clobbers F BC E HL
;@   stack 10
; ---------------------------------------------------------------------
col_scan:
        ld b,a                  ; B = slot
        ld a,c
        or a
        jr z,.none
        push bc
        push de
        ld a,b
        call col2_seta
        pop de
        pop bc
        jr c,.none              ; hidden: hits nothing
.s:     ld a,e
        cp b
        jr z,.n
        push bc
        push de
        call col2_ent
        call col2_over
        pop de
        pop bc
        ld a,e
        ret nz
.n:     inc e
        dec c
        jr nz,.s
.none:  ld a,$FF
        ret

; col2_over (internal): NZ if entry HL's box overlaps COL_A's.
;@ col2_over(HL=entry:ptr) -> NZ=hit:bool
;@   clobbers AF BC DE HL
;@   stack 4
;@   internal
col2_over:
        ld a,(hl)
        inc a
        ret z                   ; hidden: Z
        inc l
        ld e,(hl)
        inc l
        ld d,(hl)               ; DE = b's x0
        inc l
        ld b,(hl)               ; B = b's width
        inc l
        push hl
        ld hl,(COL_A+1)
        ex de,hl
        or a
        sbc hl,de               ; b's x0 - a's x0
        ld a,(COL_A+3)
        ld c,a                  ; C = a's width
        call .axis
        pop hl
        jr nc,.none
        ld e,(hl)
        inc l
        ld d,(hl)               ; DE = b's y0
        inc l
        ld b,(hl)               ; B = b's height
        ld hl,(COL_A+4)
        ex de,hl
        or a
        sbc hl,de
        ld a,(COL_A+6)
        ld c,a
        call .axis
        jr nc,.none
        or $FF                  ; NZ
        ret
.none:  xor a                   ; Z
        ret
; .axis: carry if spans a (C long) and b (B long) overlap, HL = b - a:
; -B < HL < C.
.axis:  ld a,h
        or a
        jr nz,.neg
        ld a,l
        cp c
        ret
.neg:   inc a
        jr nz,.no               ; below -255
        ld a,l
        add a,b                 ; -HL < B: L + B > 256
        ret nc
        jr z,.no
        ret
.no:    or a
        ret

; ---------------------------------------------------------------------
; col_tile: the glyph of the tile map under the point x, y (0 outside the
; screen).
;@ col_tile(HL=x:i16, DE=y:i16) -> A=glyph:u8
;@   clobbers F DE HL
;@   cost 34..185
; ---------------------------------------------------------------------
col_tile:
        ld a,h
        or d
        jr nz,.out              ; x or y below 0 or above 255
        ld a,e
        cp 192
        jr nc,.out
        and $F8                 ; row x 32 = (y & $F8) x 4
        ld e,a
        ld d,0
        ex de,hl                ; HL = (y & $F8), E = x
        add hl,hl
        add hl,hl
        ld a,e
        rrca
        rrca
        rrca
        and $1F
        or l
        ld l,a
        ld de,TILEMAP
        add hl,de
        ld a,(hl)
        ret
.out:   xor a
        ret
