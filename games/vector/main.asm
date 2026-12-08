; =====================================================================
; Ferrite Vector: Kit 2's wireframe demo (games/kit/wire.asm). Fly
; among rotating ships (the Kestrel, the Quill and the Tortoise, our own
; designs in models/*.toml) over a starfield, with a scanner and a speed
; bar below the 256 x 128 view; with EXTRAS a slowly turning mothership
; (the Heron, 28 vertices) and a planet too.
;
;   O / P       roll left / right       Q / A   nose down / up
;   SPACE       thrust (released: back to cruising speed)
;   (no keys: the autopilot weaves gently)
;
; config.asm sets W3_ERASE, RATE, NSHIPS, RATES (per-object update
; rates on at the start: `rates`) and EXTRAS (ferrite_games::vector):
;   project()       SHADOW (W3_ERASE 3): the view drawn into a 4 KB
;                   buffer at $C000 and copied to the screen; any
;                   Spectrum; two ships, an update every 4 frames (12.5
;                   fps at most)
;   project_128()   CLEAR (W3_ERASE 0), double buffered on the 128K;
;                   three ships, an update every 3 frames (16.7 fps)
;   project_with()  any other choice (tests/vector.rs options_report)
; The scanner (a square seen from above, forward up) shows each ship
; within range as a blip: 2 x 2 above the camera's plane, a dash below.
; Measured: tests/vector.rs. Build: cargo test -p ferrite-games --test
; vector.
; =====================================================================

        include "config.asm"            ; W3_ERASE, RATE, NSHIPS
        IFNDEF RATES
RATES       equ 1
        ENDIF
        IFNDEF EXTRAS
EXTRAS      equ 0
        ENDIF
        assert NSHIPS >= 1 && NSHIPS <= 3

; ---- memory map ------------------------------------------------------
KIT_VARS    equ $5B00           ; kit variables
MIRROR_BUF  equ $5E00           ; kit_mirror's 1 KB buffer
VARS        equ $6200           ; the demo's variables
INSTS       equ $6300           ; w3_inst x 4: the camera, three ships
W3_STAR_TAB equ $6400           ; 16 stars x 6
FR_VARS     equ $6500
W3_LOG      equ $6600           ; (no log in CLEAR or SHADOW)
GX_TAB      equ $B300           ; pixel tables, 1280 B
W3_VARS     equ $B800
W3_VC       equ $B900           ; the vertex cache, 512 B
IM2_PAGE    equ $BE             ; IM2 table $BE00-$BF00, ISR jump $BFBF
STACK_TOP   equ $BE00
W3_SHADOW   equ $C000           ; SHADOW: the drawing buffer (bank 0)
MIRROR_START equ $DB00          ; read-only tables above here: kit_mirror
MX_QSQ      equ $DC00           ; copies them into bank 7 for the 128K's
MX_SIN      equ $E000           ; double buffer
W3_STARS    equ 16
MX_RECIP    equ 0
W3_CACHE    equ $6E00           ; per-instance cached lines (K2.5)
W3_CACHES   equ NSHIPS+2*EXTRAS ; a slot each: ships, mothership, planet
W3_CLINES   equ 40
W3_PLANETS  equ EXTRAS

CAM         equ INSTS           ; the camera
SHIPS       equ INSTS+32        ; the ships, 32 bytes each
MOTHER      equ SHIPS+32*NSHIPS ; EXTRAS: the mothership, the planet
PLANET      equ MOTHER+32
NMOVE       equ NSHIPS+EXTRAS   ; instances that fly (fly, keep)
NINST       equ NSHIPS+1+2*EXTRAS ; all, the camera first
; Ship user bytes: +27 yaw rate, +28 roll rate (i8, 1/1024 rad an
; update), +29 speed (world units an update).

elapsed     equ VARS+0          ; frames this update
loops       equ VARS+1          ; word: updates
frozen      equ VARS+3          ; 1: nothing moves (tests)
nostars     equ VARS+4          ; 1: no stars (tests)
roll        equ VARS+5          ; i8: the camera's roll and pitch rates
pitch       equ VARS+6
speed       equ VARS+7          ; world units an update
tick        equ VARS+8
seed        equ VARS+9          ; word
blips       equ VARS+16         ; per screen: count, then 3 x (x, y, kind)
BLIPS1      equ 10              ; (screen 1's list at blips + 10)
bt          equ VARS+40         ; 3 x 6: each ship's w3_t this update
bar         equ VARS+64         ; the speed bar's box (x0, y0, x1, y1)
tmp         equ VARS+68         ; 8 bytes
mendi       equ VARS+76         ; the instance mend squares up next
unmended    equ VARS+77         ; updates since the last
barlen      equ VARS+78         ; the speed bar's end drawn on screen 0, 1
rates       equ VARS+80         ; 1: per-object update rates (w3_period)
calm        equ VARS+81         ; 1: the autopilot does not roll (tests)

; ---- the screen ------------------------------------------------------
VIEW_Y1     equ 127             ; the view: rows 0-127
SC_X        equ 128             ; the scanner's centre: forward is up
SC_Y        equ 160
BAR_X       equ 16              ; the speed bar: x 16-63, rows 158-161
BAR_Y       equ 158
CRUISE      equ 20
THRUST      equ 56

        org $8000
start:  di
        ld sp,STACK_TOP
        call kit_init           ; IM 2, interrupts on
        call mx_init
        IF W3_ERASE = 0
        call kit_mirror         ; the maths tables into bank 7 too
        ENDIF
        call gx_init
        call input_init
        ld hl,VARS              ; the variables and the instances
        ld de,VARS+1
        ld bc,511
        ld (hl),0
        ldir
        ld hl,view
        ld de,gx_view
        ld bc,4
        ldir
        call w3_init
        ld a,RATES
        ld (rates),a
        ld hl,$5EED
        ld (seed),hl
        call w3_stars_init
        ld a,CRUISE
        ld (speed),a
        call setup
        call hud
        IF W3_ERASE = 0
        call kit_copy_screen    ; screen 1 = screen 0 (128K)
        ld a,1
        call db_enable
        ENDIF
        ld a,RATE
        call fr_init

; ---- the main loop: one update every RATE frames -----------------------
main:   ld a,4
        call fr_update
.go:    ld (elapsed),a
        ld hl,(fr_spare)        ; the lag the caches may show: more when
        ld a,h                  ; late (no wait), less again with half a
        or l                    ; frame (512 spins) to spare: 2-4 pixels
        ld a,(w3_lag)
        jr nz,.sp
        cp 4
        jr nc,.lg
        inc a
        jr .lg
.sp:    ld b,a
        ld a,h
        cp 2
        ld a,b
        jr c,.lg
        cp 3
        jr c,.lg
        dec a
.lg:    ld (w3_lag),a
        call controls
        call fly
        call fr_begin           ; the hidden screen (128K)
        call w3_begin           ; erase: clear the view (or the shadow)
        ld ix,CAM
        call w3_camera
        ld a,(nostars)
        or a
        jr nz,.ships
        ld a,(speed)            ; stars: (each rate x elapsed) / 16:
        call .s16               ; speed steps out; roll in 64ths of a
        ld b,a                  ; radian, pitch in 2-pixel steps (the
        ld a,(roll)             ; camera's in 1024ths of a radian)
        call .s16
        ld e,a
        ld a,(pitch)
        call .s16
        ld c,a
        ld a,b
        call w3_stars
.ships: ld ix,SHIPS
        ld hl,bt
        ld b,NSHIPS
.sh:    push bc
        push hl
        ld hl,$7FFF             ; no position unless w3_draw finds one
        ld (w3_t),hl
        call rate
        call w3_draw
        pop de
        ld hl,w3_t
        ld bc,6
        ldir                    ; for the scanner
        ex de,hl
        ld bc,32
        add ix,bc
        pop bc
        djnz .sh
        IF EXTRAS
        ld ix,MOTHER
        call rate
        call w3_draw
        ld ix,PLANET            ; a circle: turning changes nothing
        xor a
        call rate.a
        call w3_draw
        ENDIF
        call w3_end             ; SHADOW: the buffer onto the screen
        call scanner
        call db_end             ; shown at the next interrupt (128K)
        call mend
        ld hl,(loops)
        inc hl
        ld (loops),hl
        jp main

; .s16: A = A * elapsed / 16 (signed, rounded down).
.s16:   push bc
        call fly.k
        pop bc
        sra a
        sra a
        sra a
        sra a
        ret

view:   db 0,0,255,VIEW_Y1

; rate: the instance's (IX) update period: with `rates`, w3_period
; with its turn this update in 256ths of a radian (its yaw and roll
; rates and the camera's roll, in 1024ths a frame, x elapsed / 4; the
; camera's pitch moves it on the screen, which the shift covers);
; without, every update. rate.a: the turn in A.
rate:   ld a,(ix+27)
        call .abs
        ld l,a
        ld h,0
        ld a,(ix+28)
        call .abs
        call .add
        ld a,(roll)
        call .abs
        call .add
        ld a,(elapsed)          ; x elapsed (1-4)
        ld b,a
        ld d,h
        ld e,l
        dec b
        jr z,.e1
.el:    add hl,de
        djnz .el
.e1:    srl h                   ; / 4, at most 255
        rr l
        srl h
        rr l
        ld a,h
        or a
        ld a,l
        jr z,.a
        ld a,255
.a:     ld b,a
        ld a,(rates)
        or a
        ld a,b
        jp nz,w3_period
        ld a,(ix+26)
        and $F9
        ld (ix+26),a
        ret
.abs:   or a
        ret p
        neg
        ret
.add:   add a,l
        ld l,a
        ret nc
        inc h
        ret

; ---- controls: keys, or the autopilot ---------------------------------
controls:
        call read_input         ; R L D U F
        ld c,a
        and $0F
        jr nz,.keys
        ld a,(tick)             ; the autopilot: slow sine weaves
        call mx_sin
        sra a
        sra a
        sra a
        sra a
        ld b,a
        ld a,(calm)
        or a
        ld a,b
        jr z,$+3
        xor a
        ld (roll),a
        ld a,(tick)
        add a,a
        add a,64
        call mx_sin
        sra a
        sra a
        sra a
        sra a
        sra a
        ld (pitch),a
        jr .thrust
.keys:  xor a
        bit 0,c                 ; right: roll clockwise (the side down)
        jr z,$+4
        sub 16
        bit 1,c
        jr z,$+4
        add a,16
        ld (roll),a
        xor a
        bit 3,c                 ; up: nose down
        jr z,$+4
        sub 16
        bit 2,c
        jr z,$+4
        add a,16
        ld (pitch),a
.thrust:
        ld a,(speed)
        bit 4,c
        jr z,.slow
        cp THRUST
        ret nc
        add a,2
        ld (speed),a
        ret
.slow:  cp CRUISE+1
        ret c
        dec a
        ld (speed),a
        ret

; ---- flying: the camera and the ships, `elapsed` updates -------------
fly:    ld a,(frozen)
        or a
        ret nz
        ld hl,tick
        inc (hl)
        ld ix,CAM
        ld a,(roll)
        call .k
        jr z,.nr
        ld e,a
        ld a,2
        call w3_turn
.nr:    ld a,(pitch)
        call .k
        jr z,.np
        ld e,a
        xor a
        call w3_turn
.np:    ld a,(speed)
        call .k
        call advance
        call recentre
        IF EXTRAS
        ld hl,(CAM+2)           ; the planet: far, it keeps its place in
        ld de,PL_X              ; the sky (moves with the camera)
        add hl,de
        ld (PLANET+2),hl
        ld hl,(CAM+4)
        ld de,PL_Y
        add hl,de
        ld (PLANET+4),hl
        ld hl,(CAM+6)
        ld de,PL_Z
        add hl,de
        ld (PLANET+6),hl
        ENDIF
        ld ix,SHIPS
        ld b,NMOVE
.s:     push bc
        ld a,(ix+27)            ; yaw
        call .k
        jr z,.s0
        ld e,a
        ld a,1
        call w3_turn
.s0:    ld a,(ix+28)            ; roll
        call .k
        jr z,.s1
        ld e,a
        ld a,2
        call w3_turn
.s1:    ld a,(ix+29)
        call .k
        call advance
        call keep
        ld bc,32
        add ix,bc
        pop bc
        djnz .s
        ret
; .k: A = A * elapsed (a rate times the frames this update); Z if 0.
.k:     ld c,a
        ld a,(elapsed)
        ld b,a
        xor a
.kl:    add a,c
        djnz .kl
        or a
        ret

; mend: with a frame or more to spare before the next update, square up
; one instance's axes (w3_orthonormalise, about 37,000 T), the next one
; each time; after 48 updates without, regardless (w3_turn's drift is
; then still well under the s0.7 matrix's step).
mend:   ld a,(frozen)
        or a
        ret nz
        ld hl,unmended
        inc (hl)
        ld a,(hl)
        cp 48
        jr nc,.go
        ld a,(frames)           ; frames since this update began
        ld hl,fr_last
        sub (hl)
        inc a
        ld hl,fr_rate
        cp (hl)
        ret nc                  ; under a frame left
.go:    xor a
        ld (unmended),a
        ld a,(mendi)
        inc a
        cp NSHIPS+1+EXTRAS
        jr c,$+3
        xor a
        ld (mendi),a
        rrca                    ; * 32
        rrca
        rrca
        ld l,a
        ld h,0
        ld de,INSTS
        add hl,de
        push hl
        pop ix
        jp w3_orthonormalise

; advance: the instance (IX) A units along its nose: pos += (nose >> 8)
; * A >> 6.
advance:
        or a
        ret z
        ld (tmp),a
        push ix
        pop hl
        inc hl
        inc hl                  ; the position
        ld b,3
.a:     push bc
        push hl
        ld de,19                ; nose k's high byte
        add hl,de
        ld a,(tmp)
        ld e,a
        ld a,(hl)
        call mx_mul8s
        ld b,6
.sr:    sra h
        rr l
        djnz .sr
        ex de,hl
        pop hl
        ld a,(hl)
        add a,e
        ld (hl),a
        inc hl
        ld a,(hl)
        adc a,d
        ld (hl),a
        inc hl
        pop bc
        djnz .a
        ret

; recentre: keep the camera within +-8192 of the origin, moving the whole
; scene when it strays (the world is i16: w3_draw cannot reach across
; the wrap).
recentre:
        ld c,2                  ; the coordinate's offset in an instance
.c:     ld b,0
        ld hl,CAM
        add hl,bc
        ld e,(hl)
        inc hl
        ld d,(hl)               ; the camera's
        ld a,d
        add a,$20
        cp $40
        jr c,.ok
        ld hl,INSTS
        add hl,bc
        ld a,NINST
.i:     push af
        ld a,(hl)
        sub e
        ld (hl),a
        inc hl
        ld a,(hl)
        sbc a,d
        ld (hl),a
        push bc
        ld bc,31
        add hl,bc
        pop bc
        pop af
        dec a
        jr nz,.i
.ok:    inc c
        inc c
        ld a,c
        cp 8
        jr nz,.c
        ret

; keep: a ship more than 6000 from the camera on an axis comes back
; ahead of it, 4800 along its nose, up to 2048 aside and 1024 up or
; down, turned anyhow.
keep:   ld c,2
.k:     ld b,0
        push ix
        pop hl
        add hl,bc
        ld e,(hl)
        inc hl
        ld d,(hl)               ; the ship's
        ld hl,CAM
        add hl,bc
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ex de,hl
        or a
        sbc hl,de               ; ship - camera
        ld de,6000
        add hl,de
        ld de,12001
        or a
        sbc hl,de
        jr nc,.away             ; beyond +-6000
        inc c
        inc c
        ld a,c
        cp 8
        jr nz,.k
        ret
.away:  ld hl,CAM+2             ; ship = camera
        push ix
        pop de
        inc de
        inc de
        ld bc,6
        ldir
        ld a,75                 ; + nose * 4800
        ld hl,CAM+21
        call .add
        call rnd8               ; + side * (-32..31) * 64
        sra a
        sra a
        ld hl,CAM+9
        call .add
        call rnd8               ; + up * (-16..15) * 64
        sra a
        sra a
        sra a
        ld hl,CAM+15
        call .add
        push ix                 ; head on: the camera's axes, side
        pop de                  ; and nose reversed (its own turns
        ld hl,8                 ; soon show it from other sides)
        add hl,de
        ex de,hl
        ld hl,CAM+8
        ld bc,18
        ldir
        ld b,3                  ; side: +8, +10, +12
        ld de,8
        call .negv
        ld b,3                  ; nose: +20, +22, +24
        ld de,20
        call .negv
        call rnd8
        and 1
        ret z
        ld a,(ix+27)            ; and the yaw the other way, half the time
        neg
        ld (ix+27),a
        ret
; .negv: negate B words of the instance at IX from offset DE on.
.negv:  push ix
        pop hl
        add hl,de
.nv:    xor a
        sub (hl)
        ld (hl),a
        inc hl
        ld a,0
        sbc a,(hl)
        ld (hl),a
        inc hl
        djnz .nv
        ret
; .add: position += (axis >> 8) * A (the axis's high bytes at HL, HL+2,
; HL+4).
.add:   ld (tmp+1),a
        push ix
        pop de
        inc de
        inc de
        ld b,3
.ad:    push bc
        push hl
        push de
        ld a,(tmp+1)
        ld e,a
        ld a,(hl)
        call mx_mul8s
        ex de,hl
        pop hl
        ld a,(hl)
        add a,e
        ld (hl),a
        inc hl
        ld a,(hl)
        adc a,d
        ld (hl),a
        inc hl
        ex de,hl
        pop hl
        inc hl
        inc hl
        pop bc
        djnz .ad
        ret

; rnd8: A = a random byte (16-bit xorshift).
rnd8:   push hl
        ld hl,(seed)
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
        pop hl
        ret

; ---- the start: the camera and the ships --------------------------------
setup:  xor a
        ld e,a
        ld c,a
        ld hl,CAM+8
        call w3_matrix          ; looking along +z
        ld iy,fleet
        ld ix,SHIPS
        ld b,NSHIPS
        call .s
        IF EXTRAS
        ld iy,mothership        ; IX: MOTHER, then PLANET
        ld b,2
        call .s
        ENDIF
        ld ix,SHIPS             ; a cache slot each
        ld b,NSHIPS+2*EXTRAS
        xor a
.f:     ld (ix+26),a
        add a,W3_SLOT
        ld de,32
        add ix,de
        djnz .f
        ret
.s:     push bc
        push ix
        pop de
        push iy
        pop hl
        ld bc,8
        ldir                    ; object, position
        push ix
        pop hl
        ld de,8
        add hl,de
        ld a,(iy+8)
        ld e,(iy+9)
        ld c,(iy+10)
        call w3_matrix
        ld (ix+26),0
        ld a,(iy+11)
        ld (ix+27),a
        ld a,(iy+12)
        ld (ix+28),a
        ld a,(iy+13)
        ld (ix+29),a
        ld bc,14
        add iy,bc
        ld bc,32
        add ix,bc
        pop bc
        djnz .s
        ret

; object, x, y, z, yaw, pitch, roll, yaw rate, roll rate, speed
PL_X        equ 4000            ; the planet's place from the camera
PL_Y        equ 2400
PL_Z        equ 9000
mothership:
        dw m_mother, 1800, 500, 5600
        db 60, 0, 0, 3, 0, 4
        dw m_planet, PL_X, PL_Y, PL_Z
        db 0, 0, 0, 0, 0, 0
m_planet:                       ; a planet: radius 90 << 4 (W3_PLANETS)
        db 0, 0, 0, 4, 90, 2
fleet:  dw m_kestrel, -500, 120, 2400
        db 40, 10, 0, 12, 9, 10
        dw m_quill, 700, -220, 3400
        db 200, 240, 30, -9, 14, 16
        dw m_tortoise, -260, -480, 4600
        db 100, 0, 0, 5, 0, 6

; ---- the HUD: drawn once on screen 0 ------------------------------------
hud:    ld hl,$5800             ; the view: white; the panel: green
        ld de,$5801
        ld bc,511
        ld (hl),$47
        ldir
        ld hl,$5A00
        ld de,$5A01
        ld bc,255
        ld (hl),$44
        ldir
        ld hl,sc_box
        call gx_rect
        ld hl,(SC_X-26)*256+SC_Y-26     ; the forward cone
        ld de,SC_X*256+SC_Y
        call gx_line
        ld hl,(SC_X+26)*256+SC_Y-26
        ld de,SC_X*256+SC_Y
        call gx_line
        ld hl,bar_box
        jp gx_rect

sc_box: db SC_X-50, SC_Y-30, SC_X+50, SC_Y+30
bar_box: db BAR_X-2, BAR_Y-2, BAR_X+49, BAR_Y+5

; ---- the scanner: this screen's old blips off, the new ones on ---------
scanner:
        ld hl,blips             ; this screen's list
        ld a,(scr_hi)
        cp $C0
        jr nz,.s0
        ld hl,blips+BLIPS1
.s0:    ld (tmp+4),hl
        ld b,(hl)               ; erase: XOR them again
        inc hl
        inc b
        jr .e2
.e1:    push bc
        call blip
        pop bc
.e2:    djnz .e1
        ld hl,(tmp+4)
        ld (hl),0
        ld ix,bt                ; each ship's camera-space position
        ld b,NSHIPS
.n:     push bc
        call .one
        ld bc,6
        add ix,bc
        pop bc
        djnz .n
        ld a,(speed)            ; the speed bar: speed * 7 / 8 long
        ld b,a
        srl a
        srl a
        srl a
        neg
        add a,b
        cp 48
        jr c,$+4
        ld a,47
        add a,BAR_X
        ld (tmp),a
        ld hl,barlen            ; this screen's bar as it stands
        ld a,(scr_hi)
        cp $C0
        jr nz,.b0
        inc hl
.b0:    ld a,(tmp)
        cp (hl)
        ret z                   ; unchanged
        ld (hl),a
        ld c,BAR_Y
.b:     push bc
        ld a,$FF
        ld (gx_pat),a
        ld a,(tmp)
        ld e,a
        ld a,BAR_X
        call gx_hline
        pop bc
        push bc
        xor a
        ld (gx_pat),a
        ld a,(tmp)
        inc a
        ld e,BAR_X+47
        cp BAR_X+48
        call c,gx_hline
        pop bc
        inc c
        ld a,c
        cp BAR_Y+4
        jr nz,.b
        ret
; .one: the ship at IX's T (x, y, z) as a blip, if within range (|x| <
; 6016, |z| < 6912): x / 128 right, z / 256 up from the centre.
.one:   ld l,(ix+4)
        ld h,(ix+5)
        ld de,6911
        add hl,de
        ld de,13823
        or a
        sbc hl,de
        ret nc
        ld l,(ix+0)
        ld h,(ix+1)
        ld de,6015
        add hl,de
        ld de,12031
        or a
        sbc hl,de
        ret nc
        ld hl,(tmp+4)           ; the list's next entry
        ld a,(hl)
        inc (hl)
        ld e,a
        add a,a
        add a,e
        inc a
        ld e,a
        ld d,0
        add hl,de
        ld e,(ix+0)
        ld d,(ix+1)
        ex de,hl
        add hl,hl
        ld a,h
        ex de,hl
        add a,SC_X
        ld (hl),a
        inc hl
        ld a,(ix+5)
        neg
        add a,SC_Y
        ld (hl),a
        inc hl
        ld a,(ix+3)             ; kind: 1 below the camera's plane
        rlca
        and 1
        ld (hl),a
        dec hl
        dec hl
        jp blip

; blip: XOR the blip at HL (x, y, kind) on; HL past it.
blip:   ld a,(hl)
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        push hl
        push de
        push af
        call gx_xplot           ; (x, y)
        pop af
        pop de
        push de
        push af
        inc a
        call gx_xplot           ; (x + 1, y)
        pop af
        pop de
        bit 0,d
        jr nz,.done             ; below: a dash
        inc e
        push de
        push af
        call gx_xplot           ; (x, y + 1)
        pop af
        pop de
        inc a
        call gx_xplot
.done:  pop hl
        ret

; ---- the models (gen/models.asm: make_model's output) -----------------
        include "gen/models.asm"

; ---- the Kit -------------------------------------------------------------
        include "../kit/core.asm"
        include "../kit/input.asm"
        include "../kit/maths.asm"
        include "../kit/pixel.asm"
        include "../kit/frame.asm"
        include "../kit/wire.asm"
code_end:
        assert code_end <= GX_TAB
