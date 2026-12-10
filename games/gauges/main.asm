; =====================================================================
; Ferrite Gauges: Kit's first demo. Four analogue dials (speed,
; altitude, vertical speed, heading) and an artificial horizon, all
; line art, at 50 fps on the 48K and the 128K (double buffered there).
; The drawing is done by tasks (games/kit/sched.asm):
;   horizon   every frame       16,000-30,000 T: 65 rows of two patterns,
;             each redrawn only between its old and new split
;   dials     every 4th frame, phases 0-3: one dial a frame, and only
;             when its needle moved (5,600-18,000 T, 120 T unchanged)
;   clock     every 25th frame: the flight time, T+mm:ss (5,400 T)
; Measured (tests/gauges.rs): the main loop takes 28,000 T on average and
; 45,000 T at worst of the 48K's 69,888 (64 %); 37,000 and 61,000 of
; the 128K's 70,908 (86 %), where every task that drew runs twice.
; On the 128K each task that drew runs again on the next frame for the
; other screen (FT_BOTH). Build: ferrite_games::gauges::project()
; (cargo test -p ferrite-games --test gauges).
; =====================================================================

; ---- memory map ------------------------------------------------------
KIT_VARS    equ $5B00           ; 256 bytes of kit variables
VARS        equ $AF00           ; the demo's variables (uncontended)
MIRROR_BUF  equ $5E00           ; (kit_mirror is not used)
MX_QSQ      equ $A000           ; maths tables: 1 KB quarter squares,
MX_SIN      equ $A400           ; 768 B sines
GX_TAB      equ $A800           ; pixel tables, 1280 B
FR_VARS     equ $AD00           ; frame variables
FR_TASK_TAB equ $AD10           ; 8 tasks x 10 bytes
HW_TAB      equ $AE00           ; the horizon's half-widths, 33 bytes
HZT         equ $B000           ; row r: x0 at +r, x1 + 1 at +256 + r
HZC         equ $B200           ; the code each row shows: screen 0, +256: 1
IM2_PAGE    equ $BE             ; IM2 table $BE00-$BF00, ISR jump $BFBF
STACK_TOP   equ $BE00
MIRROR_START equ $DB00

elapsed     equ VARS+0          ; frames this update
loops       equ VARS+1          ; word: main loop iterations
frozen      equ VARS+3          ; 1 = the flight stands still (tests)
time        equ VARS+4          ; word: frames of flight
bank        equ VARS+6          ; i8: bank angle (256 = a turn)
pitch       equ VARS+7          ; i8: the horizon's offset, pixels
speed       equ VARS+8
vs          equ VARS+9          ; i8: vertical speed
alt         equ VARS+10         ; word
heading     equ VARS+12         ; word: 8.8, 256 = a turn
secs        equ VARS+14         ; word: seconds of flight
subsec      equ VARS+16         ; frames to the next second
hk          equ VARS+17         ; word: the horizon's x step per row, 8.8
hleft       equ VARS+19         ; 0: ground left of the split, 1: sky
acc         equ VARS+20         ; 3 bytes: the split's x, 16.8
hrow        equ VARS+23         ; the row being drawn
hdy         equ VARS+24         ; i8: row - centre
al_o1       equ VARS+25         ; the altimeter's old needles
al_o2       equ VARS+26
al_ch       equ VARS+27
sy_h        equ VARS+28         ; the heading symbol's angle
nd_c        equ VARS+29         ; word: a needle's centre (y, x)
nd_end      equ VARS+31         ; word: its end (y, x)
nd_len      equ VARS+33
nd_ang      equ VARS+34
sh_speed    equ VARS+48         ; what each screen shows (fr_dirty):
sh_alt1     equ VARS+50         ; two bytes, screen 0 and screen 1
sh_alt2     equ VARS+52
sh_vs       equ VARS+54
sh_head     equ VARS+56
sh_clock    equ VARS+58
digits      equ VARS+64         ; "T+mm:ss", 0
hz_left     equ VARS+72         ; 2: hleft each screen shows ($FF: none)
hz_full     equ VARS+74         ; 1: redraw every row
hz_c        equ VARS+75         ; word: this screen's row cache
hz_x0       equ VARS+77         ; the row's ends
hz_x1       equ VARS+78
hz_y        equ VARS+79
sy_c        equ VARS+80         ; the heading symbol: cos, sin,
sy_s        equ VARS+81
sy_p        equ VARS+82         ; 10: (l cos, l sin) for its 5 lengths
HDC         equ VARS+96         ; 2 x 12: its ends on each screen

; ---- the instruments ---------------------------------------------------
SPD_X       equ 40              ; dial centres, radius 26
SPD_Y       equ 52
ALT_X       equ 216
ALT_Y       equ 52
VS_X        equ 40
VS_Y        equ 148
HDG_X       equ 216
HDG_Y       equ 148
DIAL_R      equ 26
NEEDLE      equ 20
HZ_X        equ 128             ; the horizon: centre, radius
HZ_Y        equ 100
HZ_R        equ 32

        org $8000
start:  di
        ld sp,STACK_TOP
        call init
        ld hl,VARS
        ld de,VARS+1
        ld bc,255
        ld (hl),0
        ldir
        ld hl,3000
        ld (alt),hl
        ld a,50
        ld (subsec),a
        ld hl,sh_speed          ; shadows: nothing drawn yet (any value
        ld b,12                 ; differs from what the first run draws:
.sh:    ld (hl),$5A             ; erasing a needle that is not there
        inc hl                  ; clears blank pixels)
        djnz .sh
        ld a,$FF                ; the horizon: nothing drawn yet
        ld (hz_left),a
        ld (hz_left+1),a
        ld hl,HDC               ; the heading symbol: "drawn" at the hub
        ld b,12
.hd:    ld (hl),HDG_Y
        inc hl
        ld (hl),HDG_X
        inc hl
        djnz .hd
        call sim
        call face
        call horizon            ; the first picture, on screen 0
        ld a,1
        call gx_set_mode
        call dial_speed
        call dial_alt
        call dial_vs
        call dial_head
        call clock
        ld hl,HZC               ; screen 1 will show the same: its
        ld de,HZC+256           ; codes and shadows as screen 0's
        ld bc,2*HZ_R+1
        ldir
        ld a,(hz_left)
        ld (hz_left+1),a
        ld hl,sh_speed
        ld b,6
.s1:    ld a,(hl)
        inc hl
        ld (hl),a
        inc hl
        djnz .s1
        ld hl,HDC
        ld de,HDC+12
        ld bc,12
        ldir
        call kit_copy_screen    ; screen 1 = screen 0 (128K)
        ld a,1
        call db_enable          ; double buffering on the 128K
        ld a,1
        call fr_init            ; 50 fps
        ld a,1                  ; lines erase and draw: OR (set per task)
        call gx_set_mode
        ld hl,dial_speed        ; the tasks, in the order they run: on
        ld e,4                  ; the 48K the top dials (lines 26-78)
        ld c,0                  ; are drawn before the beam gets there,
        call fr_task_add        ; then the horizon (68-132), then the
        ld hl,dial_alt          ; bottom dials (122-174), which the beam
        ld e,4                  ; has not reached yet either (no beam
        ld c,1                  ; races: tests/gauges.rs)
        call fr_task_add
        ld hl,horizon
        ld e,1
        ld c,0
        call fr_task_add
        ld hl,dial_vs
        ld e,4
        ld c,2
        call fr_task_add
        ld hl,dial_head
        ld e,4
        ld c,3
        call fr_task_add
        ld hl,clock
        ld e,25
        ld c,12
        call fr_task_add

; ---- the main loop: one update per frame -------------------------------
main:   ld a,4                  ; catch up at most 4 frames
        call fr_update
.go:    ld (elapsed),a
        call sim
        call fr_begin           ; the last frame shown: draw the hidden one
        call gx_screen
        ld a,(elapsed)
        call fr_tasks
        call db_end             ; shown at the next interrupt
        ld hl,(loops)
        inc hl
        ld (loops),hl
        jr main

; ---- the flight: smooth swings driven by the time ---------------------
sim:    ld a,(frozen)
        or a
        ret nz
        ld a,(elapsed)
        ld e,a
        ld d,0
        ld hl,(time)
        add hl,de
        ld (time),hl
        srl h                   ; bank = 16 sin(time / 2)
        rr l
        ld a,l
        call mx_sin
        ld e,16
        call mx_mul8s
        call round7
        ld (bank),a
        ld hl,(time)            ; pitch = 10 sin(3 time / 8)
        ld d,h
        ld e,l
        add hl,hl
        add hl,de
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        ld a,l
        call mx_sin
        ld e,10
        call mx_mul8s
        call round7
        ld (pitch),a
        add a,a                 ; climbing: the vertical speed
        add a,a
        ld (vs),a
        ld hl,(time)            ; speed = 140 + 60 sin(time / 4)
        srl h
        rr l
        srl h
        rr l
        ld a,l
        call mx_sin
        ld e,60
        call mx_mul8s
        call round7
        add a,140
        ld (speed),a
        ld a,(elapsed)          ; per frame: altitude, heading, clock
        or a
        ret z
        ld b,a
.f:     ld a,(vs)
        ld e,a
        add a,a
        sbc a,a
        ld d,a
        ld hl,(alt)
        add hl,de
        ld (alt),hl
        ld a,(bank)             ; turn: heading += bank / 16
        ld e,a
        add a,a
        sbc a,a
        ld d,a
        ld hl,(heading)
        add hl,de
        add hl,de
        add hl,de
        add hl,de
        ld (heading),hl
        ld hl,subsec
        dec (hl)
        jr nz,.n
        ld (hl),50
        ld hl,(secs)
        inc hl
        ld (secs),hl
.n:     djnz .f
        ret

; A = HL / 128, rounded (a trig product back to pixels)
round7: ld bc,64
        add hl,bc
        add hl,hl
        ld a,h
        ret

; init: the Kit's start-up (also the zx-unit tests' setup).
init:   call kit_init
        call mx_init
        call gx_init
        jp fr_tasks_init

; ---- the artificial horizon (a task, every frame) ---------------------
; Rows of the disc, each split where the horizon line crosses it: the
; line goes through (HZ_X, HZ_Y + pitch) at the bank angle; its x moves
; by cos/sin per row (hk, 8.8, at most 127), in a 24-bit accumulator.
; Each screen keeps a code per row for what it shows (HZC: 1 all sky,
; 2 all ground, else the split, +70 with the sky on the left); a row
; is drawn only if its code changed, and then only between the old and
; the new split when it can.
horizon:
        ld a,(bank)
        call mx_sin14
        push hl
        ld a,(bank)
        call mx_cos14           ; cos > 0 (|bank| < 64)
        pop de                  ; DE = sin
        ld a,d
        rlca
        and 1
        ld (hleft),a            ; 1: sin < 0, sky on the left
        jr z,.p
        xor a
        sub e
        ld e,a
        sbc a,a
        sub d
        ld d,a                  ; |sin|
.p:     ld b,d
        ld c,e                  ; BC = |sin|
        push hl
        add hl,hl               ; cos >> 7 >= |sin|: the step is 128
        ld l,h                  ; or more, the steepest
        ld h,0
        or a
        sbc hl,bc
        pop de                  ; DE = cos
        ld hl,$7F00
        jr nc,.k
        ld h,e                  ; DEHL = cos << 8
        ld e,d
        ld d,0
        ld l,0
        call mx_div32_16        ; HL = cot, 8.8 (< 128.0 here)
.k:     ld a,(hleft)            ; sky on the left: the step's sign flips
        or a
        jr z,.k2
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.k2:    ld (hk),hl
        ; acc = HZ_X * 256 + (top row - (HZ_Y + pitch)) * hk
        ld a,(pitch)
        add a,HZ_R
        neg                     ; top - horizon = -(R + pitch)
        ld e,a
        ld a,h
        xor e
        push af                 ; the product's sign
        bit 7,h
        jr z,.h
        xor a
        sub l
        ld l,a
        sbc a,a
        sub h
        ld h,a
.h:     ld b,h
        ld c,l
        ld a,e
        bit 7,a
        jr z,.e
        neg
.e:     call mx_mul16x8u        ; A:HL = |hk| * |offset|
        ld e,a
        pop af
        jp p,.pos
        xor a                   ; negate the 24 bits
        sub l
        ld l,a
        ld a,0
        sbc a,h
        ld h,a
        ld a,0
        sbc a,e
        ld e,a
.pos:   ld a,h                  ; + HZ_X * 256
        add a,HZ_X
        ld h,a
        ld a,e
        adc a,0
        ld c,a                  ; C:HL = the accumulator
        ld de,(hk)              ; DE = the step, B its sign byte
        ld a,d
        add a,a
        sbc a,a
        ld b,a
        exx                     ; (in the shadow registers for the rows)
        ld a,(db_on)            ; this screen's codes
        or a
        jr z,.s0
        ld a,(draw_buf)
.s0:    add a,HZC/256
        ld (.cp+1),a
        ld a,(hleft)            ; the codes for this frame's sides
        or a
        ld bc,1*256+2           ; B: all the right side (x0), C: all left
        ld e,0                  ; E: added to a split
        jr z,.s1
        ld bc,2*256+1
        ld e,70
.s1:    ld a,b
        ld (.ulo+1),a
        ld a,c
        ld (.uhi+1),a
        ld a,e
        ld (.off+1),a
        ld l,0                  ; L = the row (0 = the top)
        ld b,2*HZ_R+1
.row:   exx                     ; the split's x, kept to 0..255
        ld a,c
        or a
        ld a,h
        exx
        jr z,.in
        ld a,0
        jp m,.in
        ld a,255
.in:    ld h,HZT/256            ; ... and to the row: x0 .. x1 + 1
        cp (hl)
        jr z,.lo
        jr c,.lo
        inc h
        cp (hl)
        jr nc,.hi
        ld d,a                  ; D = the split
.off:   add a,0
        jr .cmp
.lo:    ld d,(hl)               ; at x0: all the right side
.ulo:   ld a,1
        jr .cmp
.hi:    ld d,(hl)               ; at x1 + 1: all the left side
.uhi:   ld a,2
.cmp:
.cp:    ld h,HZC/256            ; what this screen shows
        cp (hl)
        call nz,.draw
        exx                     ; the next row: + the step
        add hl,de
        ld a,c
        adc a,b
        ld c,a
        exx
        inc l
        djnz .row
        ld hl,aircraft          ; the aircraft: OR its picture
        ld c,HZ_Y
.ac:    push hl
        ld a,HZ_X-24
        ld e,c
        push bc
        call gx_addr
        pop bc
        pop de
        ld b,6
.ab:    ld a,(de)
        or (hl)
        ld (hl),a
        inc de
        inc l
        djnz .ab
        ex de,hl
        inc c
        ld a,c
        cp HZ_Y+4
        jr nz,.ac
        ret

; .draw: row L's code is now A (split D), the screen shows (HL).
.draw:  ld e,(hl)               ; the old code
        ld (hl),a
        push hl
        push bc
        ld a,l
        add a,HZ_Y-HZ_R
        ld c,a                  ; C = y
        and 1                   ; the ground: dither alternate rows
        ld a,$AA
        jr z,.g
        ld a,$55
.g:     ld b,a
        ld a,(hleft)
        or a
        ld a,b
        jr nz,.sl
        ld (gx_pat),a           ; ground left, sky right
        xor a
        ld (gx_pat2),a
        jr .old
.sl:    ld (gx_pat2),a          ; sky left, ground right
        xor a
        ld (gx_pat),a
.old:   ld a,(.off+1)           ; the old split, if the old code is
        neg                     ; one of this frame's sides
        add a,e
        ld h,HZT/256
        cp (hl)
        jr z,.full
        jr c,.full
        inc h
        cp (hl)
        jr nc,.full
        cp d                    ; between the old split and the new
        jr c,.right
        dec a                   ; moved left: new..old-1 the right side
        ld e,a
        ld a,d
        call gx_hline2
        jr .done
.right: ld e,d                  ; moved right: old..new-1 the left side
        dec e
        call gx_hline
        jr .done
.full:  ld b,d                  ; the whole row
        ld h,HZT/256+1
        ld a,(hl)
        dec a
        ld e,a
        dec h
        ld a,(hl)
        call gx_span2
.done:  pop bc
        pop hl
        ret

aircraft:                       ; x 104-151, rows 100-103
        db $3F,$FF,$C0,$81,$FF,$FE
        db $00,$00,$20,$02,$00,$00
        db $00,$00,$10,$04,$00,$00
        db $00,$00,$08,$08,$00,$00

; ---- the dials (tasks, every 4th frame) --------------------------------
; Each erases its old needle (clear mode) and draws the new one (OR)
; when the screen being drawn shows another value (fr_dirty).
dial_speed:
        ld a,(speed)
        add a,128
        ld hl,sh_speed
        call fr_dirty
        ret z
        ld hl,SPD_X*256+SPD_Y
        ld d,a
        ld a,(speed)
        add a,128
        ld e,NEEDLE
        jr redraw

dial_vs:
        ld a,(vs)
        add a,128               ; level: 9 o'clock, climbing: up
        ld hl,sh_vs
        call fr_dirty
        ret z
        ld hl,VS_X*256+VS_Y
        ld d,a
        ld a,(vs)
        add a,128
        ld e,NEEDLE

; redraw: one needle from angle D to angle A, length E, centre HL.
redraw: push af
        push hl
        push de
        ld a,2
        call gx_set_mode        ; clear the old needle
        pop de
        pop hl
        push hl
        push de
        ld a,d
        call needle
        xor a
        call gx_set_mode        ; draw the new one
        pop de
        pop hl
        pop af
        push hl
        call needle
        pop hl                  ; the hub
        ld a,h
        ld e,l
        jp gx_plot

dial_alt:
        ld a,(alt)              ; long needle: one turn per 256
        add a,192
        ld hl,sh_alt1
        call fr_dirty
        ld (al_o1),a
        ld a,0
        jr z,.u
        inc a
.u:     ld (al_ch),a
        call alt_short
        ld hl,sh_alt2
        call fr_dirty
        ld (al_o2),a
        jr nz,.draw
        ld a,(al_ch)
        or a
        ret z
.draw:  ld a,2                  ; both old needles out, both new in
        call gx_set_mode
        ld a,(al_o1)
        ld e,NEEDLE
        ld hl,ALT_X*256+ALT_Y
        call needle
        ld a,(al_o2)
        ld e,12
        ld hl,ALT_X*256+ALT_Y
        call needle
        xor a
        call gx_set_mode
        ld a,(alt)
        add a,192
        ld e,NEEDLE
        ld hl,ALT_X*256+ALT_Y
        call needle
        call alt_short
        ld e,12
        ld hl,ALT_X*256+ALT_Y
        call needle
        ld a,ALT_X
        ld e,ALT_Y
        jp gx_plot

; A = the short needle's angle: one turn per 4096
alt_short:
        ld hl,(alt)
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        ld a,l
        add a,192
        ret

dial_head:
        ld a,(heading+1)
        add a,192               ; north up
        ld hl,sh_head
        call fr_dirty
        ret z
        ld a,2                  ; the old aircraft out: its ends as
        call gx_set_mode        ; this screen has them
        ld hl,HDC
        ld a,(db_on)
        or a
        jr z,.s
        ld a,(draw_buf)
        or a
        jr z,.s
        ld hl,HDC+12
.s:     push hl
        call sym_draw
        ld a,(heading+1)        ; the new ends
        add a,192
        pop hl
        push hl
        call sym_ends
        xor a
        call gx_set_mode
        pop hl
        ; (on into sym_draw)

; sym_draw: the 3 lines of the aircraft whose ends (y, x) are at HL.
sym_draw:
        ld b,3
.l:     push bc
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        push de
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ex (sp),hl              ; HL = the first end
        call gx_line
        pop hl
        pop bc
        djnz .l
        ret

; sym_ends: the ends of the aircraft seen from above, pointing at angle
; A, into the 12 bytes at HL. u = (cos, sin), v = (-sin, cos): nose
; +11u, tail -9u; wings +u -+9v; tailplane -7u -+4v.
sym_ends:
        push hl
        ld (sy_h),a
        call mx_cos
        ld (sy_c),a
        ld a,(sy_h)
        call mx_sin
        ld (sy_s),a
        ld hl,sy_len            ; (l cos, l sin) for each length
        ld de,sy_p
.p:     ld a,(hl)
        or a
        jr z,.e
        push hl
        push de
        ld e,a
        push de
        ld a,(sy_c)
        call scale
        pop de
        ld c,a
        ld a,(sy_s)
        push bc
        call scale
        pop bc
        pop de
        ex de,hl
        ld (hl),c
        inc hl
        ld (hl),a
        inc hl
        ex de,hl
        pop hl
        inc hl
        jr .p
.e:     pop de                  ; DE = the ends
        ld hl,sy_rec
        ld b,6
.pt:    push bc
        ld bc,HDG_X*256+HDG_Y   ; B = x, C = y
        call .term
        call .term
        ex de,hl
        ld (hl),c
        inc hl
        ld (hl),b
        inc hl
        ex de,hl
        pop bc
        djnz .pt
        ret
; .term: add term (HL) = k*4 + mode to (B, C); HL + 1. Mode 0: +(c, s),
; 1: -(c, s), 2: (s, -c), 3: (-s, c); $FF: none.
.term:  ld a,(hl)
        inc hl
        cp $FF
        ret z
        push hl
        push af
        rrca
        rrca
        and $3F                 ; k
        add a,a
        add a,sy_p & 255
        ld l,a
        ld h,sy_p / 256         ; (sy_p does not cross a page)
        ld a,(hl)               ; l cos
        inc l
        ld l,(hl)               ; l sin
        ld h,a                  ; H = c, L = s
        pop af
        and 3
        jr z,.m0
        dec a
        jr z,.m1
        dec a
        jr z,.m2
        ld a,b                  ; 3: (-s, c)
        sub l
        ld b,a
        ld a,c
        add a,h
        ld c,a
        pop hl
        ret
.m0:    ld a,b
        add a,h
        ld b,a
        ld a,c
        add a,l
        ld c,a
        pop hl
        ret
.m1:    ld a,b
        sub h
        ld b,a
        ld a,c
        sub l
        ld c,a
        pop hl
        ret
.m2:    ld a,b
        add a,l
        ld b,a
        ld a,c
        sub h
        ld c,a
        pop hl
        ret

sy_len: db 11,9,1,7,4,0         ; lengths k = 0..4
sy_rec:                         ; two terms per end: k*4 + mode
        db 0*4+0,$FF            ; nose
        db 1*4+1,$FF            ; tail
        db 2*4+0,1*4+2          ; wing tips
        db 2*4+0,1*4+3
        db 3*4+1,4*4+2          ; tailplane
        db 3*4+1,4*4+3

; scale: A = round(A * E / 128) (a trig value times a length).
scale:  call mx_mul8s
        jp round7

; polar: D = dx, E = dy of length E at angle A (rounded).
polar:  push af
        call mx_cos
        push de
        call mx_mul8s
        call round7
        pop de
        ld d,a
        pop af
        push de
        call mx_sin
        call mx_mul8s
        call round7
        pop de
        ld e,a
        ret

; needle: a line from the centre HL = (x, y) at angle A, length E, in
; the current mode.
needle: push hl
        call polar
        pop hl
        ld a,h
        add a,d
        ld d,a
        ld a,l
        add a,e
        ld e,a
        jp gx_line

; ---- the clock (a task, every 25th frame) ------------------------------
clock:  ld a,(secs)
        ld hl,sh_clock
        call fr_dirty
        ret z
        ld hl,(secs)            ; T+mm:ss
        ld e,60
        call mx_div16_8         ; HL = minutes, A = seconds
        push af
        ld a,l
        ld hl,digits
        ld (hl),'T'
        inc hl
        ld (hl),'+'
        inc hl
        call two
        ld (hl),':'
        inc hl
        pop af
        call two
        ld (hl),0
        ld hl,digits
        ld bc,12*256+22         ; column 12, row 22
        jp prints

; two: A (0-99) as two digits at HL, HL after them
two:    ld e,10
        push hl
        ld h,0
        ld l,a
        call mx_div16_8         ; L = tens, A = units
        ld c,a
        ld a,l
        pop hl
        add a,'0'
        ld (hl),a
        inc hl
        ld a,c
        add a,'0'
        ld (hl),a
        inc hl
        ret

; ---- text, with the ROM's font -----------------------------------------
; prints: the 0-terminated text at HL, from column B, character row C,
; into the screen being drawn (scr_hi).
prints: ld a,(hl)
        or a
        ret z
        push hl
        push bc
        call putc
        pop bc
        pop hl
        inc hl
        inc b
        jr prints

; putc: character A at column B, row C.
putc:   ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        ld de,$3C00             ; the ROM font: character 32 at $3D00
        add hl,de
        ex de,hl
        ld a,c
        and $18
        ld h,a
        ld a,(scr_hi)
        or h
        ld h,a
        ld a,c
        and 7
        rrca
        rrca
        rrca
        or b
        ld l,a
        ld b,8
.l:     ld a,(de)
        ld (hl),a
        inc de
        inc h
        djnz .l
        ret

; ---- the static picture ------------------------------------------------
face:   ld hl,$4000             ; clear the screen
        ld de,$4001
        ld bc,6143
        ld (hl),0
        ldir
        ld hl,$5800
        ld de,$5801
        ld bc,767
        ld (hl),$07             ; white on black
        ldir
        ld hl,attr_tab          ; coloured blocks
.at:    ld a,(hl)
        cp $FF
        jr z,.half
        ld b,a                  ; column
        inc hl
        ld c,(hl)               ; row
        inc hl
        ld d,(hl)               ; width
        inc hl
        ld e,(hl)               ; height
        inc hl
        ld a,(hl)
        inc hl
        push hl
        call fill_attr
        pop hl
        jr .at
.half:  ld c,0                  ; half-widths: sqrt(R^2 - d^2)
.hw:    ld a,c
        ld e,c
        push bc
        call mx_mul8u           ; HL = d^2
        ex de,hl
        ld hl,HZ_R*HZ_R
        or a
        sbc hl,de
        call mx_sqrt16
        pop bc
        ld l,c
        ld h,HW_TAB/256
        ld (hl),a
        inc c
        ld a,c
        cp HZ_R+1
        jr nz,.hw
        ld hl,HZT               ; each row's ends
        ld c,0
.zt:    ld a,c
        sub HZ_R
        jr nc,.za
        neg
.za:    ld e,a
        ld d,HW_TAB/256
        ld a,(de)
        ld b,a
        ld a,HZ_X
        sub b
        ld (hl),a               ; x0
        inc h
        ld a,HZ_X+1
        add a,b
        ld (hl),a               ; x1 + 1
        inc h
        ld (hl),0               ; the codes: nothing shown
        inc h
        ld (hl),0
        ld h,HZT/256
        inc l
        inc c
        ld a,c
        cp 2*HZ_R+1
        jr nz,.zt
        xor a                   ; the faces: OR
        call gx_set_mode
        ld hl,dial_tab
.d:     ld a,(hl)               ; the next dial (x, y)
        or a
        jr z,.hz
        ld d,a
        inc hl
        ld e,(hl)
        inc hl
        push hl
        ld (nd_c),de            ; (y, x)
        ex de,hl
        ld a,DIAL_R
        call gx_circle
        ld hl,(nd_c)
        ld a,h
        ld e,l
        call gx_plot            ; the hub
        xor a
.t:     ld (nd_ang),a           ; ticks every 1/16 turn, from radius 23
        ld e,23                 ; (21 every 1/8) to 25
        and 31
        jr nz,.s
        ld e,21
.s:     ld a,(nd_ang)
        call polar
        ld hl,(nd_c)
        ld a,h
        add a,d
        ld b,a
        ld a,l
        add a,e
        ld c,a
        push bc                 ; the inner end
        ld a,(nd_ang)
        ld e,25
        call polar
        ld hl,(nd_c)
        ld a,h
        add a,d
        ld d,a
        ld a,l
        add a,e
        ld e,a
        pop hl
        call gx_line
        ld a,(nd_ang)
        add a,16
        jr nz,.t
        pop hl
        jr .d
.hz:    ld hl,HZ_X*256+HZ_Y     ; the horizon's rim
        ld a,HZ_R+1
        call gx_circle
        ld hl,txt_tab           ; the labels
.tx:    ld a,(hl)
        cp $FF
        ret z
        ld b,a
        inc hl
        ld c,(hl)
        inc hl
        push hl
        call prints
        pop hl
.skip:  ld a,(hl)
        inc hl
        or a
        jr nz,.skip
        jr .tx

; fill_attr: A = attribute, B = column, C = row, D = width, E = height
fill_attr:
        push af
        ld a,c                  ; $5800 + 32 row + column
        rrca
        rrca
        rrca
        ld l,a
        and 3
        or $58
        ld h,a
        ld a,l
        and $E0
        or b
        ld l,a
        pop af
.r:     push hl
        ld b,d
.c:     ld (hl),a
        inc hl
        djnz .c
        pop hl
        ld bc,32
        add hl,bc
        dec e
        jr nz,.r
        ret

attr_tab:                       ; column, row, width, height, attribute
        db 1,3,8,7,$0F          ; the dials: white on blue
        db 23,3,8,7,$0F
        db 1,15,8,7,$0F
        db 23,15,8,7,$0F
        db 11,8,10,9,$2A        ; the horizon: red on cyan
        db 9,0,14,1,$46         ; the title: bright yellow
        db 12,22,7,1,$05        ; the clock: cyan
        db $FF

dial_tab:                       ; x, y of each dial; 0 ends
        db SPD_X,SPD_Y, ALT_X,ALT_Y, VS_X,VS_Y, HDG_X,HDG_Y, 0

txt_tab:                        ; column, row, text
        db 9,0,"FERRITE GAUGES",0
        db 3,2,"SPEED",0
        db 25,2,"ALT",0
        db 4,22,"V/S",0
        db 25,22,"HDG",0
        db $FF

        include "../kit/core.asm"
        include "../kit/maths.asm"
        include "../kit/pixel.asm"
        include "../kit/frame.asm"
        include "../kit/sched.asm"
        include "../kit/bank.asm"       ; (not used here: the Kit's tests,
                                        ; kit/tests/kit_support.toml, run on Gauges)
code_end:
        assert code_end <= MX_QSQ
