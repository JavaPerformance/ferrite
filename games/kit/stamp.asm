; =====================================================================
; Ferrite Game Kit - stamps (scl_stamp): animated sprites drawn over
; the scroll layers (scroll.asm) with no erase: the next scl_draw draws
; the layer again anyway. A separate module so that scroll.asm needs no
; sprites.
;
;       call scl_draw           ; the layers first
;       ld a,PLAYER
;       call scl_stamp          ; then the sprites in them
;       call spr_frame          ; the sky's sprites (spr_view: the sky)
;
;@ module stamp uses core scroll sprites sprite_frames
; =====================================================================

; ---------------------------------------------------------------------
; scl_stamp: sprite slot A (an animated sprite slot, shown) drawn now into the
; draw screen over the layers, clipped to scl_view, with no erase and
; no colour; the layers it covers are drawn again at the next scl_draw.
; Call after scl_draw. Slots in the layers' band only are fine as
; ordinary slots: spr_frame, clipped to the sky (spr_view), draws none
; of them there.
;@ scl_stamp(A=slot:u8)
;@   clobbers AF AF' BC DE HL IY
;@   cost 3500..4000 + 36 per byte + 64..65 per line
;@   stack 10
;@   requires sprite_frames (spr_clear called)
; ---------------------------------------------------------------------
scl_stamp:
        push ix
        call spr_slot           ; IX = the slot
        ld hl,(spr_clip)
        push hl
        ld hl,(spr_clip+2)
        push hl
        ld hl,(scl_clip)
        ld (spr_clip),hl
        ld hl,(scl_clip+2)
        ld (spr_clip+2),hl
        call spr2_place
        ld a,ixl
        or X_DLINE
        ld l,a
        ld h,SPR_XTAB/256
        ld c,(hl)               ; X_DLINE
        inc l
        ld a,(hl)               ; X_DCOLS
        inc l
        ld b,(hl)               ; X_DLINES
        or a
        jr z,.out
        call scl2_mark
        call spr2_blit
.out:   pop hl
        ld (spr_clip+2),hl
        pop hl
        ld (spr_clip),hl
        pop ix
        ret

; scl2_mark (internal): every layer with a line in C .. C + B - 1 drawn
; again on both screens.
;@ scl2_mark(C=top:u8, B=lines:u8)
;@   clobbers AF AF' DE IY
;@   cost ~120 per layer
;@   internal
scl2_mark:
        ld iy,SCL_TAB
        ld a,SCL_MAX
.l:     ex af,af'
        bit 7,(iy+L_FLAGS)
        jr nz,.n
        ld a,(iy+L_TOP)
        sub c
        jr nc,.p                ; at or below C: in if top - C < B
        neg                     ; above: in if C - top < lines
        cp (iy+L_LINES)
        jr nc,.n
        jr .y
.p:     cp b
        jr nc,.n
.y:     ld a,$FF
        ld (iy+L_AT0),a
        ld (iy+L_AT0+1),a
        ld (iy+L_AT1),a
        ld (iy+L_AT1+1),a
.n:     ld de,SCL_SIZE
        add iy,de
        ex af,af'
        dec a
        jr nz,.l
        ret
