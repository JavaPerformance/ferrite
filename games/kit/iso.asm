; =====================================================================
; Ferrite Game Kit 2 - isometric rooms (iso_): Filmation-style rooms of
; blocks seen from above at 2:1, objects as boxes with masked graphics,
; depth sorted, drawn by dirty rectangles; movers and pushable crates
; with collision in x, y and height (K8, docs/kit2/PLAN.md 4.13).
;
;       call iso_init           ; once: tables, no objects
;       ld hl,room_hall
;       call iso_room           ; the room's floor, walls and blocks
;       ld a,0                  ; slot 0: the hero, from a 10-byte record
;       ld de,hero_init
;       call iso_new
;   loop:
;       ld a,0
;       ld e,2                  ; 2 units along x, 0 along y: walls,
;       ld c,0                  ; blocks and the room's edge stop it,
;       call iso_move           ; crates in the way are pushed
;       ld a,0
;       ld e,-2                 ; gravity: down until it stands on
;       call iso_fall           ; something (A = 1)
;       call iso_frame          ; everything that moved, drawn
;
; The world. x runs down to the right on the screen, y down to the left,
; z up; units are pixels along x and y (a cell is ISO_CELL units). The
; projection (2:1): sx = x - y + ISO_CX, sy = (x + y) / 2 - z + ISO_CY,
; inside the play area (ISO_W bytes x ISO_H lines at screen column
; ISO_COL, line ISO_ROW). A box (x, y, z, w, d, h) covers sx from
; x - y - d to x - y + w and sy from (x + y) / 2 - z - h to
; (x + y + w + d) / 2 - z: its graphic's top left is that corner plus the
; frame's offset (ox, oy).
;
; Drawing. The room's floor, walls and blocks are drawn once into a
; background buffer (ISO_BG, linear, ISO_W bytes a line). iso_frame
; takes the union of each moved object's old and new rectangle (byte
; columns x lines), joins two that overlap when the join is no bigger
; than the two (an object and the crate it pushes; others overlapping
; are kept apart, each drawn whole), and for each: restores it
; from the background into a work buffer (ISO_WORK), draws the movers in
; it and the blocks in front of them back to front, clipped to its lines,
; and copies it to the screen: nothing is ever erased on the screen, so
; nothing flickers, on the 48K and the 128K alike (the screen at $4000;
; no double buffer is needed).
;
; Depth order (Filmation's rule): A is behind B when A ends before B
; begins along x, y or z (A.x + A.w <= B.x, or y, or z). Only objects
; whose rectangles overlap are compared; for those the rule is a
; consistent order. A cycle (boxes that interpenetrate) is broken by the
; smallest x + y + z. A block is redrawn only when it is in front of a
; mover in the rectangle (or of a block redrawn there).
;
; Frames (made by zx_assets::iso, the studio's export): w (bytes a line,
; the shift's extra byte included), h (lines), ox, oy (i8), then four
; pointers to the data at shifts 0, 2, 4 and 6 pixels (x is drawn to
; even pixels); each is h lines of w (mask, ink) byte pairs: the screen
; byte becomes (byte AND mask) OR ink. A frame only ever drawn on the
; grid (floor, walls, blocks: sx a multiple of 4) may point shifts 2 and
; 6 at 0 and 4.
;
;@ module iso uses core
;@ config ISO_MAX 16
;@ config ISO_W 24
;@ config ISO_H 160
;@ config ISO_COL 4
;@ config ISO_ROW 16
;@ config ISO_CX 96
;@ config ISO_CY 64
;@ config ISO_CELL 12
;@ config ISO_BUF $C000
;@ config ISO_LMAX 16
;@ reserve ISO_TAB 16*ISO_MAX page fast
;@ reserve ISO_VARS 160 fast
;@ reserve ISO_DIRTY 4*ISO_MAX fast
;@ reserve ISO_LTAB 512 page fast
; =====================================================================
        assert ISO_MAX <= 16 && ISO_LMAX <= 16
        assert ISO_W <= 32 && ISO_H <= 192 && (ISO_H & 7) = 0 && (ISO_ROW & 7) = 0
        assert ISO_COL + ISO_W <= 32 && ISO_ROW + ISO_H <= 192

ISO_BG      equ ISO_BUF                 ; the room's picture
ISO_WORK    equ ISO_BUF+ISO_W*ISO_H+8   ; where rectangles are put together
ISO_BUF_END equ ISO_WORK+ISO_W*ISO_H+8  ; (8: a wide frame's last line)

; An object (ISO_TAB + 16 x slot). The first 10 bytes are iso_new's.
;@ struct iso_object 16
;@   field flags:u8 @O_FLAGS
;@   field x:u8 @O_X
;@   field y:u8 @O_Y
;@   field z:u8 @O_Z
;@   field w:u8 @O_W
;@   field d:u8 @O_D
;@   field h:u8 @O_H
;@   field kind:u8 @O_KIND
;@   field gfx:ptr @O_GFX
;@   field col:u8 @O_COL readonly by iso_frame
;@   field cols:u8 @O_COLS readonly by iso_frame
;@   field top:u8 @O_TOP readonly by iso_frame
;@   field lines:u8 @O_LINES readonly by iso_frame
;@   field src:ptr @O_SRC readonly by iso_frame
; A room (zx_assets::iso export):
;@ struct iso_room_data 14
;@   field attr:u8 @0
;@   field nx:u8 @1
;@   field ny:u8 @2
;@   field floor:ptr @3
;@   field wall_x:ptr @5
;@   field wall_y:ptr @7
;@   field doors_x:u8 @9
;@   field doors_y:u8 @10
;@   field types:ptr @11
;@   field blocks:u8 @13
;   then `blocks` entries of 4 bytes: x, y, z, type; a type (in `types`)
;   is 5 bytes: w, d, h, frame (ptr). doors_x bit i: no wall on cell i of
;   the wall along x (the y = 0 side), a doorway; doors_y the same for
;   the wall along y (the x = 0 side).
;@ var iso_objs:iso_object[ISO_MAX] at ISO_TAB
;@ var iso_xmax:u8
;@ var iso_ymax:u8
;@ var iso_rects:u8
;@ var iso_drawn:u8
;@ const ISO_SHOWN 1 flag
;@ const ISO_STATIC 2 flag
;@ const ISO_SOLID 4 flag
;@ const ISO_PUSH 8 flag
;@ const ISO_PUSHER 16 flag
;@ const ISO_MOVED 128 flag
;@ const ISO_BLOCK_X 1 flag
;@ const ISO_BLOCK_Y 2 flag
;@ const ISO_EDGE_X 4 flag
;@ const ISO_EDGE_Y 8 flag
;@ const ISO_PUSHED 16 flag
;@ const ISO_NONE 255

O_FLAGS     equ 0
O_X         equ 1
O_Y         equ 2
O_Z         equ 3
O_W         equ 4
O_D         equ 5
O_H         equ 6
O_KIND      equ 7
O_GFX       equ 8
O_COL       equ 10
O_COLS      equ 11
O_TOP       equ 12
O_LINES     equ 13
O_SRC       equ 14

ISO_SHOWN   equ 1
ISO_STATIC  equ 2
ISO_SOLID   equ 4
ISO_PUSH    equ 8
ISO_PUSHER  equ 16
ISO_MOVED   equ 128
ISO_BLOCK_X equ 1               ; iso_move's answer
ISO_BLOCK_Y equ 2
ISO_EDGE_X  equ 4
ISO_EDGE_Y  equ 8
ISO_PUSHED  equ 16
ISO_NONE    equ 255

iso_xmax    equ ISO_VARS+0      ; the room's size in units
iso_ymax    equ ISO_VARS+1
iso_rects   equ ISO_VARS+2      ; rectangles the last iso_frame drew
iso_drawn   equ ISO_VARS+3      ; objects it drew
ISO_ND      equ ISO_VARS+4      ; dirty rectangles in ISO_DIRTY
ISO_R       equ ISO_VARS+5      ; 4: the rectangle: col, cols, top, lines
ISO_N       equ ISO_VARS+9      ; objects in the list
ISO_LEFT    equ ISO_VARS+10     ; word: iso2_sort's objects left
ISO_T0      equ ISO_VARS+26     ; scratch (2)
ISO_PUSHOK  equ ISO_VARS+28     ; iso_move: may push (0 while pushing)
ISO_RES     equ ISO_VARS+29     ; iso_move's answer
ISO_TMP     equ ISO_VARS+30     ; 16: an object for drawing the room
ISO_RE      equ ISO_VARS+46     ; ISO_R's end column
ISO_RB      equ ISO_VARS+47     ; and end line
ISO_GAP     equ ISO_VARS+48     ; word: ISO_W - the rectangle's columns
ISO_NM      equ ISO_VARS+50     ; movers drawn this frame
ISO_NS      equ ISO_VARS+51     ; blocks drawn
ISO_MOV     equ ISO_VARS+52     ; ISO_MAX: their records' low bytes
ISO_STA     equ ISO_VARS+52+ISO_MAX
ISO_LIST    equ ISO_VARS+52+2*ISO_MAX   ; ISO_LMAX slots
ISO_BEF     equ ISO_VARS+160-2*ISO_LMAX ; ISO_LMAX words: who is behind each
ISO_U       equ ISO_VARS+100    ; 4: a joined rectangle
ISO_LP      equ ISO_VARS+104    ; word: iso2_axis's candidates
ISO_CAND    equ ISO_VARS+106    ; count, then the candidates' low bytes
ISO_CAND2   equ ISO_CAND+1+ISO_MAX/2    ; (the pushed object's)
        assert ISO_CAND2+1+ISO_MAX/2 <= ISO_BEF
        assert ISO_LIST+ISO_LMAX <= ISO_U

; ---------------------------------------------------------------------
; iso_init: no objects, the line table; the room's size 96 x 96.
;@ iso_init()
;@   clobbers AF BC DE HL
;@   cost 22000..24000
;@   stack 2
; ---------------------------------------------------------------------
iso_init:
        ld hl,ISO_TAB
        ld b,(16*ISO_MAX)&255  ; (0: 256)
.c:     ld (hl),0
        inc hl
        djnz .c
        ld hl,ISO_VARS
        ld b,160
.v:     ld (hl),0
        inc hl
        djnz .v
        ld a,8*ISO_CELL
        ld (iso_xmax),a
        ld (iso_ymax),a
        ld a,1
        ld (ISO_PUSHOK),a
        ; ISO_LTAB: line l's address in ISO_WORK (low bytes, then high)
        ld hl,ISO_WORK
        ld de,ISO_LTAB
        ld bc,ISO_W
.l:     ld a,l
        ld (de),a
        inc d
        ld a,h
        ld (de),a
        dec d
        add hl,bc
        inc e
        ld a,e
        cp ISO_H
        jr nz,.l
        ret

; ---------------------------------------------------------------------
; iso_obj: slot A's record (iso_objs[A]).
;@ iso_obj(A=slot:u8) -> HL=obj:ptr<iso_object>
;@   clobbers AF
;@   cost 41
;@   pure
; ---------------------------------------------------------------------
iso_obj:
        add a,a
        add a,a
        add a,a
        add a,a
        ld l,a
        ld h,ISO_TAB/256
        ret

; iso2_ix (internal): IX = slot A's record.
;@ iso2_ix(A=slot:u8)
;@   clobbers AF HL
;@   cost 68
;@   internal
iso2_ix:
        call iso_obj
        push hl
        pop ix
        ret

; ---------------------------------------------------------------------
; iso_new: slot A from a 10-byte record (flags, x, y, z, w, d, h, kind,
; frame): shown at the next iso_frame (ISO_SHOWN in flags), nothing of
; its old place left on the screen.
;@ iso_new(A=slot:u8, DE=init:ptr)
;@   clobbers AF BC DE HL
;@   cost 420..440
;@   stack 2
; ---------------------------------------------------------------------
iso_new:
        push af
        call iso_hide           ; the old place erased
        pop af
        call iso_obj
        ex de,hl
        ld bc,10
        ldir
        ex de,hl
        ld bc,-10
        add hl,bc
        set 7,(hl)              ; ISO_MOVED
        ret

; ---------------------------------------------------------------------
; iso_mark: slot A moved, or its frame or flags changed (a game that
; writes the record itself): drawn again at the next iso_frame.
;@ iso_mark(A=slot:u8)
;@   clobbers AF HL
;@   cost 79
; ---------------------------------------------------------------------
iso_mark:
        call iso_obj
        set 7,(hl)
        ret

; ---------------------------------------------------------------------
; iso_hide: slot A off the screen (erased at the next iso_frame) and out
; of the room: it neither draws nor collides any more.
;@ iso_hide(A=slot:u8)
;@   clobbers AF HL
;@   cost 74
; ---------------------------------------------------------------------
iso_hide:
        call iso_obj
        ld (hl),ISO_MOVED       ; only MOVED: not shown, not solid
        ret

; ---------------------------------------------------------------------
; iso_gfx: slot A shows frame DE from the next iso_frame.
;@ iso_gfx(A=slot:u8, DE=frame:ptr)
;@   clobbers AF HL
;@   cost 112
; ---------------------------------------------------------------------
iso_gfx:
        call iso_obj
        set 7,(hl)
        ld a,l
        add a,O_GFX
        ld l,a
        ld (hl),e
        inc l
        ld (hl),d
        ret

; ---------------------------------------------------------------------
; iso_rect (internal): IX's rectangle as it would be drawn now: O_COL,
; O_COLS (0: not drawn), O_TOP, O_LINES, O_SRC (its first line's data).
;@ iso2_rect()
;@   clobbers AF BC DE HL
;@   cost 80..700
;@   internal
; ---------------------------------------------------------------------
iso2_rect:
        ld (ix+O_COLS),0
        bit 0,(ix+O_FLAGS)
        ret z
        ld l,(ix+O_GFX)
        ld h,(ix+O_GFX+1)
        ld a,h
        or l
        ret z
        ld b,(hl)               ; w
        inc hl
        ld c,(hl)               ; h
        inc hl
        ; px = x - y - d + ISO_CX + ox
        ld a,(ix+O_X)
        sub (ix+O_Y)
        sub (ix+O_D)
        add a,ISO_CX
        add a,(hl)              ; ox
        inc hl
        ld (ISO_T0),a           ; px
        rra
        rra
        rra
        and 31
        ld (ix+O_COL),a
        cp ISO_W
        ret nc                  ; off the area's right
        ; py = (x + y) / 2 - z - h + ISO_CY + oy, as i16 in DE
        ld a,(ix+O_X)
        add a,(ix+O_Y)
        rra                     ; (the carry in: 0..255)
        ld e,a
        ld d,0
        ld a,(hl)               ; oy
        inc hl
        push hl
        ld l,a
        add a,a
        sbc a,a
        ld h,a                  ; oy as i16
        add hl,de
        ld de,ISO_CY
        add hl,de
        ld e,(ix+O_Z)
        ld d,0
        or a
        sbc hl,de
        ld e,(ix+O_H)
        or a
        sbc hl,de               ; HL = top
        ex de,hl                ; DE = top
        pop hl                  ; the four pointers
        ld a,(ISO_T0)
        and 6
        add a,l
        ld l,a
        jr nc,.p
        inc h
.p:     ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a                  ; HL = the shift's data
        ; clip: top < 0 skips lines, top + h > ISO_H drops them
        bit 7,d
        jr z,.below
        ; skip -top lines: data += -top * w * 2
        ld a,e
        neg                     ; lines to skip (1..)
        cp c
        ret nc                  ; all of it above the area
        push af
        ld e,a
        ld a,c
        sub e
        ld c,a                  ; lines left
        pop af
        push bc
        ld e,b
        sla e                   ; w * 2
        ld d,0
.sk:    add hl,de
        dec a
        jr nz,.sk
        pop bc
        ld de,0                 ; top = 0
.below: ld a,d
        or a
        ret nz                  ; far below
        ld a,e
        cp ISO_H
        ret nc
        ld (ix+O_TOP),a
        ld (ix+O_SRC),l
        ld (ix+O_SRC+1),h
        ld a,ISO_H
        sub e                   ; lines to the bottom
        cp c
        jr c,.cut
        ld a,c
.cut:   ld (ix+O_LINES),a
        ld a,ISO_W
        sub (ix+O_COL)
        cp b
        jr c,.cl
        ld a,b
.cl:    ld (ix+O_COLS),a
        ret

; ---------------------------------------------------------------------
; iso_frame: everything marked moved (iso_new, iso_move, iso_fall,
; iso_gfx, iso_mark, iso_hide) drawn where it is now, and erased where
; it was; A = the rectangles drawn (iso_rects; iso_drawn: the objects).
;@ iso_frame() -> A=rects:u8
;@   clobbers AF AF' BC DE HL IX IY
;@   cost 600 + 40 per object + 1200..60000 per rectangle
;@   stack 16
;@   requires iso_room called
; ---------------------------------------------------------------------
iso_frame:
        xor a
        ld (ISO_ND),a
        ld (iso_drawn),a
        ld ix,ISO_TAB
        ld b,ISO_MAX
.o:     bit 7,(ix+O_FLAGS)
        jr z,.n
        res 7,(ix+O_FLAGS)
        push bc
        ; the old rectangle in ISO_R (cols 0: none)
        ld a,(ix+O_COL)
        ld (ISO_R),a
        ld a,(ix+O_COLS)
        ld (ISO_R+1),a
        ld a,(ix+O_TOP)
        ld (ISO_R+2),a
        ld a,(ix+O_LINES)
        ld (ISO_R+3),a
        call iso2_rect
        ld a,(ix+O_COLS)
        or a
        jr z,.add               ; not drawn now: the old one only
        ld a,(ISO_R+1)
        or a
        jr nz,.un
        ; no old one: the new one
        ld a,(ix+O_COL)
        ld (ISO_R),a
        ld a,(ix+O_COLS)
        ld (ISO_R+1),a
        ld a,(ix+O_TOP)
        ld (ISO_R+2),a
        ld a,(ix+O_LINES)
        ld (ISO_R+3),a
        jr .add
.un:    ld e,(ix+O_COL)
        ld d,(ix+O_COLS)
        ld c,(ix+O_TOP)
        ld b,(ix+O_LINES)
        call iso2_union
.add:   ld a,(ISO_R+1)
        or a
        call nz,iso2_dirty
        pop bc
.n:     ld de,16
        add ix,de
        djnz .o
        ; each rectangle: restore, draw, copy
        ld a,(ISO_ND)
        ld (iso_rects),a
        or a
        ret z
        call iso2_drawables
        ld a,(ISO_ND)
        ld hl,ISO_DIRTY
.r:     push af
        push hl
        ld de,ISO_R
        ldi
        ldi
        ldi
        ldi
        ld a,(ISO_R)            ; the ends
        ld hl,ISO_R+1
        add a,(hl)
        ld (ISO_RE),a
        ld a,(ISO_R+2)
        ld hl,ISO_R+3
        add a,(hl)
        ld (ISO_RB),a
        ld a,(ISO_R+1)
        neg
        add a,ISO_W
        ld (ISO_GAP),a
        call iso2_restore
        call iso2_list
        call iso2_sort
        call iso2_draw_list
        call iso2_copy
        pop hl
        ld de,4
        add hl,de
        pop af
        dec a
        jr nz,.r
        ld a,(iso_rects)
        ret

; iso2_union (internal): ISO_R = ISO_R joined with (E col, D cols, C
; top, B lines).
;@ iso2_union(E=col:u8, D=cols:u8, C=top:u8, B=lines:u8)
;@   clobbers AF BC DE HL
;@   cost 150..200
;@   internal
iso2_union:
        ld hl,ISO_R
; iso2_union_at (internal): the rectangle at HL joined with (E, D, C, B).
;@ iso2_union_at(HL=rect:ptr, E=col:u8, D=cols:u8, C=top:u8, B=lines:u8)
;@   clobbers AF BC DE HL
;@   cost 140..190
;@   internal
iso2_union_at:
        ; columns: from min(col) to max(col + cols)
        ld a,e
        add a,d
        ld d,a                  ; D = new end
        ld a,(hl)               ; old col
        inc hl
        add a,(hl)              ; old end
        cp d
        jr nc,.e1
        ld a,d
.e1:    ld d,a                  ; D = max end
        dec hl
        ld a,(hl)
        cp e
        jr c,.c1
        ld a,e
.c1:    ld (hl),a               ; min col
        ld e,a
        ld a,d
        sub e
        inc hl
        ld (hl),a               ; cols
        inc hl
        ; lines the same way
        ld a,c
        add a,b
        ld b,a                  ; new end
        ld a,(hl)
        inc hl
        add a,(hl)
        cp b
        jr nc,.e2
        ld a,b
.e2:    ld b,a
        dec hl
        ld a,(hl)
        cp c
        jr c,.c2
        ld a,c
.c2:    ld (hl),a
        ld c,a
        ld a,b
        sub c
        inc hl
        ld (hl),a
        ret

; iso2_dirty (internal): ISO_R onto the dirty list, joined with a
; rectangle there it overlaps when the join covers no more than the two
; do (an object and the crate it pushes); others that overlap are kept
; apart: each is restored and drawn whole, so the later one is right
; where they overlap.
;@ iso2_dirty()
;@   clobbers AF BC DE HL
;@   cost 120 + 150..1500 per rectangle
;@   internal
iso2_dirty:
.again: ld hl,ISO_DIRTY
        ld a,(ISO_ND)
        or a
        jr z,.put
        ld b,a
.t:     push bc
        push hl
        call iso2_overlap_r
        pop hl
        pop bc
        jr nc,.n
        push bc
        push hl
        call iso2_join
        pop hl
        pop bc
        jr c,.rm
.n:     inc hl
        inc hl
        inc hl
        inc hl
        djnz .t
.put:   ld a,(ISO_ND)
        add a,a
        add a,a
        ld e,a
        ld d,0
        ld hl,ISO_DIRTY
        add hl,de
        ex de,hl
        ld hl,ISO_R
        ldi
        ldi
        ldi
        ldi
        ld hl,ISO_ND
        inc (hl)
        ret
.rm:    ; the entry at HL is in ISO_R now: the last entry over it
        push hl
        ld hl,ISO_ND
        dec (hl)
        ld a,(hl)
        add a,a
        add a,a
        ld e,a
        ld d,0
        ld hl,ISO_DIRTY
        add hl,de
        pop de
        ldi
        ldi
        ldi
        ldi
        jr .again

; iso2_join (internal): carry if ISO_R joined with rectangle HL covers no
; more than the two (then ISO_R is the join).
;@ iso2_join(HL=rect:ptr)
;@   clobbers AF BC DE HL
;@   cost 600..1400
;@   internal
iso2_join:
        push hl
        ld de,ISO_U
        push hl
        ld hl,ISO_R
        ldi
        ldi
        ldi
        ldi
        pop hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld c,(hl)
        inc hl
        ld b,(hl)
        ld hl,ISO_U
        call iso2_union_at
        ld hl,ISO_R
        call iso2_area
        push hl
        pop bc                  ; BC = R's area
        pop hl
        call iso2_area
        add hl,bc               ; HL = both
        push hl
        ld hl,ISO_U
        call iso2_area
        ex de,hl                ; DE = the join's
        pop hl
        or a
        sbc hl,de
        ccf
        ret nc                  ; the join is bigger
        ld hl,ISO_U
        ld de,ISO_R
        ldi
        ldi
        ldi
        ldi
        scf
        ret

; iso2_area (internal): HL = the rectangle at HL's columns x lines.
;@ iso2_area(HL=rect:ptr) -> HL=area:u16
;@   clobbers AF DE
;@   cost 100 + 25 per column
;@   internal
iso2_area:
        inc hl
        ld a,(hl)
        inc hl
        inc hl
        ld e,(hl)
        ld d,0
        ld hl,0
        or a
        ret z
.l:     add hl,de
        dec a
        jr nz,.l
        ret

; iso2_drawables (internal): ISO_MOV / ISO_NM: the movers drawn now
; (shown, not static, a rectangle); ISO_STA / ISO_NS: the blocks.
;@ iso2_drawables()
;@   clobbers AF BC DE HL IX
;@   cost 100 + 70 per object
;@   internal
iso2_drawables:
        ld ix,ISO_TAB
        ld hl,ISO_MOV
        ld de,ISO_STA
        ld bc,ISO_MAX*256       ; B = slots, C = blocks
.l:     ld a,(ix+O_COLS)
        or a
        jr z,.n
        ld a,(ix+O_FLAGS)
        rra
        jr nc,.n                ; not shown
        rra
        ld a,ixl
        jr c,.s
        ld (hl),a
        inc hl
        jr .n
.s:     ld (de),a
        inc de
        inc c
.n:     ld a,ixl
        add a,16
        ld ixl,a
        djnz .l
        ld a,c
        ld (ISO_NS),a
        ld a,l
        sub ISO_MOV&255
        ld (ISO_NM),a
        ret

; iso2_overlap_r (internal): carry if rectangle (HL) (col, cols, top,
; lines) overlaps ISO_R.
;@ iso2_overlap_r(HL=rect:ptr)
;@   clobbers AF BC DE HL
;@   cost 60..160
;@   internal
iso2_overlap_r:
        ld de,ISO_R
        ; (HL).col < R.col + R.cols  and  R.col < (HL).col + (HL).cols
        ld a,(de)
        inc de
        ex de,hl
        add a,(hl)              ; R end
        ex de,hl
        cp (hl)                 ; carry: R end < col
        ccf
        ret nc                  ; R end <= col: no
        jr z,.no
        ld a,(hl)
        inc hl
        add a,(hl)              ; (HL) end
        inc hl
        dec de
        ex de,hl
        cp (hl)                 ; (HL) end vs R col
        ex de,hl
        jr c,.no
        jr z,.no
        inc de
        inc de                  ; R top
        ld a,(de)
        inc de
        ex de,hl
        add a,(hl)              ; R bottom
        ex de,hl
        cp (hl)
        jr c,.no
        jr z,.no
        ld a,(hl)
        inc hl
        add a,(hl)              ; (HL) bottom
        dec de
        ex de,hl
        cp (hl)
        ex de,hl
        jr c,.no
        jr z,.no
        scf
        ret
.no:    or a
        ret

; iso2_restore (internal): ISO_R from ISO_BG into ISO_WORK.
;@ iso2_restore()
;@   clobbers AF AF' BC DE HL IY
;@   cost 120 + 90 per line + 16 per byte
;@   internal
iso2_restore:
        ld a,(ISO_R+2)
        call iso2_line          ; HL = ISO_WORK's line + col
        ld d,h
        ld e,l
        ld bc,ISO_BG-ISO_WORK
        add hl,bc               ; HL = the same in ISO_BG
        ld a,(ISO_R+1)
        add a,a
        ld c,a
        ld b,0
        ld iy,.e
        push hl
        push iy
        pop hl
        sbc hl,bc               ; (NC from add a,a: cols <= 32)
        push hl
        pop iy                  ; IY = the chain's entry
        pop hl
        ld a,(ISO_R+3)
.l:     ex af,af'
        jp (iy)
        rept ISO_W
        ldi
        endr
.e:     ld bc,(ISO_GAP)
        add hl,bc
        ex de,hl
        add hl,bc
        ex de,hl
        ex af,af'
        dec a
        jr nz,.l
        ret

; iso2_line (internal): HL = ISO_WORK's line A, column (ISO_R).
;@ iso2_line(A=row:u8) -> HL=addr:ptr
;@   clobbers AF DE
;@   cost 70
;@   internal
iso2_line:
        ld l,a
        ld h,ISO_LTAB/256
        ld e,(hl)
        inc h
        ld d,(hl)
        ld a,(ISO_R)
        ld l,a
        ld h,0
        add hl,de
        ret

; iso2_copy (internal): ISO_R from ISO_WORK to the screen ($4000).
;@ iso2_copy()
;@   clobbers AF AF' BC DE HL IX IY
;@   cost 200 + 110 per line + 16 per byte
;@   internal
iso2_copy:
        ld a,(ISO_R+2)
        call iso2_line          ; HL = ISO_WORK
        ; DE = the screen's line ISO_ROW + top, column ISO_COL + col
        ld a,(ISO_R+2)
        add a,ISO_ROW
        ld c,a
        and 7
        or $40
        ld d,a
        ld a,c
        rra
        rra
        rra
        and $18
        or d
        ld d,a
        ld a,c
        rla
        rla
        and $E0
        ld e,a
        ld a,(ISO_R)
        add a,ISO_COL
        or e
        ld e,a
        ld a,(ISO_R+1)
        ld ixl,a                ; IXL = cols
        add a,a
        ld c,a
        ld b,0
        ld iy,.e
        push hl
        push iy
        pop hl
        sbc hl,bc
        push hl
        pop iy
        pop hl
        ld a,(ISO_R+3)
.l:     ex af,af'
        jp (iy)
        rept ISO_W
        ldi
        endr
.e:     ld bc,(ISO_GAP)
        add hl,bc
        ld a,e
        sub ixl                 ; (no borrow: the line's start)
        ld e,a
        inc d                   ; the next screen line
        ld a,d
        and 7
        jr nz,.ok
        ld a,e
        add a,32
        ld e,a
        jr c,.ok
        ld a,d
        sub 8
        ld d,a
.ok:    ex af,af'
        dec a
        jr nz,.l
        ret

; iso2_list (internal): ISO_LIST = the movers drawn in ISO_R, then the
; blocks there in front of one of them, or of such a block.
;@ iso2_list()
;@   clobbers AF BC DE HL IX IY
;@   cost 100 + 150 per mover + 200..600 per block
;@   internal
iso2_list:
        xor a
        ld (ISO_N),a
        ld ixh,ISO_TAB/256
        ld a,(ISO_NM)
        or a
        ret z
        ld b,a
        ld hl,ISO_MOV
.m:     ld a,(hl)
        ld ixl,a
        call iso2_in_r
        jr nc,.mn
        push hl
        call iso2_push
        pop hl
        ret z                   ; the list is full
.mn:    inc hl
        djnz .m
        ld a,(ISO_N)
        or a
        ret z                   ; no mover: the background is right
        ; blocks: add those in front of something listed, until none
.pass:  ld a,(ISO_NS)
        or a
        ret z
        ld b,a
        ld c,0                  ; added this pass
        ld hl,ISO_STA
.s:     push hl
        ld a,(hl)
        ld ixl,a
        call iso2_in_r
        jr nc,.sn
        call iso2_listed
        jr z,.sn
        call iso2_occludes      ; carry: in front of a listed object
        jr nc,.sn
        call iso2_push
        jr z,.full
        inc c
.sn:    pop hl
        inc hl
        djnz .s
        ld a,c
        or a
        jr nz,.pass
        ret
.full:  pop hl
        ret

; iso2_push (internal): IX's slot onto the list; Z if the list is full.
;@ iso2_push()
;@   clobbers AF DE HL
;@   cost 80
;@   internal
iso2_push:
        ld a,(ISO_N)
        cp ISO_LMAX
        ret z
        ld e,a
        inc a
        ld (ISO_N),a
        ld d,0
        ld hl,ISO_LIST
        add hl,de
        ld a,ixl
        ld (hl),a               ; the record's low byte (slot x 16)
        or 1                    ; NZ
        ret

; iso2_listed (internal): Z if IX is on the list already... NZ if not.
;@ iso2_listed()
;@   clobbers AF DE HL
;@   cost 40 + 26 per listed
;@   internal
iso2_listed:
        ld a,(ISO_N)
        ld e,a
        ld a,ixl
        ld hl,ISO_LIST
.l:     cp (hl)
        jr z,.yes
        inc hl
        dec e
        jr nz,.l
        or 1
        ret
.yes:   xor a
        ret

; iso2_in_r (internal): carry if IX's rectangle meets ISO_R.
;@ iso2_in_r()
;@   clobbers AF DE
;@   cost 60..130
;@   internal
iso2_in_r:
        ld de,ISO_RE
        ld a,(de)
        ld d,a
        ld a,(ix+O_COL)
        cp d                    ; col < R's end?
        ret nc
        add a,(ix+O_COLS)
        ld d,a
        ld a,(ISO_R)
        cp d                    ; R's col < its end?
        ret nc
        ld a,(ISO_RB)
        ld d,a
        ld a,(ix+O_TOP)
        cp d
        ret nc
        add a,(ix+O_LINES)
        ld d,a
        ld a,(ISO_R+2)
        cp d
        ret

; iso2_occludes (internal): carry if IX (a block) overlaps a listed
; object's rectangle and that object is behind it.
;@ iso2_occludes()
;@   clobbers AF DE HL IY
;@   cost 60 + 500 per listed
;@   internal
iso2_occludes:
        push bc
        ld a,(ISO_N)
        ld b,a
        ld hl,ISO_LIST
.l:     ld a,(hl)
        push hl
        ld iyl,a
        ld iyh,ISO_TAB/256
        call iso2_rects_meet    ; IX and IY
        jr nc,.n
        call iso2_behind_yx     ; carry: IY behind IX
        jr c,.yes
.n:     pop hl
        inc hl
        djnz .l
        pop bc
        or a
        ret
.yes:   pop hl
        pop bc
        scf
        ret

; iso2_rects_meet (internal): carry if IX's and IY's rectangles overlap.
;@ iso2_rects_meet()
;@   clobbers AF
;@   cost 70..170
;@   internal
iso2_rects_meet:
        ld a,(ix+O_COL)
        add a,(ix+O_COLS)
        cp (iy+O_COL)
        jr c,.no
        jr z,.no
        ld a,(iy+O_COL)
        add a,(iy+O_COLS)
        cp (ix+O_COL)
        jr c,.no
        jr z,.no
        ld a,(ix+O_TOP)
        add a,(ix+O_LINES)
        cp (iy+O_TOP)
        jr c,.no
        jr z,.no
        ld a,(iy+O_TOP)
        add a,(iy+O_LINES)
        cp (ix+O_TOP)
        jr c,.no
        jr z,.no
        scf
        ret
.no:    or a
        ret

; iso2_behind_yx (internal): carry if IY's box is behind IX's: it ends
; before IX's begins along x, y or z.
;@ iso2_behind_yx()
;@   clobbers AF
;@   cost 70..210
;@   internal
iso2_behind_yx:
        ld a,(iy+O_X)
        add a,(iy+O_W)
        dec a
        cp (ix+O_X)             ; IY.x + w - 1 < IX.x: carry
        ret c
        ld a,(iy+O_Y)
        add a,(iy+O_D)
        dec a
        cp (ix+O_Y)
        ret c
        ld a,(iy+O_Z)
        add a,(iy+O_H)
        dec a
        cp (ix+O_Z)
        ret

; iso2_sort (internal): ISO_LIST in drawing order (back to front).
; ISO_BEF[i] = the listed objects that are behind object i (and meet
; it); then repeatedly the first left with nothing left behind it (a
; cycle: the smallest x + y + z).
;@ iso2_sort()
;@   clobbers AF BC DE HL IX IY
;@   cost 150 + 400 per pair + 130 per step
;@   internal
iso2_sort:
        ld a,(ISO_N)
        cp 2
        ret c
        ld hl,ISO_BEF
        ld b,2*ISO_LMAX
.z:     ld (hl),0
        inc hl
        djnz .z
        ld c,0                  ; i
.i:     ld a,c
        ld hl,ISO_LIST
        call iso2_at
        ld ixl,a
        ld ixh,ISO_TAB/256
        ld b,c
        inc b                   ; j = i + 1
.j:     ld a,(ISO_N)
        cp b
        jr z,.ni
        ld a,b
        ld hl,ISO_LIST
        call iso2_at
        ld iyl,a
        ld iyh,ISO_TAB/256
        call iso2_rects_meet
        jr nc,.nj
        call iso2_behind_yx     ; IY (j) behind IX (i)?
        jr nc,.ij
        ld a,c                  ; BEF[i] |= bit j
        ld e,b
        call iso2_set_bef
        jr .nj
.ij:    push ix                 ; IX (i) behind IY (j)?
        push iy
        pop ix
        pop iy
        call iso2_behind_yx
        push ix
        push iy
        pop ix
        pop iy
        jr nc,.nj
        ld a,b                  ; BEF[j] |= bit i
        ld e,c
        call iso2_set_bef
.nj:    inc b
        jr .j
.ni:    inc c
        ld a,(ISO_N)
        dec a
        cp c
        jr nz,.i
        ; all left: (1 << N) - 1
        ld a,(ISO_N)
        call iso2_bit16
        dec hl
        ld (ISO_LEFT),hl
.pk:    ld c,0                  ; i
        ld de,1                 ; its bit
        ld hl,ISO_BEF
.pi:    ld a,(ISO_LEFT)
        and e
        ld b,a
        ld a,(ISO_LEFT+1)
        and d
        or b
        jr z,.pn                ; done already
        ld a,(ISO_LEFT)
        and (hl)
        ld b,a
        inc hl
        ld a,(ISO_LEFT+1)
        and (hl)
        dec hl
        or b
        jr z,.got               ; nothing left behind it
.pn:    inc hl
        inc hl
        inc c
        sla e
        rl d
        ld a,(ISO_N)
        cp c
        jr nz,.pi
        ; a cycle: the smallest x + y + z of those left
        call iso2_least
        ld a,c
        call iso2_bit16
        ex de,hl
.got:   ; C = the one, DE its bit: out, and off the left set
        ld hl,ISO_LEFT
        ld a,e
        cpl
        and (hl)
        ld (hl),a
        inc hl
        ld a,d
        cpl
        and (hl)
        ld (hl),a
        ld a,c
        ld hl,ISO_LIST
        call iso2_at
        push af                 ; its slot
        ld hl,(ISO_LEFT)
        ld a,h
        or l
        jr nz,.pk
        ; the stack has them, last on top: write the list back to front
        ld a,(ISO_N)
        ld e,a
        ld d,0
        ld hl,ISO_LIST-1
        add hl,de
        ld b,a
.w:     pop af
        ld (hl),a
        dec hl
        djnz .w
        ret

; iso2_at (internal): A = (HL + A).
;@ iso2_at(A=index:u8, HL=table:ptr) -> A=value:u8
;@   clobbers F HL
;@   cost 40
;@   internal
iso2_at:
        add a,l
        ld l,a
        jr nc,.n
        inc h
.n:     ld a,(hl)
        ret

; iso2_set_bef (internal): ISO_BEF[A] |= 1 << E.
;@ iso2_set_bef(A=index:u8, E=bit:u8)
;@   clobbers AF DE HL
;@   cost 150..400
;@   internal
iso2_set_bef:
        push af
        ld a,e
        call iso2_bit16
        ex de,hl                ; DE = the bit
        pop af
        add a,a
        ld hl,ISO_BEF
        add a,l
        ld l,a
        jr nc,.n
        inc h
.n:     ld a,(hl)
        or e
        ld (hl),a
        inc hl
        ld a,(hl)
        or d
        ld (hl),a
        ret

; iso2_least (internal): C = the one of those left (ISO_LEFT) whose box
; has the smallest x + y + z (a cycle broken by sum order).
;@ iso2_least() -> C=index:u8
;@   clobbers AF B DE HL IX
;@   cost 100 + 200 per object
;@   internal
iso2_least:
        ld b,0                  ; i
        ld e,$FF                ; the best sum so far (halves: a byte)
        ld c,0
        ld hl,ISO_LIST
.l:     push hl
        ld a,b
        call iso2_bit16
        ld a,(ISO_LEFT)
        and l
        ld d,a
        ld a,(ISO_LEFT+1)
        and h
        or d
        pop hl
        jr z,.n
        ld a,(hl)
        ld ixl,a
        ld ixh,ISO_TAB/256
        ld a,(ix+O_X)
        add a,(ix+O_Y)
        rra
        ld d,a
        ld a,(ix+O_Z)
        srl a
        add a,d
        cp e
        jr nc,.n
        ld e,a
        ld c,b
.n:     inc hl
        inc b
        ld a,(ISO_N)
        cp b
        jr nz,.l
        ret

; iso2_bit16 (internal): HL = 1 << A (A 0..16; 16 gives 0).
;@ iso2_bit16(A=n:u8) -> HL=bit:u16
;@   clobbers AF
;@   cost 40..400
;@   internal
iso2_bit16:
        ld hl,1
        or a
        ret z
.l:     add hl,hl
        dec a
        jr nz,.l
        ret

; iso2_draw_list (internal): the list's objects drawn into ISO_WORK in
; order, each clipped to ISO_R's lines.
;@ iso2_draw_list()
;@   clobbers AF BC DE HL IX IY
;@   cost 60 + 200 per object + 45 per line + 46 per byte
;@   internal
iso2_draw_list:
        ld a,(ISO_N)
        or a
        ret z
        ld hl,iso_drawn
        add a,(hl)
        ld (hl),a
        ld hl,ISO_LIST
        ld a,(ISO_N)
        ld b,a
.l:     push bc
        push hl
        ld a,(hl)
        ld ixl,a
        ld ixh,ISO_TAB/256
        call iso2_draw_r
        pop hl
        inc hl
        pop bc
        djnz .l
        ret

; iso2_draw_r (internal): IX drawn into ISO_WORK, clipped to ISO_R.
;@ iso2_draw_r()
;@   clobbers AF BC DE HL IX IY
;@   cost 300..1000 + 75 per line + 46 per byte
;@   internal
iso2_draw_r:
        ; lines: start = max(top, R.top), end = min(top + lines, R end)
        ld a,(ISO_RB)
        ld b,a
        ld a,(ix+O_TOP)
        add a,(ix+O_LINES)
        cp b
        jr c,.e
        ld a,b
.e:     ld b,a                  ; B = end
        ld a,(ISO_R+2)
        ld c,a
        ld a,(ix+O_TOP)
        cp c
        jr nc,.s
        ld a,c
.s:     ld c,a                  ; C = start
        ld a,b
        sub c
        ret z
        ret c
        ld b,a                  ; B = lines
        ; columns: from max(col, R.col) to min(col + w, R end)
        ld l,(ix+O_GFX)
        ld h,(ix+O_GFX+1)
        ld a,(hl)
        ld (ISO_T0),a           ; w: the frame's bytes a line
        add a,(ix+O_COL)
        ld e,a
        ld a,(ISO_RE)
        cp e
        jr c,.c1
        ld a,e
.c1:    ld e,a                  ; E = the end column
        ld a,(ISO_R)
        ld d,(ix+O_COL)
        cp d
        jr nc,.c0
        ld a,d
.c0:    ld d,a                  ; D = the first column
        ld a,e
        sub d
        ret z
        ret c
        ld (ISO_T0+1),a         ; the width drawn
        ; src = O_SRC + (start - top) * w * 2 + (first - col) * 2
        push bc
        ld a,d
        sub (ix+O_COL)
        add a,a
        ld l,(ix+O_SRC)
        ld h,(ix+O_SRC+1)
        add a,l
        ld l,a
        jr nc,.a0
        inc h
.a0:    ld a,c
        sub (ix+O_TOP)
        jr z,.k
        ld b,a
        ld a,(ISO_T0)
        add a,a
        push de
        ld e,a
        ld d,0
.m:     add hl,de
        djnz .m
        pop de
.k:     pop bc
        ; dst = ISO_WORK line start + first column
        push hl
        ld l,c
        ld h,ISO_LTAB/256
        ld a,(hl)
        inc h
        ld h,(hl)
        add a,d
        ld l,a
        jr nc,.d
        inc h
.d:     ex de,hl                ; DE = dst
        pop hl
        ; the source's skip a line: (w - width) * 2
        ld a,(ISO_T0)
        ld c,a
        ld a,(ISO_T0+1)
        neg
        add a,c
        add a,a
        ld ixl,a
        ld a,(ISO_T0+1)
        ld c,a
        ld a,ISO_W
        sub c
        ld c,a                  ; the gap to the next line
        ld a,(ISO_T0+1)
        jr iso2_blit_s

; iso2_blit (internal): B lines of A bytes (1-6) of (mask, ink) pairs
; from HL onto DE (ISO_W bytes a line; C = ISO_W - A).
;@ iso2_blit(HL=src:ptr, DE=dst:ptr, B=lines:u8, A=cols:u8, C=gap:u8)
;@   clobbers AF BC DE HL IX IY
;@   cost 120 + 75 per line + 46 per byte
;@   internal
iso2_blit:
        ld ixl,0
iso2_blit_s:                    ; (IXL: source bytes to skip a line)
        ; IY = the unrolled chain's entry: 7 bytes of code a byte
        push de
        ld e,a
        add a,a
        add a,a
        add a,a
        sub e                   ; A * 7
        ld e,a
        ld d,0
        push hl
        ld hl,.end
        or a
        sbc hl,de
        push hl
        pop iy
        pop hl                  ; the source
        pop de                  ; the destination
.line:  jp (iy)
        rept 6
        ld a,(de)
        and (hl)
        inc hl
        or (hl)
        inc hl
        ld (de),a
        inc de
        endr
.end:   ld a,e
        add a,c
        ld e,a
        jr nc,.nc
        inc d
.nc:    ld a,ixl
        add a,l
        ld l,a
        jr nc,.n2
        inc h
.n2:    djnz .line
        ret

; ---------------------------------------------------------------------
; iso_room: room HL (an iso_room record) drawn: its floor, walls and
; blocks into the background and onto the screen, the play area's
; attributes the room's colour. The blocks become objects (static,
; solid) in the highest free slots; other objects keep their slots,
; and are drawn at the next iso_frame. A = the blocks placed (carry: not
; all fitted).
;@ iso_room(HL=room:ptr<const iso_room_data>) -> A=blocks:u8
;@   clobbers AF AF' BC DE HL IX IY
;@   cost 300000..900000
;@   stack 24
;@   requires iso_init called
; ---------------------------------------------------------------------
iso_room:
        push hl
        ; statics out
        ld ix,ISO_TAB
        ld b,ISO_MAX
.u:     bit 1,(ix+O_FLAGS)
        jr z,.u1
        ld (ix+O_FLAGS),0
.u1:    ld (ix+O_COLS),0        ; nothing of the old room left to erase
        bit 0,(ix+O_FLAGS)
        jr z,.u2
        set 7,(ix+O_FLAGS)
.u2:    ld de,16
        add ix,de
        djnz .u
        ; the background cleared
        ld hl,ISO_BG
        ld de,ISO_BG+1
        ld bc,ISO_W*ISO_H-1
        ld (hl),0
        ldir
        pop iy                  ; IY = the room
        ; size
        ld a,(iy+1)
        call iso2_cells
        ld (iso_xmax),a
        ld a,(iy+2)
        call iso2_cells
        ld (iso_ymax),a
        ; the floor: every cell
        ld l,(iy+3)
        ld h,(iy+4)
        ld a,h
        or l
        jr z,.nofl
        ld (ISO_TMP+O_GFX),hl
        xor a
        ld (ISO_TMP+O_Z),a
        ld (ISO_TMP+O_H),a
        ld a,ISO_CELL
        ld (ISO_TMP+O_W),a
        ld (ISO_TMP+O_D),a
        ld c,0                  ; y
        ld d,(iy+2)
.fy:    ld b,0                  ; x
        ld e,(iy+1)
.fx:    ld a,b
        ld (ISO_TMP+O_X),a
        ld a,c
        ld (ISO_TMP+O_Y),a
        push bc
        push de
        call iso2_bg_tmp
        pop de
        pop bc
        ld a,b
        add a,ISO_CELL
        ld b,a
        dec e
        jr nz,.fx
        ld a,c
        add a,ISO_CELL
        ld c,a
        dec d
        jr nz,.fy
.nofl:  ; the walls: along x at y = 0, along y at x = 0
        xor a
        ld (ISO_TMP+O_Y),a
        ld (ISO_TMP+O_Z),a
        ld (ISO_TMP+O_D),a
        ld (ISO_TMP+O_H),a
        ld a,ISO_CELL
        ld (ISO_TMP+O_W),a
        ld l,(iy+5)
        ld h,(iy+6)
        ld (ISO_TMP+O_GFX),hl
        ld a,h
        or l
        jr z,.nowx
        ld c,(iy+9)             ; doors
        ld b,(iy+1)
        xor a
.wx:    ld (ISO_TMP+O_X),a
        srl c
        jr c,.wx1
        push af
        push bc
        call iso2_bg_tmp
        pop bc
        pop af
.wx1:   add a,ISO_CELL
        djnz .wx
.nowx:  xor a
        ld (ISO_TMP+O_X),a
        ld (ISO_TMP+O_W),a
        ld a,ISO_CELL
        ld (ISO_TMP+O_D),a
        ld l,(iy+7)
        ld h,(iy+8)
        ld (ISO_TMP+O_GFX),hl
        ld a,h
        or l
        jr z,.nowy
        ld c,(iy+10)
        ld b,(iy+2)
        xor a
.wy:    ld (ISO_TMP+O_Y),a
        srl c
        jr c,.wy1
        push af
        push bc
        call iso2_bg_tmp
        pop bc
        pop af
.wy1:   add a,ISO_CELL
        djnz .wy
.nowy:  ; the blocks: objects in the free slots from the top
        ld l,(iy+11)
        ld h,(iy+12)
        ld (ISO_T0),hl          ; the types
        ld b,(iy+13)
        push iy
        pop hl
        ld de,14
        add hl,de               ; HL = the first block
        ld c,0                  ; placed
        ld a,b
        or a
        jr z,.drawb
.b:     push bc
        push hl
        call iso2_free          ; IX = a free slot (NC), or carry
        pop hl
        pop bc
        jr c,.full
        ld (ix+O_FLAGS),ISO_SHOWN+ISO_STATIC+ISO_SOLID
        ld a,(hl)
        ld (ix+O_X),a
        inc hl
        ld a,(hl)
        ld (ix+O_Y),a
        inc hl
        ld a,(hl)
        ld (ix+O_Z),a
        inc hl
        ld a,(hl)               ; type
        ld (ix+O_KIND),a
        inc hl
        push hl
        ld e,a
        add a,a
        add a,a
        add a,e                 ; 5 x type
        ld e,a
        ld d,0
        ld hl,(ISO_T0)
        add hl,de
        ld a,(hl)
        ld (ix+O_W),a
        inc hl
        ld a,(hl)
        ld (ix+O_D),a
        inc hl
        ld a,(hl)
        ld (ix+O_H),a
        inc hl
        ld a,(hl)
        ld (ix+O_GFX),a
        inc hl
        ld a,(hl)
        ld (ix+O_GFX+1),a
        pop hl
        inc c
        djnz .b
        or a
        jr .drawb
.full:  scf
.drawb: push af                 ; carry: not all fitted
        push bc
        push iy
        call iso2_bg_blocks
        pop iy
        ; attributes, then the picture onto the screen
        pop bc
        pop af
        push af
        push bc
        ld a,(iy+0)
        call iso2_attrs
        call iso2_show_bg
        pop bc
        pop af
        ld a,c
        ret

; iso2_cells (internal): A = A cells in units (A x ISO_CELL).
;@ iso2_cells(A=cells:u8) -> A=units:u8
;@   clobbers F B
;@   cost 40..300
;@   internal
iso2_cells:
        or a
        ret z
        ld b,a
        xor a
.l:     add a,ISO_CELL
        djnz .l
        ret

; iso2_free (internal): IX = the highest free slot (flags 0, not
; marked); carry if none.
;@ iso2_free()
;@   clobbers AF BC DE
;@   cost 100..1200
;@   internal
iso2_free:
        ld ix,ISO_TAB+16*(ISO_MAX-1)
        ld b,ISO_MAX
        ld de,-16
.l:     ld a,(ix+O_FLAGS)
        or a
        ret z                   ; (NC)
        add ix,de
        djnz .l
        scf
        ret

; iso2_bg_tmp (internal): ISO_TMP's frame drawn into the background.
;@ iso2_bg_tmp()
;@   clobbers AF BC DE HL IX IY
;@   cost 800 + 45 per line + 46 per byte
;@   internal
iso2_bg_tmp:
        push iy
        ld ix,ISO_TMP
        ld (ix+O_FLAGS),ISO_SHOWN
        call iso2_bg_ix
        pop iy
        ret

; iso2_bg_ix (internal): IX's frame drawn whole into the background.
;@ iso2_bg_ix()
;@   clobbers AF BC DE HL IX IY
;@   cost 800 + 45 per line + 46 per byte
;@   internal
iso2_bg_ix:
        call iso2_rect
        ld a,(ix+O_COLS)
        or a
        ret z
        ld l,(ix+O_TOP)
        ld h,ISO_LTAB/256
        ld e,(hl)
        inc h
        ld d,(hl)
        ld hl,ISO_BG-ISO_WORK
        add hl,de
        ld e,(ix+O_COL)
        ld d,0
        add hl,de
        ex de,hl                ; DE = the background's byte
        ld l,(ix+O_GFX)
        ld h,(ix+O_GFX+1)
        ld a,(hl)
        ld (ISO_T0),a
        ld l,(ix+O_SRC)
        ld h,(ix+O_SRC+1)
        ld b,(ix+O_LINES)
        ld a,(ISO_T0)
        ld c,a
        ld a,ISO_W
        sub c
        ld c,a
        ld a,(ISO_T0)
        jp iso2_blit

; iso2_bg_blocks (internal): the static objects drawn into the
; background in x + y + z order (exact for blocks on the grid).
;@ iso2_bg_blocks()
;@   clobbers AF BC DE HL IX IY
;@   cost 2000 + 1500 per block
;@   internal
iso2_bg_blocks:
        ; mark each static (bit 6 = to draw)
        ld ix,ISO_TAB
        ld b,ISO_MAX
        ld de,16
.m:     bit 1,(ix+O_FLAGS)
        jr z,.m1
        set 6,(ix+O_FLAGS)
.m1:    add ix,de
        djnz .m
.next:  ; the marked one with the smallest x + y + z
        ld iy,0
        ld c,$FF                ; best (x + y + z) / 2
        ld ix,ISO_TAB
        ld b,ISO_MAX
.f:     bit 6,(ix+O_FLAGS)
        jr z,.f1
        ld a,(ix+O_X)
        add a,(ix+O_Y)
        rra
        ld l,a
        ld a,(ix+O_Z)
        srl a
        add a,l
        cp c
        jr nc,.f1
        ld c,a
        push ix
        pop iy
.f1:    ld de,16
        add ix,de
        djnz .f
        ld a,iyh
        or a
        ret z
        push iy
        pop ix
        res 6,(ix+O_FLAGS)
        call iso2_bg_ix
        jr .next

; iso2_attrs (internal): the play area's attributes A.
;@ iso2_attrs(A=colour:u8)
;@   clobbers AF BC DE HL
;@   cost 300 + 21 per cell
;@   internal
iso2_attrs:
        ld hl,$5800+32*(ISO_ROW/8)+ISO_COL
        ld c,ISO_H/8
        ld de,32-ISO_W
.r:     ld b,ISO_W
.c:     ld (hl),a
        inc hl
        djnz .c
        add hl,de
        dec c
        jr nz,.r
        ret

; iso2_show_bg (internal): the whole background onto the screen.
;@ iso2_show_bg()
;@   clobbers AF AF' BC DE HL
;@   cost 130000
;@   internal
iso2_show_bg:
        ld hl,ISO_BG
        ld de,ISO_WORK
        ld bc,ISO_W*ISO_H
        ldir
        xor a
        ld (ISO_R),a
        ld (ISO_R+2),a
        ld (ISO_GAP),a
        ld (ISO_GAP+1),a
        ld a,ISO_W
        ld (ISO_R+1),a
        ld a,ISO_H
        ld (ISO_R+3),a
        jp iso2_copy

; ---------------------------------------------------------------------
; iso_move: slot A moved E units along x, then C along y (i8 each),
; stopped by the room's edges (0 .. iso_xmax / iso_ymax) and by solid
; objects, touching them. An ISO_PUSHER pushes ISO_PUSH objects in its
; way the same distance (they stop at what they meet; nothing pushes
; two). A = ISO_BLOCK_X / Y (stopped short), ISO_EDGE_X / Y (by the
; room's edge), ISO_PUSHED.
;@ iso_move(A=slot:u8, E=dx:i8, C=dy:i8) -> A=result:u8
;@   clobbers AF BC DE HL IX IY
;@   cost 200 + 900..2000 per axis + 180 per object
;@   stack 20
; ---------------------------------------------------------------------
iso_move:
        push bc
        push de
        call iso2_ix
        xor a
        ld (ISO_RES),a
        pop de
        pop bc
        push bc
        push de
        ld hl,ISO_CAND
        ld (ISO_LP),hl
        call iso2_cands
        pop de
        ld a,e
        or a
        jr z,.y
        ld b,0                  ; axis x
        call iso2_axis
.y:     pop bc
        ld a,c
        or a
        jr z,.done
        ld e,c
        ld b,1                  ; axis y
        call iso2_axis
.done:  ld a,(ISO_RES)
        ret

; iso2_axis (internal): IX moved E (i8) along axis B (0 x, 1 y):
; clamped to the room, then back to touching whatever solid it now
; overlaps (pushing what may be pushed first). ISO_RES gets the bits.
;@ iso2_axis(E=d:i8, B=axis:u8)
;@   clobbers AF C D HL IY
;@   cost 900..2000 + 180 per object
;@   internal
iso2_axis:
        push ix
        pop hl
        ld a,b
        add a,O_X
        add a,l
        ld l,a                  ; HL = &position (records stay in a page)
        inc l
        inc l
        inc l
        ld d,(hl)               ; D = the size along the axis
        dec l
        dec l
        dec l
        ld a,(hl)
        push af                 ; where it was
        ld a,b
        or a
        ld a,(iso_xmax)
        jr z,.mx
        ld a,(iso_ymax)
.mx:    ld c,a                  ; C = the room's end
        ld a,(hl)
        bit 7,e
        jr nz,.neg
        add a,e                 ; the new position
        jr c,.hi
        ld (ISO_T0+1),a
        add a,d                 ; its end
        jr c,.hi
        cp c
        jr z,.ok
        jr nc,.hi
.ok:    ld a,(ISO_T0+1)
        jr .set
.hi:    ld a,c
        sub d
        call iso2_edge
        jr .set
.neg:   add a,e
        jr c,.set               ; (a carry: no borrow, still >= 0)
        xor a
        call iso2_edge
.set:   ld (hl),a
        ; each candidate (ISO_LP: iso2_cands's list)
        push hl
        ld hl,(ISO_LP)
        ld a,(hl)
        or a
        jr z,.none
        ld c,a
        ld iyh,ISO_TAB/256
.o:     inc hl
        ld a,(hl)
        ld iyl,a
        ex (sp),hl              ; HL = &position again
        call iso2_overlap3
        jr nc,.on
        call iso2_try_push      ; in the way: pushed if it may be,
        call iso2_overlap3
        call c,iso2_touch_back  ; or touched
.on:    ex (sp),hl
        dec c
        jr nz,.o
.none:  pop hl
        ld d,0
        pop af
        cp (hl)
        ret z                   ; (not moved: nothing to draw)
        set 7,(ix+O_FLAGS)
        ret

; iso2_cands (internal): the list at HL (a count, then the records'
; low bytes) = the solid objects other than IX that meet IX's box grown
; by E along x and C along y (i8 each): all it can touch moving so.
;@ iso2_cands(HL=list:ptr, E=dx:i8, C=dy:i8)
;@   clobbers AF BC DE HL IY
;@   cost 300 + 60..200 per object
;@   internal
iso2_cands:
        push hl
        ; ISO_T0: x0, x1, then y0, y1 in ISO_U (the grown box's ends)
        ld a,e
        ld d,(ix+O_W)
        ld b,(ix+O_X)
        call iso2_grow
        ld (ISO_T0),hl
        ld a,c
        ld d,(ix+O_D)
        ld b,(ix+O_Y)
        call iso2_grow
        ld (ISO_U),hl
        ld a,(ix+O_Z)
        ld (ISO_U+2),a
        add a,(ix+O_H)
        ld (ISO_U+3),a
        pop hl
        push hl
        inc hl                  ; the first entry
        ld c,0                  ; how many
        ld iy,ISO_TAB
        ld b,ISO_MAX
.o:     bit 2,(iy+O_FLAGS)
        jr z,.n
        ld a,iyl
        cp ixl
        jr z,.n
        ld a,(ISO_T0+1)         ; B.x < x1 and x0 < B.x + B.w
        cp (iy+O_X)
        jr z,.n
        jr c,.n
        ld a,(iy+O_X)
        add a,(iy+O_W)
        ld d,a
        ld a,(ISO_T0)
        cp d
        jr nc,.n
        ld a,(ISO_U+1)
        cp (iy+O_Y)
        jr z,.n
        jr c,.n
        ld a,(iy+O_Y)
        add a,(iy+O_D)
        ld d,a
        ld a,(ISO_U)
        cp d
        jr nc,.n
        ld a,(ISO_U+3)
        cp (iy+O_Z)
        jr z,.n
        jr c,.n
        ld a,(iy+O_Z)
        add a,(iy+O_H)
        ld d,a
        ld a,(ISO_U+2)
        cp d
        jr nc,.n
        ld a,iyl
        ld (hl),a
        inc hl
        inc c
.n:     ld a,iyl
        add a,16
        ld iyl,a
        djnz .o
        pop hl
        ld (hl),c
        ret

; iso2_grow (internal): L = B + min(A, 0) (at least 0), H = B + D +
; max(A, 0) (at most 255): an extent grown by a move of A (i8).
;@ iso2_grow(A=d:i8, B=start:u8, D=size:u8) -> HL=ends:u16
;@   clobbers AF
;@   cost 60..80
;@   internal
iso2_grow:
        bit 7,a
        jr nz,.neg
        ld l,b
        add a,b
        jr c,.top
        add a,d
        jr nc,.h
.top:   ld a,255
.h:     ld h,a
        ret
.neg:   add a,b
        jr c,.l
        xor a
.l:     ld l,a
        ld a,b
        add a,d
        jr nc,.h2
        ld a,255
.h2:    ld h,a
        ret

; iso2_edge (internal): axis B's edge and blocked bits into ISO_RES; A
; kept.
;@ iso2_edge(B=axis:u8)
;@   clobbers F
;@   cost 80
;@   internal
iso2_edge:
        push af
        push hl
        ld hl,ISO_RES
        ld a,b
        or a
        ld a,ISO_EDGE_X+ISO_BLOCK_X
        jr z,.x
        ld a,ISO_EDGE_Y+ISO_BLOCK_Y
.x:     or (hl)
        ld (hl),a
        pop hl
        pop af
        ret

; iso2_overlap3 (internal): carry if IX's and IY's boxes overlap.
;@ iso2_overlap3()
;@   clobbers AF
;@   cost 60..230
;@   internal
iso2_overlap3:
        ld a,(iy+O_X)
        add a,(iy+O_W)
        dec a
        cp (ix+O_X)             ; IY end - 1 < IX start: apart
        jr c,.no
        ld a,(ix+O_X)
        add a,(ix+O_W)
        dec a
        cp (iy+O_X)
        jr c,.no
        ld a,(iy+O_Y)
        add a,(iy+O_D)
        dec a
        cp (ix+O_Y)
        jr c,.no
        ld a,(ix+O_Y)
        add a,(ix+O_D)
        dec a
        cp (iy+O_Y)
        jr c,.no
        ld a,(iy+O_Z)
        add a,(iy+O_H)
        dec a
        cp (ix+O_Z)
        jr c,.no
        ld a,(ix+O_Z)
        add a,(ix+O_H)
        dec a
        cp (iy+O_Z)
        jr c,.no
        scf
        ret
.no:    or a
        ret

; iso2_try_push (internal): IY pushed by IX the same E along axis B, if
; IX may push and IY may be pushed (and nothing is being pushed now).
;@ iso2_try_push(E=d:i8, B=axis:u8)
;@   clobbers AF
;@   cost 40..3000
;@   internal
iso2_try_push:
        ld a,(ISO_PUSHOK)
        or a
        ret z
        bit 4,(ix+O_FLAGS)
        ret z
        bit 3,(iy+O_FLAGS)
        ret z
        push bc
        push de
        push hl
        ld a,(ISO_RES)
        push af
        xor a
        ld (ISO_PUSHOK),a
        ld a,(ix+O_FLAGS)       ; (the pusher is not in the crate's way)
        push af
        res 2,(ix+O_FLAGS)
        push ix
        push iy
        ld hl,(ISO_LP)
        push hl
        push iy
        pop ix
        ld a,b                  ; the crate's own candidates, moving E
        or a                    ; along axis B
        ld c,0
        jr z,.x
        ld c,e
        ld e,0
.x:     push de
        push bc
        ld hl,ISO_CAND2
        ld (ISO_LP),hl
        call iso2_cands
        pop bc
        pop de
        ld a,b
        or a
        jr z,.x2
        ld e,c
.x2:    call iso2_axis
        pop hl
        ld (ISO_LP),hl
        pop iy
        pop ix
        pop af
        ld (ix+O_FLAGS),a
        ld a,1
        ld (ISO_PUSHOK),a
        pop af
        or ISO_PUSHED
        ld (ISO_RES),a
        pop hl
        pop de
        pop bc
        ret

; iso2_touch_back (internal): IX (moved E along axis B, its position at
; HL) put back to touch IY; the axis's blocked bit set.
;@ iso2_touch_back(E=d:i8, B=axis:u8, HL=place:ptr)
;@   clobbers AF
;@   cost 150
;@   internal
iso2_touch_back:
        push de
        push hl
        push iy
        pop hl
        ld a,b
        add a,O_X
        add a,l
        ld l,a                  ; IY's position on the axis
        bit 7,e
        jr nz,.neg
        ld a,(hl)               ; moving up the axis: its start - my size
        pop hl
        push hl
        inc l
        inc l
        inc l
        sub (hl)
        jr nc,.set
        xor a
        jr .set
.neg:   ld a,(hl)               ; moving down: its start + its size
        inc l
        inc l
        inc l
        add a,(hl)
.set:   pop hl
        ld (hl),a
        pop de
        ld a,b
        or a
        ld a,ISO_BLOCK_X
        jr z,.x
        ld a,ISO_BLOCK_Y
.x:     push hl
        ld hl,ISO_RES
        or (hl)
        ld (hl),a
        pop hl
        ret

; ---------------------------------------------------------------------
; iso_fall: slot A moved E units up (E > 0) or down (E < 0), stopped by
; the floor (z = 0) or by a solid object (on its top, or under it).
; A = 1 if it was stopped (landed, or bumped its head), 0 if not.
;@ iso_fall(A=slot:u8, E=dz:i8) -> A=stopped:u8
;@   clobbers AF BC DE HL IX IY
;@   cost 300 + 180 per object
;@   stack 6
; ---------------------------------------------------------------------
iso_fall:
        push de
        call iso2_ix
        pop de
        ld c,0                  ; stopped
        ld a,e
        or a
        jr z,.done
        ld a,(ix+O_Z)
        ld (ISO_T0),a           ; where it was
        ld a,(ix+O_Z)
        add a,e
        bit 7,e
        jr z,.set
        jr c,.set               ; (down, no borrow: still >= 0)
        xor a
        inc c                   ; on the floor
.set:   ld (ix+O_Z),a
        ld iy,ISO_TAB
        ld b,ISO_MAX
.o:     ld a,iyl
        cp ixl
        jr z,.on
        ld a,(iy+O_FLAGS)
        and ISO_SOLID
        jr z,.on
        call iso2_overlap3
        jr nc,.on
        ld c,1
        ld a,(iy+O_Z)
        bit 7,e
        jr nz,.top
        sub (ix+O_H)            ; up: under it
        jr nc,.put
        xor a
        jr .put
.top:   add a,(iy+O_H)          ; down: on its top
.put:   ld (ix+O_Z),a
.on:    push de
        ld de,16
        add iy,de
        pop de
        djnz .o
        ld a,(ISO_T0)
        cp (ix+O_Z)
        jr z,.done
        set 7,(ix+O_FLAGS)
.done:  ld a,c
        ret

; ---------------------------------------------------------------------
; iso_touch: the first object from slot E on (other than A, shown or
; solid) whose box touches or overlaps slot A's; ISO_NONE if none. Call
; again from the answer + 1 for the next.
;@ iso_touch(A=slot:u8, E=first:u8) -> A=other:u8
;@   clobbers AF BC DE HL IX IY
;@   cost 200 + 250 per object
;@   stack 4
; ---------------------------------------------------------------------
iso_touch:
        ld d,a
        call iso2_ix
        ld a,e
        cp ISO_MAX
        jr nc,.none
        call iso_obj
        push hl
        pop iy
.l:     ld a,e
        cp d
        jr z,.n
        ld a,(iy+O_FLAGS)
        and ISO_SHOWN+ISO_SOLID
        jr z,.n
        ; touching: B start <= A end and A start <= B end on every axis
        ld a,(ix+O_X)
        add a,(ix+O_W)
        cp (iy+O_X)
        jr c,.n
        ld a,(iy+O_X)
        add a,(iy+O_W)
        cp (ix+O_X)
        jr c,.n
        ld a,(ix+O_Y)
        add a,(ix+O_D)
        cp (iy+O_Y)
        jr c,.n
        ld a,(iy+O_Y)
        add a,(iy+O_D)
        cp (ix+O_Y)
        jr c,.n
        ld a,(ix+O_Z)
        add a,(ix+O_H)
        cp (iy+O_Z)
        jr c,.n
        ld a,(iy+O_Z)
        add a,(iy+O_H)
        cp (ix+O_Z)
        jr c,.n
        ld a,e
        ret
.n:     ld bc,16
        add iy,bc
        inc e
        ld a,e
        cp ISO_MAX
        jr c,.l
.none:  ld a,ISO_NONE
        ret
