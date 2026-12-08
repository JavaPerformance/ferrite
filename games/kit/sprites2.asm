; =====================================================================
; Ferrite Game Kit 2 - Sprites 2 (spr_, anim_, pt_): Kit 1's sprite
; slots (sprites.asm) grown into clipped sprites of 8x8 to 32x32 that
; can be mirrored and animated, with XOR objects (bullets) and
; one-pixel particles drawn over them. Linking this module defines
; SPR_EXT, and with it Kit 1's spr_render takes this path; without it
; Kit 1 assembles exactly as before (byte for byte).
;
;       ld a,2                  ; slot 2 plays an animation (or shows a
;       ld de,diver_flap        ; frame: spr_image)
;       call anim_play
;       ld a,2                  ; its hotspot at x = -6, y = 100: half off
;       ld de,-6                ; the left edge is fine, sprites are
;       ld bc,100               ; clipped at every edge of the view
;       call spr_move
;   main: ...
;       call fr_begin
;       call spr_frame          ; XOR objects and particles off, the
;       call db_end             ; background's changes, the sprites,
;       ...                     ; XOR objects and particles on again
;       ld a,(elapsed)
;       call anim_tick          ; animations and particles move on
;       ld a,(elapsed)
;       call pt_tick
;
; Frames. A Sprites 2 frame is Kit 1's table of 8 copy pointers (one per
; x & 7; a 4-shift set lists each copy twice) and an 8-byte header:
;   +0  dw copy0 .. copy7   each copy: H lines of W (mask, data) pairs,
;                           top line first, mask 1 = transparent
;   +16 db W                bytes a line (2-7); + FH_NARROW: copy 0 has
;                           W - 1 (the unshifted copy needs no spill byte)
;   +17 db H                lines (1-255)
;   +18 db hx, hy           the hotspot (spr_move's point) from the
;                           image's top-left
;   +20 db bx, by, bw, bh   the hitbox: offsets from the hotspot (i8) and
;                           size (collide.asm)
; The image is (W - 1) x 8 pixels wide (zx-gfx pads it with transparent
; pixels). ferrite_games::assets::sprite2_frame_asm writes frames;
; mirrored frames are made at build time (zx_gfx::Sprite::flip_h) or,
; with SPR_MIRROR 1, at run time (spr_flip: the bytes are reversed
; through a table, about twice as slow to draw).
; A slot becomes a Sprites 2 slot (SPR_V2 in S_FLAGS) through spr_move,
; spr_image or anim_play: its hotspot is at x, y in spr_ext (i16) and
; S_GFX is a frame with the header. A slot set the Kit 1 way (spr_set)
; is drawn from S_X, S_Y (its top-left) with a Kit 1 frame (3 bytes x 16
; lines), clipped like the others.
;
; Drawing. spr_render (spr2_render here) erases every sprite from the
; tile map (bg_lines) and then draws them all, as Kit 1 does double
; buffered; each draws only what is inside the view (spr_view: byte
; columns left-right, lines top-bottom, the whole screen by default).
; A sprite colours the cells its image covers (exactly, not Kit 1's
; fixed 3 x 3), through the owner maps as in Kit 1. The blit reads the
; graphic with POP and leaves interrupts on: the Kit's ISR (core.asm,
; with SPR_EXT) runs on its own stack and puts back the two bytes the
; CPU pushed, from DE, which always holds the word the blit popped last.
; No interrupt is lost and no graphic is changed.
;
; Larger frames (K10's scaled road objects, up to 64 lines and 48
; pixels): H is a whole byte and the clipping works in bytes and lines
; of any size; only the blit's unrolled loop (7 bytes a line, 6 passed)
; bounds W.
;
;@ module sprites2 uses core util bg sprites
;@ config SPR_EXT 1
;@ config SPR_MIRROR 0
;@ config SPR_ISTACK_SIZE 128
;@ config XO_MAX 8
;@ config PT_MAX 24
;@ config PT_LIFE 20
;@ reserve SPR_XTAB 32*SPR_SLOTS page fast
;@ reserve SPR2_VARS 64 fast
;@ reserve SPR_ISTACK SPR_ISTACK_SIZE fast
;@ reserve SPR_MIRTAB 256*SPR_MIRROR page fast
;@ reserve XO_TAB 16*XO_MAX fast
;@ reserve PT_TAB 16*PT_MAX align 16 fast
; =====================================================================
        assert SPR_SLOTS*32 <= 256
        assert XO_MAX >= 1 && XO_MAX <= 16
        assert PT_MAX >= 1 && PT_MAX <= 64
        assert (PT_TAB & 15) == 0

;@ struct sprite_ext 32
;@   field x:i16 @X_X
;@   field y:i16 @X_Y
;@   field anim:ptr<const anim_step> @X_ANIM readonly by anim_play
;@   field step:ptr<const anim_step> @X_STEP readonly by anim_tick
;@   field time:u8 @X_TIME readonly by anim_tick
;@   field event:u8 @X_EVENT readonly by anim_tick
;@   field owner:u8 @X_OWNER
;@ struct frame_header 8
;@   field w:u8 @0
;@   field h:u8 @1
;@   field hot_x:u8 @2
;@   field hot_y:u8 @3
;@   field box_x:i8 @4
;@   field box_y:i8 @5
;@   field box_w:u8 @6
;@   field box_h:u8 @7
;@ struct anim_step 3
;@   field frame:ptr @0
;@   field arg:u8 @2
;@ struct spr_view_rect 4
;@   field left:u8 @0
;@   field right:u8 @1
;@   field top:u8 @2
;@   field bottom:u8 @3
;@ var spr_ext:sprite_ext[SPR_SLOTS]
;@ var spr_clip:spr_view_rect
;@ const SPR_V2
;@ const SPR_FLIPPED
;@ const FRAME_HDR
;@ const FH_NARROW
;@ const ANIM_END
;@ const ANIM_GOTO
;@ const ANIM_EVENT
;@ const ANIM_HIDE
SPR_V2      equ 32              ; S_FLAGS: a Sprites 2 slot
SPR_FLIPPED equ 128             ; S_FLAGS: mirrored at run time (SPR_MIRROR)
FRAME_HDR   equ 16              ; the header's offset in a frame
FH_W        equ 16
FH_H        equ 17
FH_HX       equ 18
FH_HY       equ 19
FH_BX       equ 20
FH_BY       equ 21
FH_BW       equ 22
FH_BH       equ 23
FH_NARROW   equ 128             ; in FH_W: copy 0 is one byte narrower
ANIM_END    equ 0               ; animation commands (dw cmd, db arg): stop
ANIM_GOTO   equ 1               ;   go to step arg (0 = the first)
ANIM_EVENT  equ 2               ;   the slot's event = arg, go on
ANIM_HIDE   equ 3               ;   hide the sprite, stop
spr_ext     equ SPR_XTAB

; The extension record: SPR_XTAB + the slot's low byte (32 a slot).
X_X         equ 0               ; word: x of the hotspot (i16)
X_Y         equ 2               ; word: y
X_ANIM      equ 4               ; word: the animation playing (0: none)
X_STEP      equ 6               ; word: its next step
X_TIME      equ 8               ; frames left on the frame shown
X_EVENT     equ 9               ; the last ANIM_EVENT's arg (the game clears it)
X_OWNER     equ 10              ; the game's (actor.asm: the actor's number + 1)
X_C0        equ 11              ; cells painted on screen 0: col, row,
X_C1        equ 15              ;   cols, rows (0: none); screen 1
X_DCOL      equ 19              ; this frame: leftmost byte column drawn,
X_DLINE     equ 20              ;   first line,
X_DCOLS     equ 21              ;   bytes a line (0: nothing to draw),
X_DLINES    equ 22              ;   lines,
X_DSRC      equ 23              ;   word: the first pair to POP,
X_DSKIP     equ 25              ;   pairs passed between lines,
X_DMIR      equ 26              ;   1: mirrored (written right to left)
X_CC        equ 27              ;   the cells it colours: col, row, cols, rows
; Kit 1's per-screen records (S_X0..S_G1, slot +8..+15) hold, for every
; slot drawn here, the rectangle drawn on each screen: column, line,
; columns, lines (+8 screen 0, +12 screen 1).

spr_clip    equ SPR2_VARS+0     ; 4: left, right (byte columns), top, bottom (lines)
spr2_sp     equ SPR2_VARS+4     ; word: SP while a blit reads with POP
spr2_rec    equ SPR2_VARS+8     ; the draw screen's record offset (8 / 12)
spr2_cell   equ SPR2_VARS+9     ; X_C0 / X_C1
P_LEFT      equ SPR2_VARS+10    ; word: the image's left (i16)
P_TOP       equ SPR2_VARS+12    ; word: its top
P_W         equ SPR2_VARS+14    ; bytes a line of the copy drawn
P_H         equ SPR2_VARS+15    ; lines
P_WB        equ SPR2_VARS+16    ; bytes of the image (W - 1)
P_NAR       equ SPR2_VARS+17    ; FH_W as stored
P_MIR       equ SPR2_VARS+18    ; 1: mirrored
P_SKT       equ SPR2_VARS+19    ; lines cut at the top
P_C0        equ SPR2_VARS+20    ; word: the copy's first column (i16)
P_L0        equ SPR2_VARS+22    ; first line drawn
P_LN        equ SPR2_VARS+23    ; lines drawn
P_CPY       equ SPR2_VARS+24    ; word: the copy
B_V         equ SPR2_VARS+26    ; the blit: bytes a line,
B_N         equ SPR2_VARS+27    ;   lines,
B_SRC       equ SPR2_VARS+28    ;   word: the first pair,
B_SKIP      equ SPR2_VARS+30    ;   pairs passed between lines,
B_MIR       equ SPR2_VARS+31    ;   mirrored
pt_seed     equ SPR2_VARS+32    ; pt_burst's next direction
XT_SRC      equ SPR2_VARS+34    ; word: spr_xor8's first line
XT_X        equ SPR2_VARS+36    ; its x,
XT_N        equ SPR2_VARS+37    ;   lines,
XT_L        equ SPR2_VARS+38    ;   first line
P_CC        equ SPR2_VARS+42    ; the cells' first column,
P_CCN       equ SPR2_VARS+43    ;   columns
B_SCR       equ SPR2_VARS+44    ; word: the blit's screen address
XV0         equ SPR2_VARS+46    ; 4: the view screen 0's XOR objects were drawn in,
XV1         equ SPR2_VARS+50    ;   screen 1's
XT_VIEW     equ SPR2_VARS+54    ; 4: the view, aside while they come off
        assert (X_DCOLS | 8) == X_CC+2 && P_H == P_W+1

; ---------------------------------------------------------------------
; spr2_clear (internal: spr_clear's end): every extension record
; cleared, the view the whole screen, no XOR objects or particles (the
; bursts' directions from the start again: a new game, or a replay of
; one, bursts the same), the mirror table built (SPR_MIRROR).
;@ spr2_clear()
;@   clobbers AF BC DE HL
;@   stack 2
;@   internal
; ---------------------------------------------------------------------
spr2_clear:
        xor a
        ld (pt_seed),a
        ld hl,SPR_XTAB
        ld bc,32*SPR_SLOTS
        xor a
        call memset
        ld hl,spr_clip
        ld (hl),0
        inc hl
        ld (hl),32
        inc hl
        ld (hl),0
        inc hl
        ld (hl),192
        ld hl,spr_clip          ; the views the XOR objects were drawn in
        ld de,XV0
        ld bc,4
        ldir
        ld hl,spr_clip
        ld c,4
        ldir
        ld hl,XO_TAB
        ld bc,16*XO_MAX
        xor a
        call memset
        ld hl,PT_TAB
        ld bc,16*PT_MAX
        xor a
        IF SPR_MIRROR
        call memset
        ld hl,SPR_MIRTAB        ; SPR_MIRTAB + n: n with its bits reversed
.m:     ld a,l
        ld b,8
.mb:    rra
        rl c
        djnz .mb
        ld (hl),c
        inc l
        jr nz,.m
        ret
        ELSE
        jp memset
        ENDIF

; ---------------------------------------------------------------------
; spr_move: show slot with its hotspot at x, y (pixels); anywhere, only
; what is inside the view is drawn.
;@ spr_move(A=slot:u8, DE=x:i16, BC=y:i16)
;@   clobbers AF HL
;@   inline 24
;@   cost 113
; ---------------------------------------------------------------------
spr_move:
        rrca
        rrca
        rrca
        ld l,a
        ld h,SPR_XTAB/256
        ld (hl),e
        inc l
        ld (hl),d
        inc l
        ld (hl),c
        inc l
        ld (hl),b
        ld h,SPR_TAB/256
        dec l
        dec l
        dec l
        ld a,(hl)
        or SPR_V2+1             ; shown, a Sprites 2 slot
        ld (hl),a
        ret

; ---------------------------------------------------------------------
; spr_image: slot shows this frame (and stops its animation).
;@ spr_image(A=slot:u8, DE=frame:ptr)
;@   clobbers AF HL
;@   cost 142
; ---------------------------------------------------------------------
spr_image:
        rrca
        rrca
        rrca
        or X_ANIM
        ld l,a
        ld h,SPR_XTAB/256
        xor a
        ld (hl),a               ; no animation
        inc l
        ld (hl),a
        ld a,l
        and $E0
        ld l,a
        ld h,SPR_TAB/256
; spr2_gfx (internal): slot L's frame = DE, a Sprites 2 slot.
;@ spr2_gfx(L=slot_off:u8, DE=frame:ptr)
;@   clobbers AF HL
;@   cost 72
;@   internal
spr2_gfx:
        ld h,SPR_TAB/256
        ld a,(hl)
        or SPR_V2
        ld (hl),a
        inc l
        inc l
        inc l                   ; S_GFX
        ld (hl),e
        inc l
        ld (hl),d
        ret

; ---------------------------------------------------------------------
; spr_ink: slot's cells show its colour (ink, BRIGHT) on their own paper:
; Kit 1's spr_paint with SPR_OWN_INK.
;@ spr_ink(A=slot:u8, E=colour:u8)
;@   clobbers AF HL
;@   cost 77..123
; ---------------------------------------------------------------------
spr_ink:
        rrca
        rrca
        rrca
        or S_AND
        ld l,a
        ld h,SPR_TAB/256
        ld a,(hl)
        cp $F8
        jr nz,.ch
        inc l
        ld a,(hl)
        cp e
        ret z
        dec l
.ch:    ld (hl),$F8
        inc l
        ld (hl),e
        ld a,l
        and $E0
        ld l,a
        ld a,(hl)
        or %00011000            ; repaint on both screens
        ld (hl),a
        ret

; ---------------------------------------------------------------------
; spr_flip: slot is drawn mirrored left to right (on 1) or not (0). Needs
; SPR_MIRROR 1; without it the call is ignored.
;@ spr_flip(A=slot:u8, E=mirrored:u8)
;@   clobbers AF HL
;@   cost 54..76
; ---------------------------------------------------------------------
spr_flip:
        rrca
        rrca
        rrca
        ld l,a
        ld h,SPR_TAB/256
        ld a,(hl)
        and $FF-SPR_FLIPPED
        IF SPR_MIRROR
        bit 0,e
        jr z,.n
        or SPR_FLIPPED
.n:
        ENDIF
        ld (hl),a
        ret

; ---------------------------------------------------------------------
; spr_view: sprites, XOR objects and particles are drawn only in byte
; columns left .. right - 1 and lines top .. bottom - 1 (spr_clear: the
; whole screen). Keep top and bottom on cell rows when sprites colour.
;@ spr_view(A=left:u8, E=right:u8, C=top:u8, B=bottom:u8)
;@   clobbers HL
;@   cost 66
;@   requires left < right <= 32, top < bottom <= 192
; ---------------------------------------------------------------------
spr_view:
        ld hl,spr_clip
        ld (hl),a
        inc hl
        ld (hl),e
        inc hl
        ld (hl),c
        inc hl
        ld (hl),b
        ret

; ---------------------------------------------------------------------
; spr_frame: a frame's sprite work, between fr_begin (or db_begin) and
; db_end: XOR objects and particles off the draw screen, the background's
; changes (bg_apply), the sprites (spr_render), XOR objects and particles
; on again.
;@ spr_frame()
;@   clobbers AF AF' BC DE HL IX
;@   stack 16
;@   requires between db_begin and db_end
; ---------------------------------------------------------------------
spr_frame:
        call spr2_xor_off
        call bg_apply
        call spr2_render
        jp spr2_xor_on

; ---------------------------------------------------------------------
; spr2_render (internal: spr_render with SPR_EXT). Each slot's visible
; rectangle is worked out (spr2_place) and the slots sorted by top line
; (old or new); all are erased (the tile map redrawn under the
; rectangle the screen shows; cells they leave go back to ATTRBG), then
; all drawn (the rectangle recorded, the graphic blitted, the cells
; coloured when they changed).
;@ spr2_render()
;@   clobbers AF BC DE HL IX
;@   stack 14
;@   requires between db_begin and db_end, after bg_apply
;@   internal
; ---------------------------------------------------------------------
spr2_render:
        ld a,(draw_buf)
        or a
        ld a,2
        ld bc,8*256+X_C0
        jr z,.s0
        ld a,4
        ld bc,12*256+X_C1
.s0:    ld (spr_dbit),a
        add a,a
        add a,a
        ld (spr_rbit),a
        ld a,b
        ld (spr2_rec),a
        ld a,c
        ld (spr2_cell),a
        ; each slot: where it goes now, its key (the top line of the old
        ; or the new rectangle; $FF: nothing to do)
        ld ix,SPR_TAB
        ld b,SPR_SLOTS
.key:   push bc
        ld e,$FF
        ld a,(spr_dbit)
        and (ix+S_FLAGS)
        jr z,.new
        call spr2_rec_hl        ; drawn here: the old rectangle's line
        inc l
        ld e,(hl)
        jr .k1
.new:   bit 0,(ix+S_FLAGS)      ; shown, not on this screen yet: colour it
        jr z,.k1
        ld a,(spr_rbit)
        or (ix+S_FLAGS)
        ld (ix+S_FLAGS),a
.k1:    push de
        call spr2_place
        pop de
        ld a,ixl
        or X_DCOLS
        ld l,a
        ld h,SPR_XTAB/256
        ld a,(hl)
        or a
        jr z,.k2                ; nothing to draw
        dec l
        ld a,(hl)               ; X_DLINE
        cp e
        jr nc,.k2
        ld e,a
.k2:    bit 0,(ix+S_FLAGS)      ; shown: to be drawn even when out of view
        jr z,.k3                ; (its cells, its record)
        ld a,e
        inc a
        jr nz,.k3
        dec e                   ; $FE
.k3:    ld (ix+S_KEY),e
        ld de,SPR_SIZE
        add ix,de
        pop bc
        djnz .key
        call spr_sort
        ld hl,spr_order         ; erase all
.t1:    ld a,(hl)
        ld ixl,a
        ld a,SPR_TAB/256
        ld ixh,a
        ld a,(ix+S_KEY)
        inc a
        jr z,.t1end
        push hl
        call spr2_erase
        pop hl
        inc l
        ld a,l
        cp (spr_order+SPR_SLOTS)&255
        jr nz,.t1
.t1end: ld hl,spr_order         ; then draw all
.t2:    ld a,(hl)
        ld ixl,a
        ld a,SPR_TAB/256
        ld ixh,a
        ld a,(ix+S_KEY)
        inc a
        ret z
        push hl
        call spr2_draw
        pop hl
        inc l
        ld a,l
        cp (spr_order+SPR_SLOTS)&255
        jr nz,.t2
        ret

; spr2_rec_hl (internal): HL = slot IX's record of the draw screen (col,
; line, cols, lines).
;@ spr2_rec_hl(IX=slot_ptr:ptr<sprite>) -> HL=record:ptr
;@   clobbers AF
;@   cost 47
;@   pure
;@   internal
spr2_rec_hl:
        ld a,(spr2_rec)
        add a,ixl
        ld l,a
        ld a,ixh
        ld h,a
        ret

; spr2_cells (internal): HL = the cells slot IX painted on the draw
; screen (col, row, cols, rows).
;@ spr2_cells(IX=slot_ptr:ptr<sprite>) -> HL=cells:ptr
;@   clobbers AF
;@   cost 42
;@   pure
;@   internal
spr2_cells:
        ld a,(spr2_cell)
        or ixl
        ld l,a
        ld h,SPR_XTAB/256
        ret

; spr2_erase (internal): slot IX off the draw screen: the background
; under the rectangle drawn there; the cells it painted back to ATTRBG
; when it no longer colours the same ones (or is hidden). Keeps IX.
;@ spr2_erase(IX=slot_ptr:ptr<sprite>)
;@   clobbers AF BC DE HL
;@   stack 10
;@   internal
spr2_erase:
        ld a,(spr_dbit)
        and (ix+S_FLAGS)
        ret z                   ; not drawn on this screen
        call spr2_rec_hl
        ld b,(hl)               ; column, line, columns, lines
        inc l
        ld c,(hl)
        inc l
        ld d,(hl)
        inc l
        ld e,(hl)
        ld a,d
        or a
        call nz,bg_lines        ; (columns 0: nothing was drawn)
        bit 0,(ix+S_FLAGS)
        jr nz,.cmp0
        ld a,(spr_dbit)         ; hidden: drawn here no more
        cpl
        and (ix+S_FLAGS)
        ld (ix+S_FLAGS),a
        jr .diff
.cmp0:  call spr2_cells         ; the cells painted here against the
        ld d,h                  ; ones it colours now
        ld a,ixl
        or X_CC
        ld e,a
        ld b,4
.cmp:   ld a,(de)
        cp (hl)
        jr nz,.diff
        inc l
        inc e
        djnz .cmp
        ret                     ; the same cells
.diff:  ld a,(spr_rbit)         ; colour the new ones when drawn
        or (ix+S_FLAGS)
        ld (ix+S_FLAGS),a
        call spr2_cells
        ld b,(hl)
        inc l
        ld c,(hl)
        inc l
        ld d,(hl)
        inc l
        ld e,(hl)
        xor a
        ld (hl),a               ; none painted now
        dec l
        ld (hl),a
        or d
        ret z
        xor a
        or e
        ret z
        jp spr_unpaint

; spr2_draw (internal): slot IX on the draw screen: its rectangle
; recorded, the graphic blitted, the cells coloured if they changed.
; Keeps IX.
;@ spr2_draw(IX=slot_ptr:ptr<sprite>)
;@   clobbers AF BC DE HL
;@   stack 6
;@   sp guarded 2
;@   internal
spr2_draw:
        bit 0,(ix+S_FLAGS)
        ret z
        ld a,(spr_dbit)         ; drawn here (perhaps nothing: off view)
        or (ix+S_FLAGS)
        ld (ix+S_FLAGS),a
        call spr2_rec_hl
        ex de,hl
        ld a,ixl
        or X_DCOL
        ld l,a
        ld h,SPR_XTAB/256
        ld bc,4
        ldir                    ; the record: col, line, cols, lines
        dec e
        dec e
        ld a,(de)               ; cols
        or a
        call nz,spr2_blit
        ld a,(spr_rbit)         ; colour it?
        and (ix+S_FLAGS)
        ret z
        cpl
        and (ix+S_FLAGS)
        ld (ix+S_FLAGS),a
        call spr2_cells
        ex de,hl
        ld a,ixl
        or X_CC
        ld l,a
        ld h,SPR_XTAB/256
        ld bc,4
        ldir                    ; painted = wanted
        dec l
        ld e,(hl)
        dec l
        ld d,(hl)
        dec l
        ld c,(hl)
        dec l
        ld b,(hl)
        xor a
        or d
        ret z
        xor a
        or e
        ret z
        jp spr_colour

; ---------------------------------------------------------------------
; spr2_place (internal): slot IX's rectangle on the screen this frame:
; X_DCOL .. X_DMIR (X_DCOLS 0: nothing to draw: hidden or out of view)
; and the cells it colours (X_CC). Keeps IX.
;@ spr2_place(IX=slot_ptr:ptr<sprite>)
;@   clobbers AF BC DE HL
;@   stack 2
;@   internal
; ---------------------------------------------------------------------
spr2_place:
        ld a,ixl
        or X_DCOLS
        ld l,a
        ld h,SPR_XTAB/256
        xor a
        ld (hl),a               ; nothing to draw yet
        set 3,l                 ; (X_CC + 2)
        ld (hl),a               ; no cells
        inc l
        ld (hl),a
        bit 0,(ix+S_FLAGS)
        ret z
        ld (P_MIR),a
        ld (P_NAR),a
        bit 5,(ix+S_FLAGS)      ; SPR_V2
        jr nz,.ext
        ld l,(ix+S_X)           ; a Kit 1 slot: S_X, S_Y its top-left, 3 x 16
        ld h,a
        ld (P_LEFT),hl
        ld l,(ix+S_Y)
        ld (P_TOP),hl
        ld hl,16*256+3
        ld (P_W),hl             ; P_W 3, P_H 16
        ld a,2
        ld (P_WB),a
        jr .copy
.ext:   ld l,(ix+S_GFX)
        ld h,(ix+S_GFX+1)
        ld de,FH_W
        add hl,de
        ld a,(hl)
        ld (P_NAR),a
        and $7F
        ld (P_W),a
        dec a
        ld (P_WB),a
        inc hl
        ld a,(hl)
        ld (P_H),a
        inc hl
        ld c,(hl)               ; hx
        inc hl
        ld b,(hl)               ; hy
        IF SPR_MIRROR
        bit 7,(ix+S_FLAGS)
        jr z,.nm
        ld a,1
        ld (P_MIR),a
        ld a,(P_WB)
        add a,a
        add a,a
        add a,a
        dec a
        sub c
        ld c,a                  ; mirrored: hx = 8 wb - 1 - hx
.nm:
        ENDIF
        ld a,ixl                ; left = x - hx, top = y - hy
        ld l,a
        ld h,SPR_XTAB/256
        ld e,(hl)
        inc l
        ld d,(hl)
        inc l
        push hl
        ex de,hl
        ld a,b
        ld b,0
        or a
        sbc hl,bc
        ld (P_LEFT),hl
        pop hl
        ld e,(hl)
        inc l
        ld d,(hl)
        ex de,hl
        ld c,a
        or a
        sbc hl,bc
        ld (P_TOP),hl
.copy:  ld a,(P_LEFT)           ; the copy: x & 7 (mirrored: -x & 7)
        and 7
        ld b,0                  ; B = the copy's column, from left >> 3
        ld hl,P_MIR
        bit 0,(hl)
        jr z,.cp1
        neg
        and 7
.cp1:   ld l,(ix+S_GFX)         ; the copy: frame + 2 x copy
        ld h,(ix+S_GFX+1)
        push hl
        add a,a
        add a,l
        ld l,a
        jr nc,.cp3
        inc h
.cp3:   ld e,(hl)
        inc hl
        ld d,(hl)
        ld (P_CPY),de
        pop hl                  ; the unshifted copy (the table's first:
        ld a,(hl)               ; 4-shift sets list it for x & 7 = 1 too)?
        cp e
        jr nz,.cp5
        inc hl
        ld a,(hl)
        cp d
        jr nz,.cp5
        ld hl,P_NAR             ; one byte narrower?
        bit 7,(hl)
        jr z,.cp0
        ld hl,P_W
        dec (hl)
        jr .cp5
.cp0:   ld hl,P_MIR             ; mirrored full copy 0: its blank byte
        bit 0,(hl)              ; comes first, a column to the left
        jr z,.cp5
        dec b
.cp5:   ld hl,(P_LEFT)
        call .sr3
        ld a,b
        or a
        jr z,.cp4
        dec hl
.cp4:   ld (P_C0),hl
        ; all of it in the view (most sprites, most frames)?
        ld a,h
        or a
        jr nz,.clip             ; column below 0 or past 255
        ld de,(spr_clip)        ; E = left, D = right
        ld a,l
        cp e
        jr c,.clip
        ld a,(P_W)
        add a,l
        jr c,.clip
        cp d
        jr z,.cin
        jr nc,.clip
.cin:   ld hl,(P_TOP)
        ld a,h
        or a
        jr nz,.clip
        ld de,(spr_clip+2)      ; E = top, D = bottom
        ld a,l
        cp e
        jr c,.clip
        ld a,(P_H)
        add a,l
        jr c,.clip
        cp d
        jr z,.all
        jr nc,.clip
.all:   ld a,ixl                ; the whole copy, from its first pair
        or X_DCOL
        ld l,a
        ld h,SPR_XTAB/256
        ld a,(P_C0)
        ld c,a                  ; C = the first column
        ld (hl),a               ; X_DCOL
        inc l
        ld a,(P_TOP)
        ld b,a                  ; B = the top line
        ld (hl),a               ; X_DLINE
        inc l
        ld de,(P_W)             ; E = W, D = H
        ld (hl),e               ; X_DCOLS
        inc l
        ld (hl),d               ; X_DLINES
        inc l
        push de
        ld de,(P_CPY)
        ld (hl),e               ; X_DSRC
        inc l
        ld (hl),d
        inc l
        ld (hl),0               ; X_DSKIP
        inc l
        ld a,(P_MIR)
        ld (hl),a               ; X_DMIR
        inc l
        pop de
        ld (hl),c               ; X_CC: the copy's columns,
        inc l
        ld a,b
        rrca
        rrca
        rrca
        and $1F
        ld (hl),a               ;   the rows of its lines
        inc l
        ld (hl),e
        inc l
        ld a,b
        and 7
        dec d
        add a,d
        rra
        srl a
        srl a
        inc a
        ld (hl),a
        ret
.clip:  ; lines: top .. top + H - 1 in the view
        ld hl,(P_TOP)
        ld a,(P_H)
        ld de,(spr_clip+2)      ; E = top, D = bottom
        call spr2_clip1
        ret c
        ld a,l
        ld (P_L0),a
        ld a,c
        ld (P_LN),a
        ld a,b
        ld (P_SKT),a
        ; columns: c0 .. c0 + W - 1 in the view
        ld hl,(P_C0)
        ld a,(P_W)
        ld de,(spr_clip)        ; E = left, D = right
        call spr2_clip1
        ret c
        ld a,l                  ; L = first column, B = cut, C = bytes:
        ld (P_CC),a             ; the cells' columns too
        ld a,c
        ld (P_CCN),a
        ld a,(P_MIR)
        or a
        jr z,.h1
        ld a,(P_W)              ; mirrored, right to left: the pairs
        sub b                   ; passed = W - cut - bytes
        sub c
        ld b,a
.h1:    push hl
        ld hl,0                 ; source: copy + 2 (skipped lines x W + B)
        ld a,(P_SKT)
        or a
        jr z,.h3
        ld e,a
        ld d,h
        ld a,(P_W)
.h2:    add hl,de
        dec a
        jr nz,.h2
.h3:    ld e,b
        ld d,0
        add hl,de
        add hl,hl
        ld de,(P_CPY)
        add hl,de
        ex de,hl                ; DE = the first pair
        pop hl
        ld a,ixl
        or X_DCOL
        ld h,l
        ld l,a
        ld a,h
        ld h,SPR_XTAB/256
        ld (hl),a               ; X_DCOL
        inc l
        ld a,(P_L0)
        ld (hl),a               ; X_DLINE
        inc l
        ld (hl),c               ; X_DCOLS
        inc l
        ld a,(P_LN)
        ld (hl),a               ; X_DLINES
        inc l
        ld (hl),e               ; X_DSRC
        inc l
        ld (hl),d
        inc l
        ld a,(P_W)
        sub c
        ld (hl),a               ; X_DSKIP
        inc l
        ld a,(P_MIR)
        ld (hl),a               ; X_DMIR
        ; the cells it colours: the columns of the copy drawn, the rows
        ; of its lines, in the view
        ld a,(P_TOP)
        and 7
        ld c,a
        ld a,(P_H)
        dec a
        add a,c
        rra
        srl a
        srl a
        inc a                   ; rows
        push af
        ld a,(spr_clip+2)
        rrca
        rrca
        rrca
        and $1F
        ld e,a
        ld a,(spr_clip+3)
        add a,7
        rrca
        rrca
        rrca
        and $1F
        ld d,a
        pop af
        ld hl,(P_TOP)
        call .sr3
        call spr2_clip1
        ret c
        ld b,l
        ld a,ixl
        or X_CC
        ld l,a
        ld h,SPR_XTAB/256
        ld a,(P_CC)
        ld (hl),a
        inc l
        ld (hl),b
        inc l
        ld a,(P_CCN)
        ld (hl),a
        inc l
        ld (hl),c
        ret
.sr3:   sra h                   ; HL >> 3, signed
        rr l
        sra h
        rr l
        sra h
        rr l
        ret

; spr2_clip1 (internal): a span from HL (i16), A long (1-255), within
; E (first) .. D (last + 1). Carry: none of it inside; else L = its
; first place inside, B = how many were cut at the start, C = how many
; are inside.
;@ spr2_clip1(HL=start:i16, A=length:u8, E=low:u8, D=high:u8) -> L=first:u8, B=cut:u8, C=count:u8
;@   clobbers AF H
;@   cost 60..162
;@   pure
;@   internal
spr2_clip1:
        ld c,a
        ld b,0
        bit 7,h
        jr nz,.neg
        ld a,h
        or a
        jr nz,.none             ; 256 or more
        ld a,l
        cp e
        jr nc,.in
        ld a,e                  ; cut = low - start
        sub l
        jr .cut
.neg:   inc h
        jr nz,.none             ; below -256
        xor a
        sub l                   ; -start (L 0: 256)
        jr z,.none
        add a,e
        jr c,.none
.cut:   ld b,a
        ld a,c
        sub b
        jr c,.none
        jr z,.none
        ld c,a
        ld l,e
.in:    ld a,d                  ; room left
        sub l
        jr c,.none
        jr z,.none
        cp c
        ret nc
        ld c,a
        or a
        ret
.none:  scf
        ret

; ---------------------------------------------------------------------
; spr2_blit (internal): draw slot IX's rectangle (spr2_place's X_D*)
; on the draw screen, screen = (screen AND mask) OR data a pair. SP walks
; the graphic with POP and interrupts stay on: DE always holds the word
; popped last, which the Kit's ISR (SPR_EXT) puts back over its CPU
; push. Keeps IX.
;   Cost (measured on the flat Z80, ferrite-games tests/kit4.rs): 635 T
;   + 36 T a screen byte + 64-65 T a line (+ 10 T a pair passed at a cut
;   side); a byte is (w/8 + 1) x h at a shifted position, (w/8) x h at
;   shift 0: 16 x 16 unclipped 3,391 T shifted, 2,815 T at shift 0.
;   Mirrored (SPR_MIRROR): 71 T a byte.
;@ spr2_blit(IX=slot_ptr:ptr<sprite>)
;@   clobbers AF BC DE HL
;@   cost 620..720 + 36 per byte + 64..65 per line
;@   stack 2
;@   sp guarded 2
;@   internal
; ---------------------------------------------------------------------
;@ patch spr2_blit.line -> spr2_blit.v7 spr2_blit.v6 spr2_blit.v5 spr2_blit.v4 spr2_blit.v3 spr2_blit.v2 spr2_blit.v1
;@ patch spr2_blit.lj -> spr2_blit.k0 spr2_blit.k1 spr2_blit.k2 spr2_blit.k3 spr2_blit.k4 spr2_blit.k5 spr2_blit.k6
spr2_blit:
        ld a,ixl
        or X_DCOL
        ld l,a
        ld h,SPR_XTAB/256
        ld c,(hl)               ; column
        inc l
        ld b,(hl)               ; line
        inc l
        ld a,(hl)
        ld (B_V),a
        inc l
        ld a,(hl)
        ld (B_N),a
        inc l
        ld e,(hl)
        inc l
        ld d,(hl)
        ld (B_SRC),de
        inc l
        ld a,(hl)
        ld (B_SKIP),a
        inc l
        ld a,(hl)
        ld (B_MIR),a
        IF SPR_MIRROR
        or a
        jr z,.r
        ld a,(B_V)              ; mirrored: written from the rightmost
        dec a                   ; column
        add a,c
        ld c,a
        call spr2_scr
        jp spr2_mblit
.r:
        ENDIF
        call spr2_scr           ; HL = the screen address
        push hl
        ld a,(B_SKIP)           ; enter the pops at 6 - skip
        cpl
        add a,7
        ld e,a
        ld d,0
        ld hl,.ls
        add hl,de
        ld (.lj+1),hl
        ld a,(B_V)              ; and the bytes at (7 - v) x 6
        cpl
        add a,8
        ld e,a
        add a,a
        add a,e
        add a,a
        ld e,a
        ld hl,.lb
        add hl,de
        ld (.line+1),hl
        pop hl
        ld c,l                  ; C = the line's start
        ld a,(B_N)
        ld b,a
        ld (spr2_sp),sp
        ld (B_SCR),hl
        ld hl,(B_SRC)           ; DE = the word below the first pair:
        dec hl                  ; an interrupt from LD SP on puts back
        ld d,(hl)               ; what was there
        dec hl
        ld e,(hl)
        inc hl
        inc hl
        ld sp,hl
        ld hl,(B_SCR)
.line:
        jp .lb                  ; (patched)
.lb:
.v7:    pop de
        ld a,(hl)
        and e
        or d
        ld (hl),a
        inc l
.v6:    pop de
        ld a,(hl)
        and e
        or d
        ld (hl),a
        inc l
.v5:    pop de
        ld a,(hl)
        and e
        or d
        ld (hl),a
        inc l
.v4:    pop de
        ld a,(hl)
        and e
        or d
        ld (hl),a
        inc l
.v3:    pop de
        ld a,(hl)
        and e
        or d
        ld (hl),a
        inc l
.v2:    pop de
        ld a,(hl)
        and e
        or d
        ld (hl),a
        inc l
.v1:    pop de
        ld a,(hl)
        and e
        or d
        ld (hl),a
        inc l
.lj:
        jp .ls                  ; (patched)
.ls:
.k0:
        pop de
.k1:
        pop de
.k2:
        pop de
.k3:
        pop de
.k4:
        pop de
.k5:
        pop de
.k6:
        inc h
        ld a,h
        and 7
        jr z,.cross
        ld l,c
        djnz .line
        ld sp,(spr2_sp)
        ret
.cross: ld a,c                  ; a new character row
        add a,32
        ld c,a
        ld l,a
        jr c,.third
        ld a,h
        sub 8
        ld h,a
.third: djnz .line
        ld sp,(spr2_sp)
        ret

        IF SPR_MIRROR
; spr2_mblit (internal): spr2_blit mirrored: bytes right to left, each
; reversed through SPR_MIRTAB. HL = the screen address of the first
; line's rightmost byte.
;@ spr2_mblit(HL=which:ptr)
;@   clobbers AF BC DE HL
;@   stack 2
;@   sp guarded 2
;@   internal
;@ patch spr2_mblit.line -> spr2_mblit.v7 spr2_mblit.v6 spr2_mblit.v5 spr2_mblit.v4 spr2_mblit.v3 spr2_mblit.v2 spr2_mblit.v1
;@ patch spr2_mblit.mj -> spr2_mblit.k0 spr2_mblit.k1 spr2_mblit.k2 spr2_mblit.k3 spr2_mblit.k4 spr2_mblit.k5 spr2_mblit.k6
spr2_mblit:
        push hl
        ld a,(B_SKIP)
        cpl
        add a,7
        ld e,a
        ld d,0
        ld hl,.ms
        add hl,de
        ld (.mj+1),hl
        ld a,(B_V)
        cpl
        add a,8
        ld e,a
        add a,a
        add a,a
        add a,e
        add a,a                 ; (7 - v) x 10
        ld e,a
        ld hl,.mb
        add hl,de
        ld (.line+1),hl
        pop hl
        push ix
        ld a,(B_N)
        ld ixh,a                ; IXH = lines
        ld a,l
        ld ixl,a                ; IXL = the line's start
        ld b,SPR_MIRTAB/256
        ld (spr2_sp),sp
        ld (B_SCR),hl
        ld hl,(B_SRC)           ; DE = the word below the first pair:
        dec hl                  ; an interrupt from LD SP on puts back
        ld d,(hl)               ; what was there
        dec hl
        ld e,(hl)
        inc hl
        inc hl
        ld sp,hl
        ld hl,(B_SCR)
.line:
        jp .mb                  ; (patched)
.mb:
.v7:
        pop de
        ld c,e
        ld a,(bc)
        and (hl)
        ld (hl),a
        ld c,d
        ld a,(bc)
        or (hl)
        ld (hl),a
        dec l
.v6:
        pop de
        ld c,e
        ld a,(bc)
        and (hl)
        ld (hl),a
        ld c,d
        ld a,(bc)
        or (hl)
        ld (hl),a
        dec l
.v5:
        pop de
        ld c,e
        ld a,(bc)
        and (hl)
        ld (hl),a
        ld c,d
        ld a,(bc)
        or (hl)
        ld (hl),a
        dec l
.v4:
        pop de
        ld c,e
        ld a,(bc)
        and (hl)
        ld (hl),a
        ld c,d
        ld a,(bc)
        or (hl)
        ld (hl),a
        dec l
.v3:
        pop de
        ld c,e
        ld a,(bc)
        and (hl)
        ld (hl),a
        ld c,d
        ld a,(bc)
        or (hl)
        ld (hl),a
        dec l
.v2:
        pop de
        ld c,e
        ld a,(bc)
        and (hl)
        ld (hl),a
        ld c,d
        ld a,(bc)
        or (hl)
        ld (hl),a
        dec l
.v1:
        pop de
        ld c,e
        ld a,(bc)
        and (hl)
        ld (hl),a
        ld c,d
        ld a,(bc)
        or (hl)
        ld (hl),a
        dec l
.mj:
        jp .ms                  ; (patched)
.ms:
.k0:
        pop de
.k1:
        pop de
.k2:
        pop de
.k3:
        pop de
.k4:
        pop de
.k5:
        pop de
.k6:
        inc h
        ld a,h
        and 7
        jr z,.cross
        ld a,ixl
        ld l,a
        dec ixh
        jp nz,.line
        jr .end
.cross: ld a,ixl
        add a,32
        ld ixl,a
        ld l,a
        jr c,.third
        ld a,h
        sub 8
        ld h,a
.third: dec ixh
        jp nz,.line
.end:   ld sp,(spr2_sp)
        pop ix
        ret
        ENDIF

; spr2_scr (internal): HL = the address on the draw screen of line B,
; byte column C.
;@ spr2_scr(B=y:u8, C=col:u8) -> HL=addr:ptr
;@   clobbers AF
;@   cost 104
;@   pure
;@   internal
spr2_scr:
        ld a,b
        and 7
        ld h,a
        ld a,b
        rra
        rra
        rra
        and $18
        or h
        ld h,a
        ld a,(scr_hi)
        or h
        ld h,a
        ld a,b
        rla
        rla
        and $E0
        or c
        ld l,a
        ret

; =====================================================================
; Animations. An animation is a list of 3-byte steps (struct anim_step):
;       dw frame : db frames    show the frame this many frames (1-255)
;       dw ANIM_GOTO : db n     go on at step n (0 = the first)
;       dw ANIM_EVENT : db e    the slot's event field = e, go on
;       dw ANIM_END : db 0      stop on the frame shown
;       dw ANIM_HIDE : db 0     hide the sprite and stop
; (no frame is below $0100). zx_gfx::anim writes them from the studio's
; animation files (.anim).
; =====================================================================

; ---------------------------------------------------------------------
; anim_play: slot plays this animation from its first step (nothing
; changes if it is playing it already).
;@ anim_play(A=slot:u8, DE=anim:ptr<const anim_step>)
;@   clobbers AF BC DE HL
;@   stack 2
; ---------------------------------------------------------------------
anim_play:
        rrca
        rrca
        rrca
        or X_ANIM
        ld l,a
        ld h,SPR_XTAB/256
        ld a,(hl)
        cp e
        jr nz,.go
        inc l
        ld a,(hl)
        dec l
        cp d
        ret z
.go:    ld (hl),e
        inc l
        ld (hl),d
        inc l
        ld (hl),e               ; X_STEP
        inc l
        ld (hl),d
        inc l
        ld (hl),1               ; X_TIME: due now
        ld a,l
        and $E0
        ld l,a
        ld b,1
        jp anim_slot

; ---------------------------------------------------------------------
; anim_tick: every animation goes on by elapsed frames.
;@ anim_tick(A=elapsed:u8)
;@   clobbers AF B DE L
;@   stack 8
; ---------------------------------------------------------------------
anim_tick:
        ld b,a
        ld l,0
.s:     push hl
        push bc
        call anim_slot
        pop bc
        pop hl
        ld a,l
        add a,32
        ld l,a
        cp SPR_SLOTS*32&255
        jr nz,.s
        ret

; anim_slot (internal): slot L's animation (if any) goes on B frames.
;@ anim_slot(L=slot_off:u8, B=elapsed:u8)
;@   clobbers AF BC DE HL
;@   stack 2
;@   internal
anim_slot:
        ld h,SPR_XTAB/256
        ld a,l
        or X_ANIM+1
        ld l,a
        ld a,(hl)
        or a
        ret z                   ; no animation (none lives in page 0)
        ld a,l
        add a,X_TIME-X_ANIM-1
        ld l,a
        ld a,(hl)
        sub b
        jr z,.due
        jr c,.due
        ld (hl),a
        ret
.due:   ld c,a                  ; C = 0 or minus the frames over
        dec l
        dec l                   ; X_STEP
.next:  ld e,(hl)
        inc l
        ld d,(hl)
        dec l                   ; DE = the step
        ld a,(de)
        ld b,a                  ; B = its low byte
        inc de
        ld a,(de)
        inc de
        or a
        jr nz,.frame            ; a frame: high byte A
        ld a,(de)               ; a command, B: its arg
        inc de                  ; DE = the step after
        dec b
        jp m,.stop              ; ANIM_END
        jr z,.goto              ; ANIM_GOTO
        dec b
        jr z,.event             ; ANIM_EVENT
        ld a,l                  ; ANIM_HIDE
        and $E0
        ld l,a
        ld h,SPR_TAB/256
        res 0,(hl)
        ld h,SPR_XTAB/256
.stop:  ld a,l                  ; no animation any more
        and $E0
        or X_ANIM
        ld l,a
        xor a
        ld (hl),a
        inc l
        ld (hl),a
        ret
.event: ld b,a
        ld a,l
        add a,X_EVENT-X_STEP
        ld l,a
        ld (hl),b
        sub X_EVENT-X_STEP
        ld l,a
        jr .set
.goto:  ld b,a                  ; step n: anim + 3 n
        dec l
        dec l                   ; X_ANIM
        ld e,(hl)
        inc l
        ld d,(hl)
        inc l                   ; X_STEP
        ld a,b
        or a
        jr z,.set
.g1:    inc de
        inc de
        inc de
        djnz .g1
.set:   ld (hl),e               ; (a loop of commands alone would never
        inc l                   ; end: every animation shows a frame)
        ld (hl),d
        dec l
        jr .next
.frame: push af                 ; the frame's high byte
        ld a,(de)               ; its time
        inc de
        ld (hl),e               ; X_STEP: the step after
        inc l
        ld (hl),d
        inc l                   ; X_TIME = time - frames over, at least 1
        add a,c
        jr z,.t1
        bit 7,c
        jr z,.t0
        jr c,.t0
.t1:    ld a,1
.t0:    ld (hl),a
        ld a,l
        and $E0
        ld l,a
        pop af
        ld d,a
        ld e,b
        jp spr2_gfx

; =====================================================================
; XOR objects: up to XO_MAX small graphics (bullets) XORed over the
; screen, 8 pixels wide at any x, clipped to the view. A graphic is
;       db lines (1-32), dw the 8 copies (x & 7 = 0..7), the copies:
;       lines x 2 bytes each
; (ferrite_games::assets::xor8_asm writes them). XORing twice puts the
; screen back: spr_frame takes them off before the background and the
; sprites are drawn and puts them on after; each screen keeps its own
; record of where they are drawn.
; =====================================================================
;@ const XO_SIZE
XO_SIZE     equ 16
XO_FLAGS    equ 0               ; bit 0 shown, 1/2 drawn on screen 0/1
XO_X        equ 1
XO_Y        equ 2
XO_GFX      equ 3               ; word
XO_D0       equ 5               ; x, y, gfx drawn on screen 0
XO_D1       equ 9               ; and on screen 1

; ---------------------------------------------------------------------
; spr_xor8: XOR a graphic (8 pixels wide) at x, y on the draw screen
; now, clipped to the view; the same call again takes it off.
;@ spr_xor8(A=x:u8, E=y:u8, BC=gfx:ptr)
;@   clobbers AF BC DE HL
;@   stack 4
;@   cost 220..2900
; ---------------------------------------------------------------------
spr_xor8:
        ld d,a                  ; D = x
        and 7                   ; the copy: the word at gfx + 1 + 2 (x & 7)
        add a,a
        inc a
        add a,c
        ld l,a
        ld a,b
        adc a,0
        ld h,a
        ld a,(bc)
        ld c,(hl)
        inc hl
        ld b,(hl)               ; BC = the copy
        ld l,a                  ; L = lines
        ld a,d
        rrca
        rrca
        rrca
        and $1F
        ld h,a                  ; H = the left column
        push bc                 ; all of it in the view (most of the time)?
        ld bc,(spr_clip+2)      ; C = top, B = bottom
        ld a,e
        cp c
        jr c,.slow
        add a,l
        jr c,.slow
        cp b
        jr z,.y1
        jr nc,.slow
.y1:    ld bc,(spr_clip)        ; C = left, B = right
        ld a,h
        cp c
        jr c,.slow
        inc a
        cp b
        jr nc,.slow
        ld c,h                  ; both bytes, every line: the address of
        ld b,l                  ; line E, column C (as spr2_scr)
        ld a,e
        and 7
        ld h,a
        ld a,e
        rra
        rra
        rra
        and $18
        or h
        ld h,a
        ld a,(scr_hi)
        or h
        ld h,a
        ld a,e
        rla
        rla
        and $E0
        or c
        ld l,a
        pop de                  ; DE = the copy
        jp .both
.slow:  pop bc
.c0:    ld (XT_SRC),bc
        ld a,d
        ld (XT_X),a
        ld a,l                  ; lines y .. y + lines - 1 in the view
        ld l,e
        ld h,0
        ld de,(spr_clip+2)
        call spr2_clip1
        ret c
        ld a,l
        ld (XT_L),a
        ld a,c
        ld (XT_N),a
        ld a,b                  ; 2 bytes a line cut at the top
        add a,a
        ld hl,(XT_SRC)
        add a,l
        ld l,a
        jr nc,.s1
        inc h
.s1:    ld (XT_SRC),hl
        ld a,(XT_X)             ; columns x >> 3 and the next: in view?
        rrca
        rrca
        rrca
        and $1F
        ld c,a
        ld b,0                  ; B bit 0: the left byte, bit 1: the right
        ld hl,spr_clip
        cp (hl)
        jr c,.nl
        inc hl
        cp (hl)
        dec hl
        jr nc,.nl
        set 0,b
.nl:    inc a
        cp (hl)
        jr c,.nr
        inc hl
        cp (hl)
        jr nc,.nr
        set 1,b
.nr:    ld a,b
        or a
        ret z
        push af
        ld a,(XT_L)
        ld b,a
        call spr2_scr           ; HL = the screen address
        pop af
        ld c,a                  ; C = which bytes
        ld de,(XT_SRC)
        ld a,(XT_N)
        ld b,a
        ld a,c
        cp 3
        jr z,.both
.line:  ld a,(de)
        inc de
        bit 0,c
        jr z,.l1
        xor (hl)
        ld (hl),a
.l1:    ld a,(de)
        inc de
        bit 1,c
        jr z,.l2
        inc l
        xor (hl)
        ld (hl),a
        dec l
.l2:    inc h
        ld a,h
        and 7
        jr nz,.l3
        ld a,l
        add a,32
        ld l,a
        jr c,.l3
        ld a,h
        sub 8
        ld h,a
.l3:    djnz .line
        ret
.both:  ld a,(de)               ; both bytes in the view (most lines)
        inc de
        xor (hl)
        ld (hl),a
        inc l
        ld a,(de)
        inc de
        xor (hl)
        ld (hl),a
        dec l
        inc h
        ld a,h
        and 7
        jr nz,.b3
        ld a,l
        add a,32
        ld l,a
        jr c,.b3
        ld a,h
        sub 8
        ld h,a
.b3:    djnz .both
        ret

; ---------------------------------------------------------------------
; spr_move_xor: show XOR object obj at x, y (its top-left).
;@ spr_move_xor(A=obj:u8, E=x:u8, C=y:u8)
;@   clobbers AF HL
;@   inline
;@   stack 2
;@   cost 123
; spr_image_xor: XOR object obj's graphic (spr_xor8's format).
;@ spr_image_xor(A=obj:u8, DE=gfx:ptr)
;@   clobbers AF HL
;@   stack 2
;@   cost 120
; spr_hide_xor: hide XOR object obj (taken off at the next spr_frame).
;@ spr_hide_xor(A=obj:u8)
;@   clobbers AF HL
;@   inline
;@   stack 2
;@   cost 97
; ---------------------------------------------------------------------
spr_move_xor:
        call spr2_xo
        set 0,(hl)
        inc hl
        ld (hl),e
        inc hl
        ld (hl),c
        ret
spr_image_xor:
        call spr2_xo
        inc hl
        inc hl
        inc hl
        ld (hl),e
        inc hl
        ld (hl),d
        ret
spr_hide_xor:
        call spr2_xo
        res 0,(hl)
        ret

; spr2_xo (internal): HL = XOR object A's entry.
;@ spr2_xo(A=obj:u8) -> HL=entry:ptr
;@   clobbers AF
;@   cost 55
;@   pure
;@   internal
spr2_xo:
        add a,a
        add a,a
        add a,a
        add a,a
        add a,XO_TAB&255
        ld l,a
        ld a,XO_TAB/256
        adc a,0
        ld h,a
        ret

; ---------------------------------------------------------------------
; spr2_xor_off (internal): the XOR objects and particles drawn on the
; draw screen taken off (spr_frame's first step).
;@ spr2_xor_off()
;@   clobbers AF BC DE HL
;@   stack 10
;@   internal
; ---------------------------------------------------------------------
spr2_xor_off:
        ld hl,spr_clip          ; the view aside: the objects come off the
        ld de,XT_VIEW           ; draw screen clipped as they went on
        ld bc,4
        ldir
        call spr2_xview
        ld de,spr_clip
        ld c,4
        ldir
        call spr2_xbit          ; B = the drawn bit, C = the record
        ld a,b
        ld (.b1+1),a
        cpl
        ld (.b2+1),a
        ld a,c
        ld (.rc+1),a
        ld hl,XO_TAB
        ld b,XO_MAX
.o:     ld a,(hl)
.b1:    and 0
        jr z,.n
        push bc
        push hl
        ld a,(hl)
.b2:    and 0                   ; drawn here no more
        ld (hl),a
.rc:    ld bc,0
        add hl,bc
        ld a,(hl)               ; x, y, gfx as drawn
        inc hl
        ld e,(hl)
        inc hl
        ld c,(hl)
        inc hl
        ld b,(hl)
        call spr_xor8
        pop hl
        pop bc
.n:     ld de,XO_SIZE
        add hl,de
        djnz .o
        ld hl,XT_VIEW           ; the view back
        ld de,spr_clip
        ld bc,4
        ldir
        jp pt_off

; spr2_xview (internal): HL = the view the draw screen's XOR objects were
; drawn in (XV0 / XV1).
;@ spr2_xview() -> HL=view:ptr
;@   clobbers AF
;@   cost 38..52
;@   internal
spr2_xview:
        ld a,(draw_buf)
        or a
        ld hl,XV0
        ret z
        ld hl,XV1
        ret

; spr2_xbit (internal): B = the draw screen's drawn bit of an XOR object
; (2 / 4), C = its record (XO_D0 / XO_D1).
;@ spr2_xbit() -> B=bit:u8, C=rec:u8
;@   clobbers AF
;@   cost 38..52
;@   internal
spr2_xbit:
        ld a,(draw_buf)
        or a
        ld bc,2*256+XO_D0
        ret z
        ld bc,4*256+XO_D1
        ret

; ---------------------------------------------------------------------
; spr2_xor_on (internal): the shown XOR objects and live particles put
; on the draw screen (spr_frame's last step).
;@ spr2_xor_on()
;@   clobbers AF BC DE HL
;@   stack 10
;@   internal
; ---------------------------------------------------------------------
spr2_xor_on:
        call spr2_xview         ; the view they are drawn in, for taking
        ex de,hl                ; them off
        ld hl,spr_clip
        ld bc,4
        ldir
        call spr2_xbit          ; B = the drawn bit, C = the record
        ld a,b
        ld (.b1+1),a
        ld a,c
        ld (.rc+1),a
        ld hl,XO_TAB
        ld b,XO_MAX
.o:     bit 0,(hl)
        jr z,.n
        push bc
        push hl
        ld a,(hl)
.b1:    or 0                    ; drawn here
        ld (hl),a
        ld d,h
        ld e,l
        ex de,hl
.rc:    ld bc,0
        add hl,bc
        ex de,hl                ; DE = the record, HL = the entry
        inc hl
        ld bc,4
        ldir                    ; x, y, gfx as drawn
        dec hl
        ld b,(hl)
        dec hl
        ld c,(hl)
        dec hl
        ld e,(hl)
        dec hl
        ld a,(hl)
        call spr_xor8
        pop hl
        pop bc
.n:     ld de,XO_SIZE
        add hl,de
        djnz .o
        jp pt_on

; =====================================================================
; Particles: up to PT_MAX single pixels flying out of pt_burst, XORed
; like the XOR objects (spr_frame), moved by pt_tick, gone after PT_LIFE
; to PT_LIFE + 7 frames or at the screen's edge.
; =====================================================================
PT_SIZE     equ 16
PT_LIFE_    equ 0               ; frames left (0: free)
PT_XF       equ 1               ; x: fraction, pixel (u8)
PT_YF       equ 3               ; y: fraction, line (u8)
PT_DX       equ 5               ; word: x speed, 1/256 pixel a frame
PT_DY       equ 7               ; word: y speed
PT_A0       equ 9               ; word: the screen 0 address XORed (high 0: none)
PT_M0       equ 11              ;   and the bit
PT_A1       equ 12              ; screen 1
PT_M1       equ 14

; ---------------------------------------------------------------------
; pt_burst: count particles fly out from x, y in all directions
; (deterministic: each burst starts a sixteenth of a turn further on).
;@ pt_burst(A=x:u8, E=y:u8, C=count:u8)
;@   clobbers AF BC D HL
;@   stack 8
; ---------------------------------------------------------------------
pt_burst:
        ld d,a
        ld hl,PT_TAB
        ld b,PT_MAX
.f:     ld a,(hl)               ; free: dead and drawn nowhere
        or a
        jr nz,.n
        push hl
        inc hl
        ld (hl),$80             ; x
        inc hl
        ld (hl),d
        inc hl
        ld (hl),$80             ; y
        inc hl
        ld (hl),e
        inc hl
        push de
        push bc
        ld a,(pt_seed)          ; the direction
        inc a
        ld (pt_seed),a
        ld c,a
        and 15
        add a,a
        add a,a
        add a,pt_dirs&255
        ld e,a
        ld a,pt_dirs/256
        adc a,0
        ld d,a
        ex de,hl
        ld b,4
        bit 4,c                 ; every other turn of the table: half speed
        jr nz,.h
        ldi
        ldi
        ldi
        ldi
        jr .l
.h:     push bc
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
        sra b
        rr c
        ex de,hl
        ld (hl),c
        inc hl
        ld (hl),b
        inc hl
        ex de,hl
        ld c,(hl)
        inc hl
        ld b,(hl)
        sra b
        rr c
        ex de,hl
        ld (hl),c
        inc hl
        ld (hl),b
        pop bc
.l:     pop bc
        pop de
        pop hl
        ld a,(pt_seed)
        and 7
        add a,PT_LIFE
        ld (hl),a
        dec c
        ret z
.n:     ld a,l
        add a,PT_SIZE
        ld l,a
        jr nc,.n1
        inc h
.n1:    djnz .f
        ret

pt_dirs:                        ; 16 directions, 1.5 pixels a frame (8.8)
        dw 384,0, 355,147, 272,272, 147,355, 0,384, -147,355, -272,272, -355,147
        dw -384,0, -355,-147, -272,-272, -147,-355, 0,-384, 147,-355, 272,-272, 355,-147
pt_bits:
        db $80,$40,$20,$10,$08,$04,$02,$01

; ---------------------------------------------------------------------
; pt_tick: every particle moves on by elapsed frames.
;@ pt_tick(A=elapsed:u8)
;@   clobbers AF BC DE HL
;@   stack 4
; ---------------------------------------------------------------------
pt_tick:
        ld c,a                  ; C = elapsed
        ld hl,PT_TAB
        ld b,PT_MAX
.p:     ld a,(hl)
        or a
        jr z,.n
        push bc
        push hl
.f:     dec (hl)                ; a frame (an entry is 16 bytes, aligned:
        jr z,.done              ; INC L / DEC L stay in it)
        inc l
        ld e,(hl)               ; DE = x (pixel, fraction)
        inc l
        ld d,(hl)
        inc l
        inc l
        inc l
        ld a,(hl)               ; + dx
        add a,e
        ld e,a
        inc l
        ld a,(hl)
        ld b,a                  ; B = dx's high byte
        adc a,d
        ld d,a
        sbc a,a                 ; out at a side: a carry with dx >= 0, or
        xor b                   ; none with dx < 0 (bit 7)
        jp m,.out
        dec l
        dec l
        dec l
        dec l
        ld (hl),d
        dec l
        ld (hl),e
        inc l
        inc l
        ld e,(hl)               ; DE = y (line, fraction)
        inc l
        ld d,(hl)
        inc l
        inc l
        inc l
        ld a,(hl)               ; + dy
        add a,e
        ld e,a
        inc l
        ld a,(hl)
        ld b,a
        adc a,d
        ld d,a
        sbc a,a
        xor b
        jp m,.out
        ld a,d                  ; below the screen
        cp 192
        jr nc,.out
        dec l
        dec l
        dec l
        dec l
        ld (hl),d
        dec l
        ld (hl),e
        dec l
        dec l
        dec l
        dec c
        jr nz,.f
        jr .done
.out:   ld a,l
        and $F0
        ld l,a
        ld (hl),0               ; gone
.done:  pop hl
        pop bc
.n:     ld de,PT_SIZE
        add hl,de
        djnz .p
        ret

; pt_off (internal): the particles drawn on the draw screen taken off.
;@ pt_off()
;@   clobbers AF BC DE HL
;@   stack 2
;@   internal
pt_off:
        call spr2_xbit
        ld a,c
        cp XO_D0
        ld de,PT_A0
        jr z,.s
        ld de,PT_A1
.s:     ld hl,PT_TAB
        add hl,de
        ld b,PT_MAX
.p:     inc hl
        ld a,(hl)               ; the address's high byte
        dec hl
        or a
        jr z,.n
        ld d,a
        ld e,(hl)
        inc hl
        ld (hl),0               ; drawn no more
        inc hl
        ld a,(de)
        xor (hl)
        ld (de),a
        dec hl
        dec hl
.n:     ld de,PT_SIZE
        add hl,de
        djnz .p
        ret

; pt_on (internal): the live particles in the view put on the draw screen.
;@ pt_on()
;@   clobbers AF BC DE HL
;@   stack 4
;@   internal
pt_on:
        call spr2_xbit
        ld a,c
        cp XO_D0
        ld a,PT_A0
        jr z,.s
        ld a,PT_A1
.s:     ld (.rec+1),a
        ld hl,PT_TAB
        ld b,PT_MAX
.p:     ld a,(hl)
        or a
        jr z,.n
        push bc
        push hl
        inc hl
        inc hl
        ld c,(hl)               ; x
        inc hl
        inc hl
        ld a,(hl)               ; y
        ld hl,(spr_clip+2)      ; L = top, H = bottom: in the view?
        cp l
        jr c,.o
        cp h
        jr nc,.o
        ld b,a                  ; B = y
        ld a,c
        rrca
        rrca
        rrca
        and $1F
        ld hl,(spr_clip)        ; L = left, H = right
        cp l
        jr c,.o
        cp h
        jr nc,.o
        ld l,a                  ; the address (as spr2_scr): L = the
        ld a,b                  ; column + (y & $38) x 4,
        rla
        rla
        and $E0
        or l
        ld l,a
        ld a,b                  ; H = scr_hi + (y & $C0) / 8 + (y & 7)
        and 7
        ld h,a
        ld a,b
        rra
        rra
        rra
        and $18
        or h
        ld h,a
        ld a,(scr_hi)
        or h
        ld h,a
        ld a,c                  ; the bit: $80 >> (x & 7)
        and 7
        add a,pt_bits&255
        ld e,a
        ld a,pt_bits/256
        adc a,0
        ld d,a
        ld a,(de)
        ld e,a
        xor (hl)
        ld (hl),a
        ex de,hl                ; DE = the address, L = the bit
        ld a,l
        pop hl
        push hl
.rec:   ld bc,0
        add hl,bc
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld (hl),a
.o:     pop hl
        pop bc
.n:     ld de,PT_SIZE
        add hl,de
        djnz .p
        ret
