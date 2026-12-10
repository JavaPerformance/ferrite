; =====================================================================
; K6's full-window test (docs/kit/SCROLLING.md): the scroll module (scl_) in
; each of its modes on the machines, a mode at a time, UPDATES updates
; each at the mode's rate. Built by ferrite_games::scrolling::scroll_program
; (core, util, frame, scroll; code from $6000), run and timed by
; tests/scrolling_window.rs: win_call .. win_back is one scl_draw; the test
; checks the picture drawn there against a model and, on the 48K,
; every frame the beam showed (no tear). 128K: double buffered, the
; interrupt flips (frame.asm).
;
; Memory (ferrite_games::scrolling::window_program defines GLY, MAP, RING):
; the 48K's code at $8000, uncontended, the rings $9000-$CFFF; the
; 128K's code at $6000 (contended), the rings $8000-$BFFF (below the
; second screen, which pages in at $C000).
; =====================================================================
UPDATES     equ 60
WIN_N       equ 7

start:
        di
        ld sp,STACK_TOP
        call kit_init
        call win_data
        ld hl,$5800             ; white on black
        ld de,$5801
        ld bc,767
        ld (hl),7
        ldir
        ld a,(machine)
        or a
        jr z,.one
        call kit_copy_screen
        ld a,1
        call db_enable
.one:   call scl_init
        xor a
        ld (win_mode),a
next_mode:
        ld a,(win_mode)
        cp WIN_N
        jp z,win_done
        call scl_guard          ; (the speed may have changed)
        ld b,SCL_MAX            ; every layer off
        ld hl,SCL_TAB+5
        ld de,32
.off:   ld (hl),SCL_OFF
        add hl,de
        djnz .off
        ld a,(win_mode)         ; the mode's record: rate (48K, 128K),
        add a,a                 ; step, layers, its defs
        add a,a
        add a,a
        ld e,a
        ld d,0
        ld hl,win_modes
        add hl,de
        ld a,(machine)
        or a
        ld a,(hl)
        jr z,.r
        inc hl
        ld a,(hl)
        dec hl
.r:     inc hl
        inc hl
        push hl
        call fr_init
        pop hl
        ld a,(hl)               ; step: pixels an update
        ld (win_step),a
        inc hl
        ld a,(hl)               ; 1: vertical
        ld (win_vert),a
        inc hl
        ld b,(hl)               ; layers
        inc hl
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)               ; their defs
        ex de,hl
        xor a
.lay:   push af
        push bc
        push hl
        call scl_layer
        pop hl
        ld de,16
        add hl,de
        pop bc
        pop af
        inc a
        djnz .lay
        ld hl,0
        ld (win_cam),hl
        ld a,UPDATES
        ld (win_left),a
        ld a,4
        call fr_update          ; (a fresh start)
win_loop:
        ld a,4
        call fr_update
        ld hl,(win_cam)
        ld a,(win_step)
        ld e,a
        ld d,0
        add hl,de
        ld (win_cam),hl
        ld de,0
        ld a,(win_vert)
        or a
        jr z,.h
        ex de,hl
.h:     call scl_move
        call fr_begin
win_call:
        call scl_draw
win_back:
        nop
        call db_end
        ld hl,win_left
        dec (hl)
        jr nz,win_loop
        ld hl,win_mode
        inc (hl)
        jp next_mode
win_done:
        halt
        jr win_done

; win_data: glyph planes and the map, xorshift bytes.
win_data:
        ld hl,GLY
        ld bc,2048+768
.g:     push bc
        call win_rnd
        ld (hl),a
        inc hl
        pop bc
        dec bc
        ld a,b
        or c
        jr nz,.g
        ret

win_rnd:
        push hl
        ld hl,(win_seed)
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
        ld (win_seed),hl
        pop hl
        ret

win_seed:   dw $7A31
win_mode:   db 0
win_step:   db 0
win_vert:   db 0
win_left:   db 0
win_cam:    dw 0

; The modes: db rate on the 48K, rate on the 128K, step, vertical,
; layers, 0; dw their definitions (struct scl_def).
win_modes:
        db 3, 2, 2, 0, 1, 0
        dw win_fine
        db 3, 2, 8, 0, 1, 0
        dw win_char
        db 3, 2, 2, 1, 1, 0
        dw win_vertical
        db 2, 2, 2, 0, 1, 0
        dw win_strip8
        db 1, 1, 2, 0, 1, 0
        dw win_strip5
        db 1, 1, 2, 0, 3, 0
        dw win_band
        db 1, 1, 2, 0, 1, 0
        dw win_strip5n

; 24 x 16 cells at column 4, line 32: a map 48 columns wide, 2 pixels
; an update; 8 pixels; vertical (a map 24 rows high).
win_fine:
        db 32, 128, 4, 24, 0, SCL_FINE|SCL_MAP|SCL_CHASE
        dw RING, MAP, 48, GLY
        db 0, 0
win_char:
        db 32, 128, 4, 24, 0, SCL_MAP|SCL_CHASE
        dw RING, MAP, 48, GLY
        db 0, 0
win_vertical:
        db 32, 128, 4, 24, 0, SCL_VERT|SCL_MAP|SCL_CHASE
        dw RING, MAP, 24, GLY
        db 255, 0
; strips: 32 x 8 cells (lines 128-191) and 32 x 5 (152-191), wide
; rings; the 32 x 5 again with 32-byte lines (two runs a line)
win_strip8:
        db 128, 64, 0, 32, 0, SCL_FINE|SCL_WIDE
        dw RING, MAP, 32, GLY
        db 0, 0
win_strip5:
        db 152, 40, 0, 32, 0, SCL_FINE|SCL_WIDE
        dw RING, MAP, 32, GLY
        db 0, 0
win_strip5n:
        db 152, 40, 0, 32, 0, SCL_FINE
        dw RING, MAP, 32, GLY
        db 0, 0
; Low Orbit's kind of band: hills (16 lines, a quarter of the speed),
; a city (16, half), the ground (8, full)
win_band:
        db 152, 16, 0, 32, 2, SCL_FINE|SCL_WIDE
        dw RING, MAP, 32, GLY
        db 0, 0
        db 168, 16, 0, 32, 1, SCL_FINE|SCL_WIDE
        dw RING+4096, MAP+64, 32, GLY
        db 0, 0
        db 184, 8, 0, 32, 0, SCL_FINE|SCL_WIDE
        dw RING+8192, MAP+128, 32, GLY
        db 0, 0
