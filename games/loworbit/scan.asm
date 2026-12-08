; =====================================================================
; Low Orbit: the scanner's dots (lines 8-23, above the sprites' view, so
; nothing else draws there). The game fills scan_x, scan_y (scan_n dots;
; y 0: none) each update; scan_draw moves the dots on the screen being
; drawn (scr_hi: on the 128K each screen keeps its own, the two show
; different updates), clearing a dot where it was and setting it where
; it is now, and leaves a dot that did not move alone.
; =====================================================================
;@ var scan_x:u8[SCAN_N]
;@ var scan_y:u8[SCAN_N]
;@ var scan_n:u8
;@ const SCAN_N
SCAN_N      equ 16

; scan_draw: the dots on the screen scr_hi says.
;@ scan_draw()
;@   clobbers AF BC DE HL IX
;@   cost 900..9000
;@   stack 6
scan_draw:
        ld ix,scan_old0         ; this screen's dots as drawn
        ld a,(scr_hi)
        cp $C0
        jr nz,.s
        ld ix,scan_old1
.s:     ld hl,scan_x
        ld b,SCAN_N
.d:     push bc
        ld c,(hl)               ; x
        push hl
        ld de,SCAN_N
        add hl,de
        ld e,(hl)               ; y
        ld a,SCAN_N
        sub b                   ; the dot's index: from scan_n on, none
        ld d,a
        ld a,(scan_n)
        cp d
        jr z,.off
        jr nc,.on
.off:   ld e,0
.on:    ld a,(ix+1)             ; the same as drawn: nothing to do
        cp e
        jr nz,.m
        ld a,(ix+0)
        cp c
        jr z,.n
.m:     call scan_move
.n:     pop hl
        inc hl
        inc ix
        inc ix
        pop bc
        djnz .d
        ret

; scan_move: the dot IX holds (x, y; y 0: none) cleared, dot C, E set
; (E 0: none) and kept there.
;@ scan_move(IX=old:ptr, C=x:u8, E=y:u8)
;@   clobbers AF DE HL
;@   cost 60..600
;@   stack 4
;@   internal
scan_move:
        ld a,(ix+1)
        or a
        jr z,.new
        push de
        ld e,a
        ld a,(ix+0)
        call scan_addr
        cpl
        and (hl)
        ld (hl),a
        pop de
.new:   ld (ix+0),c
        ld (ix+1),e
        ld a,e
        or a
        ret z
        ld a,c
        call scan_addr
        or (hl)
        ld (hl),a
        ret

; scan_addr: HL = the byte of pixel A, E on the screen scr_hi says, A =
; its bit.
;@ scan_addr(A=x:u8, E=y:u8) -> HL=addr:ptr, A=mask:u8
;@   clobbers F D
;@   cost 150..290
;@   internal
scan_addr:
        ld d,a
        rrca
        rrca
        rrca
        and 31
        ld l,a
        ld a,e
        rlca
        rlca
        and $E0
        or l
        ld l,a
        ld a,e
        and 7
        ld h,a
        ld a,e
        rrca
        rrca
        rrca
        and $18
        or h
        ld h,a
        ld a,(scr_hi)
        or h
        ld h,a
        ld a,d
        and 7
        ld d,a
        ld a,$80
        ret z
.r:     rrca
        dec d
        jr nz,.r
        ret

; scan_reset: no dots drawn on either screen (the screens drawn blank).
;@ scan_reset()
;@   clobbers AF BC DE HL
;@   cost 1500..1700
scan_reset:
        ld hl,scan_old0
        ld de,scan_old0+1
        ld bc,4*SCAN_N-1
        ld (hl),0
        ldir
        ret

scan_n:     db 0
scan_x:     ds SCAN_N
scan_y:     ds SCAN_N
scan_old0:  ds 2*SCAN_N         ; screen 0: x, y a dot
scan_old1:  ds 2*SCAN_N         ; screen 1
