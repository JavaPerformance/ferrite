; =====================================================================
; Ferrite Game Kit 2 - scrolling (scl_): playfields that move, drawn
; again whole every update (the full-redraw model, docs/kit2/PLAN.md
; §4.11): up to SCL_MAX layers, each a band or window of the screen
; copied from a ring of pre-drawn lines at the camera's position.
; The playfield is one colour (attributes are the game's); sprites go on
; top with no erase (scl_stamp), since the next update draws the layer
; again anyway.
;
;       call scl_init           ; no layers; the turbo guard (a frame)
;       xor a
;       ld hl,hills             ; layer 0 from its definition (struct
;       call scl_layer          ; scl_def): a strip of hills, its ring
;   main: ...                   ; filled from its tiles now
;       call fr_update
;       ld hl,(cam_ox)          ; the camera: world pixels
;       ld de,(cam_oy)
;       call scl_move
;       call fr_begin
;       call scl_draw           ; first thing after the interrupt (48K)
;       ld a,PLAYER             ; sprites in the layers: no erase, clipped
;       call scl_stamp          ; to scl_view (stamp.asm)
;       call spr_frame          ; the sky's sprites, as always
;       call db_end
;
; Layers. A horizontal layer shows the picture `cols` bytes wide from
; byte column `col`, `lines` lines from line `top`, at x = the camera's
; x >> shift (shift 16 or more: still). Its ring holds 32 columns (256
; pixels): a pattern layer repeats every 256 pixels; a map layer
; (SCL_MAP) shows a map of any width, columns composed into the ring
; as the camera reaches them (at most 8 columns an update; more is a
; jump: all again). Steps are 8 pixels, or 2 with SCL_FINE: four phases
; of the ring, phase s the picture moved 2s pixels left (the spike's
; measured best way to move 2 pixels: K6.md). Line L of phase s is at
; ring + (L x phases + s) x stride; stride 32, or 64 with SCL_WIDE: a
; pattern's line twice (one copy run a line instead of two, 10 % faster,
; twice the memory), a map's ring 64 columns (a fine map layer shows
; cols + 1 ring columns: 32 columns wide, it must be wide). Ring size:
; phases x lines x stride, aligned to 32.
; A vertical layer (SCL_VERT) shows ring lines from y = the camera's y >>
; shift: a ring of mask + 1 lines (a power of two, 16-256; a map layer
; needs lines + 16 or more) of 32 bytes, page aligned; steps of 1 line.
;
; Maps and patterns are tile codes, one byte each, rows of `width` tiles
; (horizontal; lines / 8 rows) or of 32 tiles (vertical; `width` rows),
; drawn from glyph planes (8 planes of 256 bytes, page aligned: the
; Kit's GLYPHS layout). A pattern layer's ring is filled by scl_layer
; from the map's first 32 columns (or (mask + 1) / 8 rows); with map 0
; the ring is the game's to fill.
;
; Timing. scl_draw copies what changed since that screen last showed
; it (a layer whose step is the same is skipped). 128K: draw into the
; hidden screen (fr_begin / db_end): the flip hides the drawing. 48K:
; call scl_draw first after the interrupt; layers are drawn in order,
; a layer drawn ahead of the beam must be finished before the beam gets
; to its top (a band low on the screen: race ahead), a layer with
; SCL_CHASE waits until the beam has passed its top line and then copies
; behind it (the copy is slower than the beam: a full window). The wait
; is counted in T-states from the interrupt (a lower bound of the time
; spent: never too short at the normal speed). A turbo CPU (more spins
; a frame than SCL_TURBO, scl_guard) never waits: it draws at once,
; which may tear but never costs a frame; the 128K's flip needs no
; timing at all.
;
; Measured (tests/kit6_window.rs on the machines, docs/kit2/K6.md),
; medians: a 2-pixel 24 x 16-cell window 107 kT on the 48K (16.7 fps,
; chasing the beam), 91 kT on the 128K (25 fps); a 32 x 5-cell strip 31
; / 34 kT and a 3-layer band 22 / 38 kT (50 fps on both); a new map
; column of a 16-row window (all four phases) about 25 kT.
;
;@ module scroll uses core util
;@ config SCL_MAX 4
;@ config SCL_T0 400
;@ config SCL_TURBO 2400
;@ reserve SCL_TAB 32*SCL_MAX fast
;@ reserve SCL_VARS 32 fast
; =====================================================================
        assert SCL_MAX >= 1 && SCL_MAX <= 8

;@ struct scl_def 16
;@   field top:u8 @0
;@   field lines:u8 @1
;@   field col:u8 @2
;@   field cols:u8 @3
;@   field shift:u8 @4
;@   field flags:u8 @5
;@   field ring:ptr @6
;@   field map:ptr<const u8> @8
;@   field width:u16 @10
;@   field glyphs:ptr<const u8> @12
;@   field mask:u8 @14
;@ struct scl_state 32
;@   field top:u8 @L_TOP
;@   field lines:u8 @L_LINES
;@   field col:u8 @L_COL
;@   field cols:u8 @L_COLS
;@   field shift:u8 @L_SHIFT
;@   field flags:u8 @L_FLAGS
;@   field ring:ptr @L_RING
;@   field map:ptr<const u8> @L_MAP
;@   field width:u16 @L_W
;@   field glyphs:ptr<const u8> @L_GLY
;@   field mask:u8 @L_MASK
;@   field pos:u16 @L_POS readonly by scl_draw
;@   field at0:u16 @L_AT0 readonly by scl_draw
;@   field at1:u16 @L_AT1 readonly by scl_draw
;@ struct scl_rect 4
;@   field left:u8 @0
;@   field right:u8 @1
;@   field top:u8 @2
;@   field bottom:u8 @3
;@ var scl_layers:scl_state[SCL_MAX]
;@ var scl_x:u16
;@ var scl_y:u16
;@ var scl_turbo:u8
;@ var scl_spins:u16
;@ var scl_clip:scl_rect
;@ const SCL_FINE
;@ const SCL_WIDE
;@ const SCL_MAP
;@ const SCL_VERT
;@ const SCL_CHASE
;@ const SCL_OFF
;@ const SCL_STILL
SCL_FINE    equ 1               ; horizontal: 2-pixel steps (4 phases)
SCL_WIDE    equ 2               ; horizontal: 64-byte ring lines
SCL_MAP     equ 4               ; composed from a map as it moves
SCL_VERT    equ 8               ; vertical
SCL_CHASE   equ 16              ; 48K: copy behind the beam
SCL_OFF     equ 128             ; not drawn
SCL_STILL   equ 16              ; shift: never moves

scl_layers  equ SCL_TAB
L_TOP       equ 0               ; the definition (scl_def) ...
L_LINES     equ 1
L_COL       equ 2
L_COLS      equ 3
L_SHIFT     equ 4
L_FLAGS     equ 5
L_RING      equ 6
L_MAP       equ 8
L_W         equ 10
L_GLY       equ 12
L_MASK      equ 14
L_DIR       equ 15              ; map layers: 1 = last moved back (left, up)
L_POS       equ 16              ; ... the position last worked out
L_AT0       equ 18              ; the step shown on screen 0 ($FFFF: none)
L_AT1       equ 20              ;   on screen 1
L_C0        equ 22              ; map layers: the map column (row) at the
L_RLO       equ 24              ;   ring column (row) L_RLO,
L_N         equ 25              ;   L_N of them composed from there
L_LS        equ 26              ; word: the ring's line step (phases x stride)
L_ROWS      equ 28              ; horizontal: tile rows (lines / 8)
L_NEED      equ 29              ; map layers: columns (rows) shown
L_O         equ 30              ; map layers: the ring column (row) shown first
L_RMASK     equ 31              ; ring columns (rows) - 1
SCL_SIZE    equ 32

scl_x       equ SCL_VARS+0      ; word: the camera (world pixels)
scl_y       equ SCL_VARS+2
scl_turbo   equ SCL_VARS+4      ; 1: a turbo CPU (scl_guard)
scl_spins   equ SCL_VARS+5      ; word: scl_guard's spins in a frame
scl_clip    equ SCL_VARS+7      ; 4: scl_stamp's clip (spr_clip's form)
scl_t       equ SCL_VARS+11     ; word: T-states since the interrupt, at least
scl2_c      equ SCL_VARS+13     ; word: the column (row) the layer needs
scl2_wl     equ SCL_VARS+15     ; vertical: lines to the ring's end
scl2_ml     equ SCL_VARS+16     ;   the ring's lines (0: 256)
scl2_vs     equ SCL_VARS+17     ; word: its first line's first byte shown
scl2_k      equ SCL_VARS+19     ; a counter
scl2_d      equ SCL_VARS+20     ; map layers: the view's offset from c0

; ---------------------------------------------------------------------
; scl_init: every layer off, the camera at 0, 0, scl_view the whole
; screen; then scl_guard (one frame).
;@ scl_init()
;@   clobbers AF BC DE HL
;@   stack 2
;@   requires kit_init called, interrupts on
; ---------------------------------------------------------------------
scl_init:
        ld hl,SCL_TAB
        ld bc,SCL_SIZE*SCL_MAX
        xor a
        call memset
        ld hl,SCL_VARS
        ld bc,32
        xor a
        call memset
        ld hl,SCL_TAB+L_FLAGS
        ld de,SCL_SIZE
        ld b,SCL_MAX
.off:   ld (hl),SCL_OFF
        add hl,de
        djnz .off
        ld hl,32*256
        ld (scl_clip),hl        ; columns 0-32
        ld hl,192*256
        ld (scl_clip+2),hl      ; lines 0-192
        jp scl_guard

; ---------------------------------------------------------------------
; scl_guard: A = 1 for a turbo CPU (scl_turbo; scl_spins the count):
; spins of 35 T counted from one interrupt to the next, more than
; SCL_TURBO (a Spectrum makes about 1,900-2,050). Again whenever the
; speed may have changed; a turbo CPU never waits for the beam.
;@ scl_guard() -> A=turbo:u8
;@   clobbers F C HL
;@   requires interrupts on
; ---------------------------------------------------------------------
scl_guard:
        halt
        ld a,(frames)
        ld c,a
        ld hl,0
.s:     inc hl
        ld a,(frames)
        cp c
        jr z,.s
        ld (scl_spins),hl
        ld a,h
        cp SCL_TURBO/256
        jr nz,.c
        ld a,l
        cp SCL_TURBO&255
.c:     ld a,0
        jr c,.n
        inc a
.n:     ld (scl_turbo),a
        ret

; ---------------------------------------------------------------------
; scl_layer: layer A (0 - SCL_MAX-1) from definition HL (struct scl_def,
; copied); nothing composed or shown yet. A pattern layer with a map has
; its ring filled now (H: 32 columns, all phases; V: all rows).
;@ scl_layer(A=layer:u8, HL=def:ptr<const scl_def>)
;@   clobbers AF BC DE HL IY BC' DE'
;@   cost 900..1100 + ~315 per byte
;@   stack 12
;@   requires layer < SCL_MAX
; ---------------------------------------------------------------------
scl_layer:
        push ix
        push hl
        call scl2_ptr
        pop hl
        push ix
        pop de
        ld bc,16
        ldir
        ld a,$FF
        ld (ix+L_AT0),a
        ld (ix+L_AT0+1),a
        ld (ix+L_AT1),a
        ld (ix+L_AT1+1),a
        xor a
        ld (ix+L_N),a
        ld (ix+L_DIR),a
        ld (ix+L_RLO),a
        ld (ix+L_C0),a
        ld (ix+L_C0+1),a
        ld (ix+L_POS),a
        ld (ix+L_POS+1),a
        ld a,(ix+L_LINES)
        rrca
        rrca
        rrca
        and 31
        ld (ix+L_ROWS),a
        bit 3,(ix+L_FLAGS)
        jr nz,.v
        ld (ix+L_RMASK),31      ; horizontal: 32 columns, stride 32 / 64,
        ld hl,32                ; 1 or 4 phases
        bit 1,(ix+L_FLAGS)
        jr z,.s
        add hl,hl
        bit 2,(ix+L_FLAGS)      ; a wide map: 64 columns of its own
        jr z,.s
        ld (ix+L_RMASK),63
.s:
        bit 0,(ix+L_FLAGS)
        jr z,.ls
        add hl,hl
        add hl,hl
.ls:    ld (ix+L_LS),l
        ld (ix+L_LS+1),h
        ld a,(ix+L_FLAGS)       ; columns shown: cols (+ 1 fine)
        and SCL_FINE
        add a,(ix+L_COLS)
        jr .need
.v:     ld a,(ix+L_FLAGS)       ; vertical: 1 line step, no phases
        and $FF-SCL_FINE-SCL_WIDE
        ld (ix+L_FLAGS),a
        ld (ix+L_LS),32
        ld (ix+L_LS+1),0
        ld a,(ix+L_MASK)        ; ring rows - 1
        rrca
        rrca
        rrca
        and 31
        ld (ix+L_RMASK),a
        ld a,(ix+L_LINES)       ; rows shown: (lines + 7) / 8 + 1
        add a,7
        rra
        rrca
        rrca
        and 63
        inc a
.need:  ld (ix+L_NEED),a
        bit 2,(ix+L_FLAGS)
        jr nz,.done             ; a map layer: composed as it moves
        ld a,(ix+L_MAP)
        or (ix+L_MAP+1)
        call nz,scl2_fill
.done:  pop ix
        ret

; scl2_ptr (internal): IX = layer A.
;@ scl2_ptr(A=layer:u8) -> IX=layer_ptr:ptr<scl_state>
;@   clobbers AF DE
;@   cost 87
;@   internal
scl2_ptr:
        add a,a
        add a,a
        add a,a
        add a,a
        add a,a
        ld e,a
        ld d,0
        ld ix,SCL_TAB
        add ix,de
        ret

; scl2_fill (internal): a pattern layer's whole ring from its map: 32
; columns (all phases), or every ring row.
;@ scl2_fill(IX=layer_ptr:ptr<scl_state>)
;@   clobbers AF BC DE HL IY BC' DE'
;@   stack 8
;@   internal
scl2_fill:
        xor a
.c:     push af
        ld l,a
        ld h,0
        call scl2_comp          ; column (row) A from map column (row) A
        pop af
        inc a
        cp (ix+L_RMASK)
        jr z,.c
        jr c,.c
        bit 0,(ix+L_FLAGS)      ; fine: the phases of every column
        ret z
        xor a
.p:     push af
        call scl2_hph
        pop af
        inc a
        cp 32
        jr c,.p
        ret

; ---------------------------------------------------------------------
; scl_move: the camera at x, y (world pixels): every layer's position
; at the next scl_draw.
;@ scl_move(HL=x:u16, DE=y:u16)
;@   cost 46
; ---------------------------------------------------------------------
scl_move:
        ld (scl_x),hl
        ld (scl_y),de
        ret

; ---------------------------------------------------------------------
; scl_dirty: layer A is drawn again on both screens at the next
; scl_draw (the game drew over it).
;@ scl_dirty(A=layer:u8)
;@   clobbers AF DE
;@   cost 209
;@   stack 4
;@   requires layer < SCL_MAX
; ---------------------------------------------------------------------
scl_dirty:
        push ix
        call scl2_ptr
        ld a,$FF
        ld (ix+L_AT0),a
        ld (ix+L_AT0+1),a
        ld (ix+L_AT1),a
        ld (ix+L_AT1+1),a
        pop ix
        ret

; ---------------------------------------------------------------------
; scl_retile: the game changed layer A's map at column HL (a vertical
; layer: row HL): if its ring holds that column, it is composed again
; (fine: its phases and the phases of the one before it too) and the
; layer drawn again on both screens at the next scl_draw. A pattern
; layer holds all of its 32 columns (rows: (mask + 1) / 8); a map layer
; the ones near the camera (the others are composed from the map when
; the camera gets there anyway). About 3,700 T a column of a fine
; 8-line layer (map column, phases), 830 when the ring has it not.
;@ scl_retile(A=layer:u8, HL=place:u16)
;@   clobbers AF BC DE HL IY BC' DE'
;@   stack 10
;@   requires layer < SCL_MAX
; ---------------------------------------------------------------------
scl_retile:
        push ix
        push hl
        call scl2_ptr
        pop hl
        bit 2,(ix+L_FLAGS)
        jr nz,.map
        ld a,(ix+L_RMASK)       ; a pattern: the ring holds column (row)
        and l                   ; HL & its mask
        jr .go
.map:   ld a,(ix+L_N)           ; a map: d = HL - c0 (mod width) < n?
        or a
        jr z,.out
        push hl
        ld e,(ix+L_C0)
        ld d,(ix+L_C0+1)
        or a
        sbc hl,de
        jr nc,.d
        ld e,(ix+L_W)
        ld d,(ix+L_W+1)
        add hl,de
.d:     ld a,h
        or a
        jr nz,.no
        ld a,l
        cp (ix+L_N)
        jr nc,.no
        pop hl                  ; ring column (row) L_RLO + d
        add a,(ix+L_RLO)
        and (ix+L_RMASK)
        jr .go
.no:    pop hl
        jr .out
.go:    push af
        call scl2_comp          ; phase 0
        pop af
        ld b,(ix+L_FLAGS)       ; fine and horizontal: the phases of this
        bit 3,b                 ; column and the one before
        jr nz,.dirty
        bit 0,b
        jr z,.dirty
        push af
        call scl2_hph
        pop af
        dec a
        and (ix+L_RMASK)
        call scl2_hph
.dirty: ld a,$FF
        ld (ix+L_AT0),a
        ld (ix+L_AT0+1),a
        ld (ix+L_AT1),a
        ld (ix+L_AT1+1),a
.out:   pop ix
        ret

; ---------------------------------------------------------------------
; scl_view: scl_stamp draws in byte columns left .. right - 1, lines
; top .. bottom - 1 (scl_init: the whole screen); usually the layers'
; band, the sky being Sprites 2's (spr_view).
;@ scl_view(A=left:u8, E=right:u8, C=top:u8, B=bottom:u8)
;@   clobbers HL
;@   cost 66
;@   requires left < right <= 32, top < bottom <= 192
; ---------------------------------------------------------------------
scl_view:
        ld hl,scl_clip
        ld (hl),a
        inc hl
        ld (hl),e
        inc hl
        ld (hl),c
        inc hl
        ld (hl),b
        ret

; ---------------------------------------------------------------------
; scl_draw: every layer that is on, drawn into the draw screen at the
; camera's position (scl_move) unless that screen shows it already:
; map columns (rows) composed first, the 48K's wait for the beam
; (SCL_CHASE). The cost is one layer drawn (flat; contention adds
; 10-20 % while the picture is shown): 140 T a line, 200 when the copy
; wraps round the ring (narrower than 32, not SCL_WIDE); each other
; layer drawn adds its own, a layer skipped about 250 (one: 830 in all).
; A new map column costs about 90 T a line (fine: 270, all phases), a
; new row of a vertical map 330 T a column.
;@ scl_draw()
;@   clobbers AF B DE HL IY BC' DE'
;@   cost 2000..2600 + 16 per byte + 135..205 per line
;@   stack 18
;@   requires scl_init called, the right screen paged (db_begin)
; ---------------------------------------------------------------------
scl_draw:
        push ix
        ld hl,SCL_T0
        ld (scl_t),hl
        ld ix,SCL_TAB
        ld b,SCL_MAX
.l:     push bc
        bit 7,(ix+L_FLAGS)
        call z,scl2_draw1
        ld de,SCL_SIZE
        add ix,de
        pop bc
        djnz .l
        pop ix
        ret

; scl2_draw1 (internal): layer IX, as scl_draw.
;@ scl2_draw1(IX=layer_ptr:ptr<scl_state>)
;@   clobbers AF BC DE HL IY BC' DE'
;@   stack 12
;@   internal
scl2_draw1:
        call scl2_pos           ; HL = the position
        ld (ix+L_POS),l
        ld (ix+L_POS+1),h
        ld a,l                  ; the step it shows: H 8 or 2 pixels, V 1
        bit 3,(ix+L_FLAGS)
        jr nz,.k
        and $F8
        bit 0,(ix+L_FLAGS)
        jr z,.k
        ld a,l
        and $FE
.k:     ld e,a
        ld d,h                  ; DE = the step
        ld a,(draw_buf)
        or a
        ld bc,L_AT0
        jr z,.b0
        ld bc,L_AT1
.b0:    push ix
        pop hl
        add hl,bc               ; HL = what this screen shows
        ld a,(hl)
        cp e
        jr nz,.go
        inc hl
        ld a,(hl)
        cp d
        ret z                   ; that already
        dec hl
.go:    ld (hl),e
        inc hl
        ld (hl),d
        ld l,(ix+L_POS)         ; map columns first: the wait then starts
        ld h,(ix+L_POS+1)       ; the copy itself behind the beam
        bit 2,(ix+L_FLAGS)
        call nz,scl2_feed
        call scl2_wait
        ld l,(ix+L_POS)
        ld h,(ix+L_POS+1)
        bit 3,(ix+L_FLAGS)
        jr nz,.v
        call scl2_ch
        jr .a
.v:     call scl2_cv
.a:     bit 2,(ix+L_FLAGS)      ; a map: the next column (row) ready
        call nz,scl2_ahead
        ld a,(db_on)            ; racing the beam: the time, at least
        ld hl,scl_turbo         ; 16 x lines x (cols + 8)
        or (hl)
        ret nz
        ld a,(ix+L_COLS)
        add a,8
        ld e,a
        ld a,(ix+L_LINES)
        call mul8
        ld b,4
.t4:    add hl,hl
        jr c,.big
        djnz .t4
        ld de,(scl_t)
        add hl,de
        jr nc,.tt
.big:   ld hl,$FFFF
.tt:    ld (scl_t),hl
        ret

; scl2_pos (internal): HL = layer IX's position: the camera's x (y) >>
; shift; a map layer's within its map (width x 8 pixels).
;@ scl2_pos(IX=layer_ptr:ptr<scl_state>) -> HL=place:u16
;@   clobbers AF B DE
;@   internal
scl2_pos:
        ld hl,(scl_x)
        bit 3,(ix+L_FLAGS)
        jr z,.x
        ld hl,(scl_y)
.x:     ld a,(ix+L_SHIFT)
        cp SCL_STILL
        jr c,.s
        ld hl,0
        ret
.s:     or a
        jr z,.m
        ld b,a
.sh:    srl h
        rr l
        djnz .sh
.m:     bit 2,(ix+L_FLAGS)
        ret z
        ld e,(ix+L_W)
        ld d,(ix+L_W+1)
        ex de,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ex de,hl                ; DE = the map's pixels
.w:     or a
        sbc hl,de
        jr nc,.w
        add hl,de
        ret

; scl2_wait (internal): the 48K's chase: a SCL_CHASE layer waits (no
; double buffer, no turbo) until the beam has passed its top line, by
; the T-states counted since the interrupt (scl_t, a lower bound).
; The 128K's frame (228 T a line, display from 14,364) is the longer:
; the wait is never short on either.
;@ scl2_wait(IX=layer_ptr:ptr<scl_state>)
;@   clobbers AF B DE HL
;@   stack 2
;@   internal
scl2_wait:
        bit 4,(ix+L_FLAGS)
        ret z
        ld a,(db_on)
        ld hl,scl_turbo
        or (hl)
        ret nz
        ld a,(ix+L_TOP)
        inc a
        ld e,228
        call mul8
        ld de,14364
        add hl,de               ; HL = when the beam has passed the top
        ld de,(scl_t)
        or a
        sbc hl,de
        ret c
        ret z
        add hl,de
        ld (scl_t),hl
        sbc hl,de               ; (carry clear) HL = the wait
        ld b,5
.d:     srl h
        rr l
        djnz .d
        inc hl
.w:     dec hl                  ; 32 T a turn
        ld a,h
        or l
        nop
        nop
        jp nz,.w
        ret

; ---------------------------------------------------------------------
; The copies. scl2_ldi: an LDI for each byte, entered at 2 x (32 - n)
; for n bytes.
;@ scl2_ldi(HL=src:ptr, DE=dst:ptr) -> HL=src_end:ptr, DE=dst_end:ptr
;@   clobbers F BC
;@   cost 10..522
;@   internal
scl2_ldi:
        rept 32
        ldi
        endr
        ret

; scl2_entry (internal): HL = scl2_ldi's entry for A bytes (0-32).
;@ scl2_entry(A=n:u8) -> HL=entry:ptr
;@   clobbers AF
;@   cost 55
;@   pure
;@   internal
scl2_entry:
        neg
        add a,32
        add a,a
        add a,scl2_ldi&255
        ld l,a
        ld a,scl2_ldi/256
        adc a,0
        ld h,a
        ret

; scl2_addr (internal): DE = the draw screen's address of line B, byte
; column C.
;@ scl2_addr(B=y:u8, C=col:u8) -> DE=addr:ptr
;@   clobbers AF
;@   cost 104
;@   pure
;@   internal
scl2_addr:
        ld a,b
        and 7
        ld d,a
        ld a,b
        rra
        rra
        rra
        and $18
        or d
        ld d,a
        ld a,(scr_hi)
        or d
        ld d,a
        ld a,b
        rla
        rla
        and $E0
        or c
        ld e,a
        ret

; scl2_ch (internal): horizontal layer IX at position HL: each line one
; LDI run (from ring column o), or two when it wraps round the ring.
;@ scl2_ch(IX=layer_ptr:ptr<scl_state>, HL=place:u16)
;@   clobbers AF BC DE HL
;@   stack 8
;@   internal
;@ patch scl2_ch.r1 -> scl2_ldi
;@ patch scl2_ch.r2 -> scl2_ldi
;@ patch scl2_ch.r3 -> scl2_ldi
;@ patch scl2_ch.j -> scl2_ch.l1 scl2_ch.l2
scl2_ch:
        ld e,0                  ; E = the phase's offset: s x stride
        bit 0,(ix+L_FLAGS)
        jr z,.p
        ld a,l
        rrca
        and 3
        jr z,.p
        ld b,a
        ld d,32                 ; s x the stride (wide: 64)
        bit 1,(ix+L_FLAGS)
        jr z,.d
        ld d,64
.d:     xor a
.ps:    add a,d
        djnz .ps
        ld e,a
.p:     ld a,(ix+L_O)           ; C = o, the ring column at the left
        bit 2,(ix+L_FLAGS)
        jr nz,.o
        ld a,l
        rrca
        rrca
        rrca
        and 31
.o:     ld c,a
        add a,e
        ld e,a
        ld d,0
        ld l,(ix+L_RING)
        ld h,(ix+L_RING+1)
        add hl,de
        push hl                 ; the source's first line
        ld l,(ix+L_LS)
        ld h,(ix+L_LS+1)
        ld (.s1+1),hl
        ld (.s2+1),hl
        ld a,(ix+L_RMASK)       ; the ring's columns
        inc a
        neg
        ld (.k+1),a
        neg
        sub c
        ld b,(ix+L_COLS)
        ld h,a
        ld a,(ix+L_FLAGS)       ; a wide pattern (each line twice):
        and SCL_WIDE|SCL_MAP    ; always one run
        cp SCL_WIDE
        ld a,h
        jr z,.one
        cp b
        jr nc,.one
        ld c,a                  ; two: 32 - o, then cols - (32 - o)
        call scl2_entry
        ld (.r2+1),hl
        ld a,b
        sub c
        call scl2_entry
        ld (.r3+1),hl
        ld hl,.l2
        jr .go
.one:   ld a,b
        call scl2_entry
        ld (.r1+1),hl
        ld hl,.l1
.go:    ld (.j+1),hl
        ld b,(ix+L_TOP)
        ld c,(ix+L_COL)
        call scl2_addr          ; DE = the screen
        ld a,(ix+L_LINES)
        pop hl
        push ix
        ld ixl,a
.j:     jp .l1                  ; (patched: .l1 / .l2)
.l1:    push hl
        push de
.r1:    call scl2_ldi           ; (patched: cols bytes)
        pop de
        pop hl
.s1:    ld bc,0                 ; (patched: the line step)
        add hl,bc
        inc d
        ld a,d
        and 7
        jr nz,.n1
        ld a,e
        add a,32
        ld e,a
        jr c,.n1
        ld a,d
        sub 8
        ld d,a
.n1:    dec ixl
        jp nz,.l1
        pop ix
        ret
.l2:    push hl
        push de
.r2:    call scl2_ldi           ; (patched: to the ring line's end)
.k:     ld bc,-32               ; (patched: back by the ring's columns)
        add hl,bc
.r3:    call scl2_ldi           ; (patched: the rest, from its start)
        pop de
        pop hl
.s2:    ld bc,0                 ; (patched: the line step)
        add hl,bc
        inc d
        ld a,d
        and 7
        jr nz,.n2
        ld a,e
        add a,32
        ld e,a
        jr c,.n2
        ld a,d
        sub 8
        ld d,a
.n2:    dec ixl
        jp nz,.l2
        pop ix
        ret

; scl2_cv (internal): vertical layer IX at position HL: screen line k
; from ring line (first + k) & mask, back to the ring's start at its end.
;@ scl2_cv(IX=layer_ptr:ptr<scl_state>, HL=place:u16)
;@   clobbers AF BC DE HL
;@   stack 6
;@   internal
;@ patch scl2_cv.c -> scl2_ldi
scl2_cv:
        ld a,l
        bit 2,(ix+L_FLAGS)
        jr z,.r
        and 7                   ; a map: the ring row shown first, + pos & 7
        ld b,a
        ld a,(ix+L_O)
        add a,a
        add a,a
        add a,a
        add a,b
.r:     and (ix+L_MASK)
        ld c,a                  ; C = the first ring line
        ld a,(ix+L_MASK)
        inc a
        ld (scl2_ml),a
        sub c
        ld (scl2_wl),a          ; lines to the ring's end (0: 256)
        ld l,c
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld e,(ix+L_COL)
        ld d,0
        add hl,de
        ld e,(ix+L_RING)
        ld d,(ix+L_RING+1)
        push de
        add hl,de
        ex (sp),hl              ; (sp) = the source
        ld e,(ix+L_COL)
        ld d,0
        add hl,de
        ld (scl2_vs),hl         ; the ring's first line, from col
        ld a,32
        sub (ix+L_COLS)
        ld (.s+1),a
        ld a,(ix+L_COLS)
        call scl2_entry
        ld (.c+1),hl
        ld b,(ix+L_TOP)
        ld c,(ix+L_COL)
        call scl2_addr
        ld a,(ix+L_LINES)
        pop hl
        push ix
        ld ixl,a
        ld a,(scl2_wl)
        ld ixh,a
.l:     push de
.c:     call scl2_ldi           ; (patched: cols bytes)
        pop de
.s:     ld bc,0                 ; (patched: 32 - cols)
        add hl,bc
        dec ixh
        jr nz,.d
        ld hl,(scl2_vs)         ; the ring's end: its first line again
        ld a,(scl2_ml)
        ld ixh,a
.d:     inc d
        ld a,d
        and 7
        jr nz,.n
        ld a,e
        add a,32
        ld e,a
        jr c,.n
        ld a,d
        sub 8
        ld d,a
.n:     dec ixl
        jp nz,.l
        pop ix
        ret

; ---------------------------------------------------------------------
; Map layers. The ring holds map columns (rows) c0 .. c0 + n - 1 from
; ring column (row) L_RLO. scl2_feed (internal): the view's first, c =
; HL >> 3, is d = c - c0 into it (L_O = L_RLO + d), with NEED there
; from it: what is missing composed (forward: on the right, the left
; dropped when the ring is full; back by up to 8: on the left); a jump
; of more starts again. scl2_ahead then composes the next one past the
; view (L_DIR's way) after the copy, so that a steady scroll never
; composes between the 48K's wait and its copy.
;@ scl2_feed(IX=layer_ptr:ptr<scl_state>, HL=place:u16)
;@   clobbers AF BC DE HL IY BC' DE'
;@   stack 10
;@   internal
scl2_feed:
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l                    ; HL = c
        ld (scl2_c),hl
        ld a,(ix+L_N)
        or a
        jr z,.reset
        ld e,(ix+L_C0)
        ld d,(ix+L_C0+1)
        or a
        sbc hl,de               ; d = c - c0 (mod width)
        jr nc,.d
        ld e,(ix+L_W)
        ld d,(ix+L_W+1)
        add hl,de
.d:     ld a,h
        or a
        jr nz,.back
        ld a,l
        cp 33
        jr nc,.back
        or a                    ; forward (or still)
        jr z,.have
        ld (ix+L_DIR),0
        jr .have
.back:  ex de,hl                ; back by width - d, up to 8
        ld l,(ix+L_W)
        ld h,(ix+L_W+1)
        or a
        sbc hl,de
        ld a,h
        or a
        jr nz,.reset
        ld a,l
        cp 9
        jr nc,.reset
        ld (ix+L_DIR),1
        ld b,a
.bk:    push bc
        call scl2_back1
        pop bc
        djnz .bk
        xor a
        jr .have
.reset: ld hl,(scl2_c)          ; all again from c
        ld (ix+L_C0),l
        ld (ix+L_C0+1),h
        xor a
        ld (ix+L_RLO),a
        ld (ix+L_N),a
.have:  ld (scl2_d),a
.f:     ld a,(scl2_d)           ; d + need <= n: there
        add a,(ix+L_NEED)
        cp (ix+L_N)
        jr z,.ok
        jr c,.ok
        ld a,(ix+L_RMASK)       ; room for one more?
        cp (ix+L_N)
        jr c,.drop
        call scl2_fwd1
        jr .f
.drop:  call scl2_drop          ; the ring full: the leftmost goes
        ld hl,scl2_d
        dec (hl)
        jr .f
.ok:    ld a,(scl2_d)
        add a,(ix+L_RLO)
        and (ix+L_RMASK)
        ld (ix+L_O),a
        ret

; scl2_ahead (internal): after the copy, one more column (row) past the
; view the way it last moved, if there is none (scl2_d: the view's
; offset from c0, as scl2_feed left it).
;@ scl2_ahead(IX=layer_ptr:ptr<scl_state>)
;@   clobbers AF BC DE HL IY BC' DE'
;@   stack 8
;@   internal
scl2_ahead:
        ld a,(ix+L_DIR)
        or a
        jr nz,.back
        ld a,(scl2_d)           ; forward: one spare past the view?
        add a,(ix+L_NEED)
        cp (ix+L_N)
        ret c
        ld a,(ix+L_RMASK)
        cp (ix+L_N)
        jp nc,scl2_fwd1         ; room
        ld a,(scl2_d)           ; full: the leftmost goes, if not shown
        or a
        ret z
        call scl2_drop
        jp scl2_fwd1
.back:  ld a,(scl2_d)           ; back: one spare before the view?
        or a
        ret nz
        jp scl2_back1

; scl2_fwd1 (internal): map column (row) c0 + n composed into ring
; column (row) L_RLO + n; fine: the phases of the one before; n + 1.
;@ scl2_fwd1(IX=layer_ptr:ptr<scl_state>)
;@   clobbers AF BC DE HL IY BC' DE'
;@   stack 8
;@   internal
scl2_fwd1:
        ld e,(ix+L_N)
        ld d,0
        ld l,(ix+L_C0)
        ld h,(ix+L_C0+1)
        add hl,de
        ld e,(ix+L_W)
        ld d,(ix+L_W+1)
        or a
        sbc hl,de
        jr nc,.m
        add hl,de               ; HL = c0 + n (mod width)
.m:     ld a,(ix+L_RLO)
        add a,(ix+L_N)
        and (ix+L_RMASK)
        push af
        call scl2_comp
        pop bc                  ; B = its ring column
        ld a,(ix+L_N)
        inc (ix+L_N)
        or a
        ret z
        bit 0,(ix+L_FLAGS)
        ret z
        ld a,b
        dec a
        and (ix+L_RMASK)
        jp scl2_hph

; scl2_back1 (internal): c0 - 1 composed into ring column (row) L_RLO -
; 1, which becomes c0; fine: its phases; n + 1 (at most the ring's: the
; rightmost goes).
;@ scl2_back1(IX=layer_ptr:ptr<scl_state>)
;@   clobbers AF BC DE HL IY BC' DE'
;@   stack 6
;@   internal
scl2_back1:
        ld l,(ix+L_C0)          ; c0 - 1 (mod width)
        ld h,(ix+L_C0+1)
        ld a,h
        or l
        jr nz,.b
        ld l,(ix+L_W)
        ld h,(ix+L_W+1)
.b:     dec hl
        ld (ix+L_C0),l
        ld (ix+L_C0+1),h
        ld a,(ix+L_RLO)
        dec a
        and (ix+L_RMASK)
        ld (ix+L_RLO),a
        call scl2_comp
        ld a,(ix+L_RMASK)       ; one more, at most the ring's
        cp (ix+L_N)
        jr c,.n
        inc (ix+L_N)
.n:     ld a,(ix+L_N)           ; fine: its phases (the next is there)
        dec a
        ret z
        bit 0,(ix+L_FLAGS)
        ret z
        ld a,(ix+L_RLO)
        jp scl2_hph

; scl2_drop (internal): the leftmost column (row) goes: c0 + 1, n - 1.
;@ scl2_drop(IX=layer_ptr:ptr<scl_state>)
;@   clobbers AF DE HL
;@   cost 230..260
;@   internal
scl2_drop:
        ld l,(ix+L_C0)
        ld h,(ix+L_C0+1)
        inc hl
        ld e,(ix+L_W)
        ld d,(ix+L_W+1)
        or a
        sbc hl,de
        jr z,.w
        add hl,de
.w:     ld (ix+L_C0),l
        ld (ix+L_C0+1),h
        ld a,(ix+L_RLO)
        inc a
        and (ix+L_RMASK)
        ld (ix+L_RLO),a
        dec (ix+L_N)
        ret

; scl2_comp (internal): map column (row) HL into ring column (row) A:
; phase 0 (the rest: scl2_hph).
;@ scl2_comp(IX=layer_ptr:ptr<scl_state>, HL=map_index:u16, A=ring_index:u8)
;@   clobbers AF BC DE HL IY BC' DE'
;@   stack 4
;@   internal
scl2_comp:
        bit 3,(ix+L_FLAGS)
        jp nz,scl2_vrow
                                ; (falls into scl2_hcol)
; scl2_hcol (internal): map column HL into ring column A, phase 0 (and
; its copy 32 on, wide), tile row by tile row.
;@ scl2_hcol(IX=layer_ptr:ptr<scl_state>, HL=map_col:u16, A=ring_col:u8)
;@   clobbers AF B DE HL IY BC' DE'
;@   cost ~360 per row
;@   stack 2
;@   internal
scl2_hcol:
        ld e,(ix+L_RING)
        ld d,(ix+L_RING+1)
        add a,e
        ld e,a
        adc a,d
        sub e
        ld d,a
        push de
        pop iy                  ; IY = phase 0, line 0, the column
        ld e,(ix+L_MAP)
        ld d,(ix+L_MAP+1)
        add hl,de               ; HL = the column's top tile
        ld a,(ix+L_GLY+1)
        ld (.g1+1),a
        ld (.g2+1),a
        ld e,(ix+L_W)
        ld d,(ix+L_W+1)
        ld b,(ix+L_ROWS)
        exx
        ld e,(ix+L_LS)
        ld d,(ix+L_LS+1)
        exx
        ld a,(ix+L_FLAGS)       ; a wide pattern: each line twice
        and SCL_WIDE|SCL_MAP
        cp SCL_WIDE
        jr z,.w
.r:     ld a,(hl)
        exx
        ld c,a
.g1:    ld b,0                  ; (patched: the glyphs' page)
        rept 8
        ld a,(bc)
        ld (iy+0),a
        inc b
        add iy,de
        endr
        exx
        add hl,de
        djnz .r
        ret
.w:     ld a,(hl)
        exx
        ld c,a
.g2:    ld b,0                  ; (patched: the glyphs' page)
        rept 8
        ld a,(bc)
        ld (iy+0),a
        ld (iy+32),a
        inc b
        add iy,de
        endr
        exx
        add hl,de
        djnz .w
        ret

; scl2_vrow (internal): map row HL into ring row A (8 lines), columns
; col .. col + cols - 1.
;@ scl2_vrow(IX=layer_ptr:ptr<scl_state>, HL=map_row:u16, A=ring_row:u8)
;@   clobbers AF BC DE HL
;@   stack 4
;@   cost ~330 per column
;@   internal
scl2_vrow:
        add a,(ix+L_RING+1)
        ld d,a
        ld a,(ix+L_RING)
        add a,(ix+L_COL)
        ld e,a                  ; DE = the ring row's line 0, col
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld c,(ix+L_COL)
        ld b,0
        add hl,bc
        ld c,(ix+L_MAP)
        ld b,(ix+L_MAP+1)
        add hl,bc               ; HL = the tile
        ld a,(ix+L_GLY+1)
        ld (.g+1),a
        ld b,(ix+L_COLS)
.c:     ld a,(hl)
        push hl
        push de
        ld l,a
.g:     ld h,0                  ; (patched: the glyphs' page)
        rept 8
        ld a,(hl)
        ld (de),a
        inc h
        ld a,e
        add a,32
        ld e,a
        endr
        pop de
        pop hl
        inc hl
        inc e
        djnz .c
        ret

; scl2_hph (internal): phases 1-3 of ring column A from phase 0 of it
; and the next column (0 after 31): phase s = the pair << 2s, its high
; byte (wide: both copies).
;@ scl2_hph(IX=layer_ptr:ptr<scl_state>, A=ring_col:u8)
;@   clobbers AF BC DE HL IY
;@   cost ~175 per line
;@   stack 2
;@   internal
scl2_hph:
        ld (scl2_k),a
        ld b,a
        ld e,(ix+L_RING)
        ld d,(ix+L_RING+1)
        add a,e
        ld e,a
        adc a,d
        sub e
        ld d,a                  ; DE = phase 0, line 0, the column
        ld hl,64
        bit 1,(ix+L_FLAGS)
        jr z,.o
        ld l,128
.o:     add hl,de
        push hl
        pop iy
        ld a,b
        cp 31
        ld a,-63
        jr nz,.nx
        ld a,-95
.nx:    ld (.d+2),a             ; the next column (wide: the copy is next)
        ld c,(ix+L_LS)
        ld b,(ix+L_LS+1)
        bit 1,(ix+L_FLAGS)
        jr z,.n
        bit 2,(ix+L_FLAGS)
        jr nz,.m
        ld a,(ix+L_LINES)
        jr .w
.n:     ld a,(ix+L_LINES)
.l:     ld h,(iy-64)
.d:     ld l,(iy-63)            ; (patched: -95 for column 31)
        add hl,hl
        add hl,hl
        ld (iy-32),h
        add hl,hl
        add hl,hl
        ld (iy+0),h
        add hl,hl
        add hl,hl
        ld (iy+32),h
        add iy,bc
        dec a
        jp nz,.l
        ret
.w:     ld h,(iy-128)
        ld l,(iy-127)
        add hl,hl
        add hl,hl
        ld (iy-64),h
        ld (iy-32),h
        add hl,hl
        add hl,hl
        ld (iy+0),h
        ld (iy+32),h
        add hl,hl
        add hl,hl
        ld (iy+64),h
        ld (iy+96),h
        add iy,bc
        dec a
        jp nz,.w
        ret
.m:     ld a,(ix+L_RMASK)       ; a wide map: 64 columns of its own, the
        ld e,a                  ; next one's phase 0 by DE (0 after 63)
        ld a,(scl2_k)
        inc a
        and e
        ld e,(ix+L_RING)
        ld d,(ix+L_RING+1)
        add a,e
        ld e,a
        adc a,d
        sub e
        ld d,a
        ld a,(ix+L_LINES)
.ml:    ex de,hl
        ld e,(hl)               ; the next column's byte
        add hl,bc
        ex de,hl
        ld h,(iy-128)           ; this one's
        add hl,hl
        add hl,hl
        ld (iy-64),h
        add hl,hl
        add hl,hl
        ld (iy+0),h
        add hl,hl
        add hl,hl
        ld (iy+64),h
        add iy,bc
        dec a
        jp nz,.ml
        ret
