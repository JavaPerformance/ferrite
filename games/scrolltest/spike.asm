; =====================================================================
; K6's scrolling spike (docs/kit2/K6.md, "The spike"): prototypes of the
; modes in docs/kit2/PLAN.md §4.11, measured before scroll.asm was
; written. A stand-alone program (no Kit): IM 2 with an empty interrupt
; routine; each mode is set up, then run for STEPS updates, one an
; interrupt. crates/ferrite-games/tests/kit6_spike.rs times every update
; (from spike_call to spike_back) on the 48K and the 128K, contention
; included, and checks every mode's picture against a Rust model.
;
; The window: 24 x 16 cells (3 KB) at byte column 4, lines 32-159. The
; strip: 32 x 8 cells (2 KB), lines 128-191, in three layers.
;
;   mode 0  char_ldi   8 px an update: a ring of map columns (64 bytes a
;                      line, each column written twice) copied by LDI,
;                      one new column an update
;   mode 1  char_pop   the same, copied by POP/PUSH with interrupts off
;   mode 2  rl2        2 px: RL (HL) twice over every byte, in place
;   mode 3  pair2      2 px: every cell redrawn from the map with
;                      pre-shifted tile halves (4 phases)
;   mode 4  ring4      2 px: four rings, one per phase (32 bytes a line,
;                      copied in two runs), one column composed an update
;   mode 5  vring      1 px: a ring of 136 lines copied from a line
;                      offset by LDI, one new line an update
;   mode 6  vcopy      1 px: the window's lines copied up a line in place
;                      (LDI), the new line at the bottom
;   mode 7  strip_ldi  the 32x8 strip: layers of 16, 24 and 24 lines at
;                      1/4, 1/2 and 1 of the camera's 2 px an update;
;                      4-phase rings of 32 bytes a line, two LDI runs a
;                      line
;   mode 8  strip_pop  the same from rings of 64 bytes a line (each line
;                      twice), POP/PUSH with interrupts off
;   mode 9  strip_ldi2 the doubled rings copied by one LDI run a line
; =====================================================================

WIN_COL     equ 4
WIN_W       equ 24
WIN_TOP     equ 32
WIN_H       equ 128
WIN_SCR     equ $4084           ; line 32, column 4
STRIP_SCR   equ $5000           ; line 128, column 0
STEPS       equ 40
VR_H        equ 136             ; vring's lines

MAP         equ $9000           ; 256 columns x 16 rows, column-major
GLY         equ $A000           ; line n of glyph g (0-63) at GLY + n*256 + g
PSL         equ $A800           ; line n, phase s, glyph g at PSL + n*256 + s*64 + g: g << 2s
PSR         equ $B000           ;   and g >> (8 - 2s): the bits that spill
LINETAB     equ $B800           ; 192 words: the screen address of each line
VARS        equ $BA00
IM2TAB      equ $BB00           ; 257 bytes of $BC: the routine at $BCBC
ISR_AT      equ $BCBC
STACK       equ $BF00
RING        equ $C000           ; 16 KB, each mode its own use

seed        equ VARS+0
mode_no     equ VARS+2
steps_left  equ VARS+3
cam_x       equ VARS+4          ; word: pixels (char modes: the map column)
cam_y       equ VARS+6          ; word: lines
cnt         equ VARS+8
cnt2        equ VARS+9
save_sp     equ VARS+10
vr_ptr      equ VARS+12         ; vring: the ring line of the window's line 0
lay_ptr     equ VARS+14
st_dst      equ VARS+16
st_lines    equ VARS+18
dbl         equ VARS+19         ; mk_rings: 1 = each line twice (64 bytes)
mk_k        equ VARS+20
mk_s        equ VARS+21
r4_s        equ VARS+22
tmp32       equ VARS+32         ; 32 bytes

        org $8000
start:  di
        ld sp,STACK
        ld hl,IM2TAB
        ld de,IM2TAB+1
        ld bc,256
        ld (hl),ISR_AT/256
        ldir
        ld hl,ISR_AT
        ld (hl),$FB             ; ei
        inc hl
        ld (hl),$ED             ; reti
        inc hl
        ld (hl),$4D
        ld a,IM2TAB/256
        ld i,a
        im 2
        ld hl,$9C3B
        ld (seed),hl
        xor a
        ld (mode_no),a
        call mk_linetab
        call mk_glyphs
        call mk_shifts
        call mk_map
        ei
        ld hl,modes
next_mode:
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld a,d
        or e
        jr z,spike_done
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
        ld (mode_step+1),bc
        push hl
        push de
        call cls_screen
        pop hl
        call jp_hl              ; the mode's set-up
        ld a,STEPS
upd:    ld (steps_left),a
        halt
        nop                     ; (PC stays here while halted)
spike_call:
        call mode_step
spike_back:
        ld a,(steps_left)
        dec a
        jr nz,upd
spike_shown:
        nop
        halt                    ; the last picture shown a frame
        ld hl,mode_no
        inc (hl)
        pop hl
        jr next_mode
spike_done:
        halt
        jr spike_done

mode_step:
        jp 0
jp_hl:  jp (hl)

modes:  dw ca_init, ca_step
        dw ca_init, cp_step
        dw rl_init, rl_step
        dw pr_init, pr_step
        dw r4_init, r4_step
        dw vr_init, vr_step
        dw vc_init, vc_step
        dw st_init, st_step
        dw sp_init, sp_step
        dw s2_init, s2_step
        dw 0

; ---------------------------------------------------------------- set-up

mk_linetab:
        ld ix,LINETAB
        ld c,0
.l:     ld a,c
        and 7
        or $40
        ld h,a
        ld a,c
        and $C0
        rrca
        rrca
        rrca
        or h
        ld h,a
        ld a,c
        and $38
        rlca
        rlca
        ld l,a
        ld (ix+0),l
        ld (ix+1),h
        inc ix
        inc ix
        inc c
        ld a,c
        cp 192
        jp nz,.l
        ret

; A = a random byte (xorshift); clobbers HL
rnd:    ld hl,(seed)
        ld a,h
        rra
        ld a,l
        rra
        xor h
        ld h,a
        ld a,l
        rra
        ld a,h
        rra
        xor l
        ld l,a
        xor h
        ld h,a
        ld (seed),hl
        ret

; glyphs 1-63 random, glyph 0 blank
mk_glyphs:
        ld de,GLY
        ld b,8
.n:     ld e,0
        xor a
        ld (de),a
        inc e
.g:     call rnd
        ld (de),a
        inc e
        ld a,e
        cp 64
        jr nz,.g
        inc d
        djnz .n
        ret

mk_shifts:
        ld hl,GLY
.n:     ld l,0
.g:     ld c,(hl)
        ld b,0
        push hl
        ld a,h
        add a,(PSL-GLY)/256
        ld h,a
        ld e,4
.s:     ld (hl),c
        ld a,h
        add a,(PSR-PSL)/256
        ld h,a
        ld (hl),b
        sub (PSR-PSL)/256
        ld h,a
        ld a,l
        add a,64
        ld l,a
        sla c
        rl b
        sla c
        rl b
        dec e
        jr nz,.s
        pop hl
        inc l
        ld a,l
        cp 64
        jr nz,.g
        inc h
        ld a,h
        cp GLY/256+8
        jr nz,.n
        ret

mk_map:
        ld de,MAP
.m:     call rnd
        and 63
        ld (de),a
        inc de
        ld a,d
        cp MAP/256+16
        jr nz,.m
        ret

cls_screen:
        ld hl,$4000
        ld de,$4001
        ld bc,6144
        ld (hl),0
        ldir
        ld (hl),$47
        ld bc,767
        ldir
        ret

; DE = a cell row's line 0 + $800 -> the next row's line 0 (keeps A)
next_row:
        ex af,af'
        ld a,e
        add a,32
        ld e,a
        jr c,.t
        ld a,d
        sub 8
        ld d,a
.t:     ex af,af'
        ret

; an LDI chain: enter at ldi32 + 2 * (32 - n) to copy n bytes
ldi32:
        rept 32
        ldi
        endr
ldi32_end:
        ret

; HL = the entry into ldi32 that copies A bytes (0-32); clobbers DE
ldi_entry:
        add a,a
        cpl
        add a,ldi32_end-ldi32+1
        ld e,a
        ld d,0
        ld hl,ldi32
        add hl,de
        ret

; copy_ldi: the window's WIN_H lines of WIN_W bytes from HL, the source's
; lines 64 bytes apart.
copy_ldi:
        ld de,WIN_SCR
        ld ixh,WIN_H/8
.row:   ld ixl,8
.ln:
        rept WIN_W
        ldi
        endr
        ld bc,64-WIN_W
        add hl,bc
        ld a,e
        sub WIN_W
        ld e,a
        inc d
        dec ixl
        jp nz,.ln
        call next_row
        dec ixh
        jp nz,.row
        ret

; col_to_ring: map column A into the doubled ring at position E (0-31):
; RING + line*64 + E and + 32
col_to_ring:
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld bc,MAP
        add hl,bc
        ld d,RING/256
        ld ixh,16
.row:   ld c,(hl)
        inc hl
        ld b,GLY/256
        ex de,hl
        rept 8
        ld a,(bc)
        ld (hl),a
        set 5,l
        ld (hl),a
        res 5,l
        inc b
        ld a,l
        add a,64
        ld l,a
        jr nc,$+3
        inc h
        endr
        ex de,hl
        dec ixh
        jp nz,.row
        ret

; the window drawn from the map at cam_x (pixels, a multiple of 8)
draw_cells:
        ld hl,(cam_x)
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld bc,MAP
        add hl,bc               ; the first column's tiles
        ld de,WIN_SCR
        ld ixl,WIN_W
.col:   push hl
        push de
        ld ixh,16
.row:   ld c,(hl)
        inc hl
        ld b,GLY/256
        push de
        rept 8
        ld a,(bc)
        ld (de),a
        inc b
        inc d
        endr
        pop de
        ld a,e
        add a,32
        ld e,a
        jr nc,.nt
        ld a,d
        add a,8
        ld d,a
.nt:    dec ixh
        jp nz,.row
        pop de
        inc e
        pop hl
        ld bc,16
        add hl,bc
        dec ixl
        jp nz,.col
        ret

; ---------------------------------------------------------------- char

ca_init:
        ld hl,0
        ld (cam_x),hl
        xor a
.c:     push af
        ld e,a
        call col_to_ring
        pop af
        inc a
        cp 32
        jr nz,.c
        jp ca_draw

; the new column at the right: map column cam_x + 23, ring position & 31
ca_col: ld hl,cam_x
        inc (hl)
        ld a,(hl)
        add a,WIN_W-1
        ld c,a
        and 31
        ld e,a
        ld a,c
        jp col_to_ring

ca_step:
        call ca_col
ca_draw:
        ld a,(cam_x)
        and 31
        ld l,a
        ld h,RING/256
        jp copy_ldi

; char_pop: the same ring copied by POP/PUSH, interrupts off. IY reads,
; IX is the end of the 12 bytes being written (PUSH writes downwards).
cp_step:
        call ca_col
        ld a,(cam_x)
        and 31
        ld l,a
        ld h,RING/256
        push hl
        pop iy
        ld ix,WIN_SCR+12
        di
        ld (save_sp),sp
        ld a,WIN_H/8
        ld (cnt2),a
.row:   ld a,8
        ld (cnt),a
.ln:    ld sp,iy                ; 12 bytes: AF BC DE HL, AF' BC'
        pop af
        pop bc
        pop de
        pop hl
        ex af,af'
        exx
        pop af
        pop bc
        ld sp,ix
        push bc
        push af
        exx
        ex af,af'
        push hl
        push de
        push bc
        push af
        ld bc,12
        add iy,bc
        add ix,bc
        ld sp,iy                ; the next 12
        pop af
        pop bc
        pop de
        pop hl
        ex af,af'
        exx
        pop af
        pop bc
        ld sp,ix
        push bc
        push af
        exx
        ex af,af'
        push hl
        push de
        push bc
        push af
        ld bc,64-12
        add iy,bc
        ld bc,256-12
        add ix,bc
        ld hl,cnt
        dec (hl)
        jp nz,.ln
        ld a,ixl
        add a,32
        ld ixl,a
        jr c,.third
        ld a,ixh
        sub 8
        ld ixh,a
.third: ld hl,cnt2
        dec (hl)
        jp nz,.row
        ld sp,(save_sp)
        ei
        ret


; ---------------------------------------------------------------- rl2

rl_init:
        ld hl,0
        ld (cam_x),hl
        jp draw_cells

; cam_x += 2: the window 2 px left, the 2 px at x = cam_x + 190 fed in at
; the right (their column's lines shifted so they are on top)
rl_step:
        ld hl,(cam_x)
        inc hl
        inc hl
        ld (cam_x),hl
        ld bc,WIN_W*8-2
        add hl,bc               ; the new pixels' x
        ld a,l
        and 6                   ; 2 * phase: the copy that puts them on top
        rrca
        rrca
        rrca                    ; (2 * phase) * 32 = phase * 64
        ld (.ph+1),a
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l                    ; the column
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld bc,MAP
        add hl,bc
        ex de,hl                ; DE = its tiles
        ld hl,WIN_SCR+WIN_W-1   ; the rightmost byte of line 0
        ld ixh,16
.row:   ld a,(de)
        inc de
        push de
.ph:    add a,0
        ld c,a
        ld b,PSL/256
        ld ixl,8
.ln:    ld a,(bc)               ; the new bits on top
        inc b
        ld e,l
        rla
        rept WIN_W
        rl (hl)
        dec l
        endr
        ld l,e
        rla
        rept WIN_W
        rl (hl)
        dec l
        endr
        ld l,e
        inc h
        dec ixl
        jp nz,.ln
        pop de
        ld a,l
        add a,32
        ld l,a
        jr c,.third
        ld a,h
        sub 8
        ld h,a
.third: dec ixh
        jp nz,.row
        ret

; ---------------------------------------------------------------- pair2

pr_init:
        ld hl,0
        ld (cam_x),hl
        jp draw_cells

; cam_x += 2: every cell from the map: (its tile << 2s) | (the next
; column's tile >> (8 - 2s))
pr_step:
        ld hl,(cam_x)
        inc hl
        inc hl
        ld (cam_x),hl
        ld a,l
        and 6
        rrca
        rrca
        rrca                    ; phase * 64
        ld (.ph1+1),a
        ld (.ph2+1),a
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld bc,MAP
        add hl,bc               ; the first column
        ld (.mp+1),hl
        ld hl,WIN_SCR
        ld ixh,16
.row:   push hl
        ld ixl,WIN_W
.mp:    ld de,0                 ; this column's tile, then the next column's
.col:   ld a,(de)
.ph1:   add a,0
        ld c,a
        ld a,e
        add a,16
        ld e,a
        jr nc,.n1
        inc d
.n1:    ld a,(de)
.ph2:   add a,0
        push de
        ld e,a
        ld b,PSL/256
        ld d,PSR/256
        rept 8
        ld a,(bc)
        ex de,hl
        or (hl)
        ex de,hl
        ld (hl),a
        inc b
        inc d
        inc h
        endr
        pop de
        ld a,h
        sub 8
        ld h,a
        inc l
        dec ixl
        jp nz,.col
        ld hl,(.mp+1)           ; the next row: the first column, a tile on
        inc hl
        ld (.mp+1),hl
        pop hl
        ld a,l
        add a,32
        ld l,a
        jr nc,.nt
        ld a,h
        add a,8
        ld h,a
.nt:    dec ixh
        jp nz,.row
        ret

; ---------------------------------------------------------------- ring4

; r4_col: map column A composed for phase (r4_s) into its ring at
; position A & 31 (RING + s*4096 + line*32 + position)
r4_col: ld c,a
        and 31
        ld e,a
        ld a,(r4_s)
        add a,a
        add a,a
        add a,a
        add a,a
        add a,RING/256
        ld d,a                  ; DE = the ring at line 0
        ld a,(r4_s)
        rrca
        rrca                    ; s * 64
        ld (.p1+1),a
        ld (.p2+1),a
        ld l,c
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld bc,MAP
        add hl,bc
        ld ixh,16
.row:   ld a,(hl)
.p1:    add a,0
        ld c,a
        push hl
        ld a,l
        add a,16
        ld l,a
        jr nc,.n1
        inc h
.n1:    ld a,(hl)
.p2:    add a,0
        ld l,a
        ld h,PSR/256
        ld b,PSL/256
        rept 8
        ld a,(bc)
        or (hl)
        ld (de),a
        inc b
        inc h
        ld a,e
        add a,32
        ld e,a
        jr nc,$+3
        inc d
        endr
        pop hl
        inc hl
        dec ixh
        jp nz,.row
        ret

r4_init:
        ld hl,0
        ld (cam_x),hl
        xor a
.s:     ld (r4_s),a
        xor a
.c:     push af
        call r4_col
        pop af
        inc a
        cp 32
        jr nz,.c
        ld a,(r4_s)
        inc a
        cp 4
        jr nz,.s
        xor a
        ld (r4_s),a
        jp r4_draw

r4_step:
        ld hl,(cam_x)
        inc hl
        inc hl
        ld (cam_x),hl
        ld a,l
        rrca
        and 3
        ld (r4_s),a
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        ld a,l
        add a,WIN_W-1           ; the rightmost byte shown: new for this phase
        call r4_col
r4_draw:
        ld hl,(cam_x)
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        ld a,l
        and 31
        ld c,a                  ; o
        ld a,32
        sub c                   ; bytes to the ring line's end
        cp WIN_W
        jr nc,.one
        ld b,a                  ; two runs: 32 - o, then WIN_W - (32 - o)
        call ldi_entry
        ld (.s1+1),hl
        ld a,WIN_W
        sub b
        call ldi_entry
        ld (.s2+1),hl
        call r4_src
        ld de,WIN_SCR
        ld ixh,WIN_H/8
.srow:  ld ixl,8
.sln:
.s1:    call 0
        ld bc,-32
        add hl,bc
.s2:    call 0
        ld bc,64-WIN_W
        add hl,bc
        ld a,e
        sub WIN_W
        ld e,a
        inc d
        dec ixl
        jp nz,.sln
        call next_row
        dec ixh
        jp nz,.srow
        ret
.one:   call r4_src
        ld de,WIN_SCR
        ld ixh,WIN_H/8
.row:   ld ixl,8
.ln:
        rept WIN_W
        ldi
        endr
        ld bc,32-WIN_W
        add hl,bc
        ld a,e
        sub WIN_W
        ld e,a
        inc d
        dec ixl
        jp nz,.ln
        call next_row
        dec ixh
        jp nz,.row
        ret

; HL = phase (r4_s)'s ring at line 0, position C
r4_src: ld a,(r4_s)
        add a,a
        add a,a
        add a,a
        add a,a
        add a,RING/256
        ld h,a
        ld l,c
        ret

; ---------------------------------------------------------------- vring

; vline: world line A (0-255) of the vertical map into the WIN_W bytes at
; DE: tile (row A >> 3, column i) = MAP[((A >> 3) * 32 + i) & 4095]
vline:  ld c,a
        and 7
        add a,GLY/256
        ld b,a                  ; the glyph line's page
        ld a,c
        rrca
        rrca
        rrca
        and 31
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl               ; row * 32
        ld a,h
        and 15
        add a,MAP/256
        ld h,a
        rept WIN_W
        ld c,(hl)
        ld a,(bc)
        ld (de),a
        inc l
        inc de
        endr
        ret

vr_init:
        ld hl,0
        ld (cam_y),hl
        ld hl,RING
        ld (vr_ptr),hl
        ld de,RING
        xor a
.l:     push af
        push de
        call vline
        pop hl
        ld bc,32
        add hl,bc
        ex de,hl
        pop af
        inc a
        cp VR_H
        jp nz,.l
        jp vr_draw

vr_step:
        ld hl,(cam_y)
        inc hl
        ld (cam_y),hl
        ld hl,(vr_ptr)          ; the ring line leaving at the top gets the
        push hl                 ; world line VR_H - 1 below the new top
        ld bc,32
        add hl,bc
        ld a,h
        cp (RING+VR_H*32)/256
        jr nz,.w
        ld hl,RING
.w:     ld (vr_ptr),hl
        pop de
        ld a,(cam_y)
        add a,VR_H-1
        call vline
vr_draw:
        ld hl,(vr_ptr)
        ld de,WIN_SCR
        ld ixh,WIN_H/8
.row:   ld ixl,8
.ln:
        rept WIN_W
        ldi
        endr
        ld bc,32-WIN_W
        add hl,bc
        ld a,h
        cp (RING+VR_H*32)/256
        jr nz,.nw
        ld hl,RING
.nw:    ld a,e
        sub WIN_W
        ld e,a
        inc d
        dec ixl
        jp nz,.ln
        call next_row
        dec ixh
        jp nz,.row
        ret

; ---------------------------------------------------------------- vcopy

vc_init:
        ld hl,0
        ld (cam_y),hl
        ld ix,LINETAB+WIN_TOP*2
        xor a
.l:     push af
        ld e,(ix+0)
        ld d,(ix+1)
        ld a,e
        add a,WIN_COL
        ld e,a
        pop af
        push af
        call vline
        inc ix
        inc ix
        pop af
        inc a
        cp WIN_H
        jp nz,.l
        ret

vc_step:
        ld hl,(cam_y)
        inc hl
        ld (cam_y),hl
        ld ix,LINETAB+WIN_TOP*2
        ld a,WIN_H-1
.l:     ex af,af'
        ld e,(ix+0)
        ld d,(ix+1)
        ld l,(ix+2)
        ld h,(ix+3)
        ld a,e
        add a,WIN_COL
        ld e,a
        ld a,l
        add a,WIN_COL
        ld l,a
        rept WIN_W
        ldi
        endr
        inc ix
        inc ix
        ex af,af'
        dec a
        jp nz,.l
        ld e,(ix+0)
        ld d,(ix+1)
        ld a,e
        add a,WIN_COL
        ld e,a
        ld a,(cam_y)
        add a,WIN_H-1
        jp vline

; ---------------------------------------------------------------- strips

; the strip's layers: lines, rate (x >> n), the ring (phase 0; the
; phases lines * 32 bytes apart, or lines * 64 doubled)
st_layers:
        db 16, 2
        dw RING
        db 24, 1
        dw RING+4*16*32
        db 24, 0
        dw RING+4*40*32
        db 0
sp_layers:
        db 16, 2
        dw RING
        db 24, 1
        dw RING+4*16*64
        db 24, 0
        dw RING+4*40*64
        db 0

; mk_rings: IY = layers; every layer's lines: a random line, then its 4
; phases (each 2 px left of the last) into the rings: phase s of line k
; at ring + (s * lines + k) * SZ (SZ 32, or 64 with the line twice: dbl)
mk_rings:
.lay:   ld a,(iy+0)
        or a
        ret z
        xor a
        ld (mk_k),a
.line:  ld hl,tmp32
        ld b,32
.r:     push hl
        call rnd
        pop hl
        ld (hl),a
        inc hl
        djnz .r
        xor a
        ld (mk_s),a
.ph:    ld hl,0
        ld a,(mk_s)
        or a
        jr z,.m0
        ld b,a
        ld e,(iy+0)
        ld d,0
.m:     add hl,de
        djnz .m
.m0:    ld a,(mk_k)
        ld e,a
        ld d,0
        add hl,de
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,(dbl)
        or a
        jr z,.d1
        add hl,hl
.d1:    ld e,(iy+2)
        ld d,(iy+3)
        add hl,de
        ex de,hl
        ld hl,tmp32
        ld bc,32
        ldir
        ld a,(dbl)
        or a
        jr z,.d2
        ld hl,tmp32
        ld bc,32
        ldir
.d2:    ld hl,tmp32
        call rot1
        call rot1
        ld a,(mk_s)
        inc a
        ld (mk_s),a
        cp 4
        jr nz,.ph
        ld a,(mk_k)
        inc a
        ld (mk_k),a
        cp (iy+0)
        jr nz,.line
        ld bc,4
        add iy,bc
        jp .lay

; rot1: the 32 bytes at HL rotated 1 px left (bit 7 of the first byte to
; bit 0 of the last); keeps HL
rot1:   push hl
        ld a,(hl)
        ld bc,31
        add hl,bc
        rla
        ld b,32
.b:     rl (hl)
        dec hl
        djnz .b
        pop hl
        ret

; layer_src: IY = a layer; HL = its phase ring at line 0 + o, C = o (the
; layer's x = cam_x >> rate: phase (x >> 1) & 3, o = (x >> 3) & 31)
layer_src:
        ld hl,(cam_x)
        ld a,(iy+1)
        or a
        jr z,.x
        ld b,a
.sh:    srl h
        rr l
        djnz .sh
.x:     ld a,l
        rrca
        rrca
        rrca
        and 31
        ld c,a
        ld a,l
        rrca
        and 3
        ld b,a
        ld l,(iy+2)
        ld h,(iy+3)
        jr z,.p0
        push bc
        ld e,(iy+0)
        ld d,0
        ex de,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,(dbl)
        or a
        jr z,.s32
        add hl,hl
.s32:   ex de,hl
.p:     add hl,de
        djnz .p
        pop bc
.p0:    ld a,l
        add a,c
        ld l,a
        ret

st_init:
        ld hl,0
        ld (cam_x),hl
        xor a
        ld (dbl),a
        ld iy,st_layers
        call mk_rings
        jr st_draw

st_step:
        ld hl,(cam_x)
        inc hl
        inc hl
        ld (cam_x),hl
st_draw:
        ld iy,st_layers
        ld de,STRIP_SCR
.lay:   ld a,(iy+0)
        or a
        ret z
        ld ixl,a                ; lines
        push de
        call layer_src
        push hl
        ld a,32
        sub c
        call ldi_entry          ; o .. 31
        ld (.r1+1),hl
        ld a,c
        call ldi_entry          ; then 0 .. o - 1
        ld (.r2+1),hl
        pop hl
        pop de
.ln:    push de
.r1:    call 0
        ld bc,-32
        add hl,bc
.r2:    call 0
        ld bc,32
        add hl,bc
        pop de
        inc d
        ld a,d
        and 7
        jr nz,.same
        ld a,e
        add a,32
        ld e,a
        jr c,.same
        ld a,d
        sub 8
        ld d,a
.same:  dec ixl
        jp nz,.ln
        ld bc,4
        add iy,bc
        jp .lay

sp_init:
        ld hl,0
        ld (cam_x),hl
        ld a,1
        ld (dbl),a
        ld iy,sp_layers
        call mk_rings
        jr sp_draw

sp_step:
        ld hl,(cam_x)
        inc hl
        inc hl
        ld (cam_x),hl
sp_draw:
        ld iy,sp_layers
        ld hl,STRIP_SCR+16
        ld (st_dst),hl
.lay:   ld a,(iy+0)
        or a
        ret z
        ld (st_lines),a
        call layer_src
        ld (lay_ptr),iy
        push hl
        pop iy                  ; the source
        ld ix,(st_dst)          ; the end of the line's first 16 bytes
        di
        ld (save_sp),sp
.ln:    ld sp,iy
        pop af
        pop bc
        pop de
        pop hl
        exx
        ex af,af'
        pop af
        pop bc
        pop de
        pop hl
        ld sp,ix
        push hl
        push de
        push bc
        push af
        ex af,af'
        exx
        push hl
        push de
        push bc
        push af
        ld bc,16
        add iy,bc
        add ix,bc
        ld sp,iy
        pop af
        pop bc
        pop de
        pop hl
        exx
        ex af,af'
        pop af
        pop bc
        pop de
        pop hl
        ld sp,ix
        push hl
        push de
        push bc
        push af
        ex af,af'
        exx
        push hl
        push de
        push bc
        push af
        ld bc,48
        add iy,bc
        ld bc,256-16
        add ix,bc
        ld a,ixh
        and 7
        jr nz,.same
        ld a,ixl
        add a,32
        ld ixl,a
        jr c,.same
        ld a,ixh
        sub 8
        ld ixh,a
.same:  ld hl,st_lines
        dec (hl)
        jp nz,.ln
        ld sp,(save_sp)
        ei
        ld (st_dst),ix
        ld iy,(lay_ptr)
        ld bc,4
        add iy,bc
        jp .lay

s2_init:
        ld hl,0
        ld (cam_x),hl
        ld a,1
        ld (dbl),a
        ld iy,sp_layers
        call mk_rings
        jr s2_draw

s2_step:
        ld hl,(cam_x)
        inc hl
        inc hl
        ld (cam_x),hl
s2_draw:
        ld iy,sp_layers
        ld de,STRIP_SCR
.lay:   ld a,(iy+0)
        or a
        ret z
        ld ixh,a
        push de
        call layer_src
        pop de
.ln:
        rept 32
        ldi
        endr
        ld bc,32
        add hl,bc
        ld a,e
        sub 32
        ld e,a
        jr c,.nc
        inc d
.nc:    ld a,d
        and 7
        jr nz,.same
        ld a,e
        add a,32
        ld e,a
        jr c,.same
        ld a,d
        sub 8
        ld d,a
.same:  dec ixh
        jp nz,.ln
        ld bc,4
        add iy,bc
        jp .lay

code_end:
        assert code_end <= MAP
