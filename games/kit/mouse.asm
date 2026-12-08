; =====================================================================
; Ferrite Game Kit 2 - mouse (ms_): the Kempston mouse as a pointer:
; detection, position clamped to the screen, buttons, and an 8x8 XOR
; pointer drawn over the picture (for menus, editors, strategy games).
; As a joystick for read_input, see input2.asm (CTRL_MOUSE).
;
;       call ms_detect          ; A = 1 if a mouse answers
;   loop:
;       call frame_sync
;       call ms_update          ; erase, read, draw: ms_x, ms_y, ms_buttons
;
; Ports: X at $FBDF (grows rightwards), Y at $FFDF (grows upwards),
; buttons at $FADF (active low: bit 0 right, bit 1 left, bit 2 middle).
; The counters wrap at 256; ms_read adds the signed change since the
; last read, so a move of up to 127 counts a frame is followed.
; ms_x is 0..MS_XMAX, ms_y 0..MS_YMAX (0 = the top line); ms_buttons:
; bit 0 left, bit 1 right, bit 2 middle (1 = down).
;
; Detection: X and Y are read 10 times each, 37 T apart; a mouse holds
; still over 370 T, while a missing one reads the floating bus ($FF in
; every line's blanking) or $FF: "present" needs equal reads that are
; not all $FF (a mouse parked at X = Y = 255 is taken as absent, once).
;
;@ module mouse
;@ config MS_XMAX 248
;@ config MS_YMAX 184
;@ reserve MS_VARS 12 any
; =====================================================================

;@ var ms_have:u8 readonly
;@ var ms_x:u8
;@ var ms_y:u8
;@ var ms_buttons:u8 readonly
ms_have     equ MS_VARS+0
ms_x        equ MS_VARS+1
ms_y        equ MS_VARS+2
ms_buttons  equ MS_VARS+3
ms_rx       equ MS_VARS+4       ; the counters at the last read
ms_ry       equ MS_VARS+5
ms_drawn    equ MS_VARS+6       ; 1: the pointer is on the screen at
ms_dx       equ MS_VARS+7       ; ms_dx, ms_dy
ms_dy       equ MS_VARS+8

; ---------------------------------------------------------------------
; ms_detect: A = 1 if a Kempston mouse answers (also ms_have); the
; counters read now are the start (the pointer stays where it is).
;@ ms_detect() -> A=present:u8
;@   clobbers F BC DE HL
;@   cost 300..1000
;@   stack 2
; ---------------------------------------------------------------------
ms_detect:
        ld bc,$FBDF
        call .same
        jr nz,.no
        ld h,a
        ld b,$FF
        call .same
        jr nz,.no
        ld l,a
        and h
        inc a
        jr z,.no                ; both $FF: nothing there
        ld (ms_rx),hl           ; ms_rx = X, ms_ry = Y
        ld a,1
        jr .done
.no:    xor a
.done:  ld (ms_have),a
        ret
; port BC read 10 times: Z and A = the value if all equal
.same:  in e,(c)
        ld d,9
.r:     in a,(c)                ; 12
        cp e                    ; 4
        ret nz                  ; 5
        dec d                   ; 4
        jr nz,.r                ; 12
        ld a,e
        ret

; ---------------------------------------------------------------------
; ms_read: the counters' change since the last read moves ms_x, ms_y
; (clamped); ms_buttons from the button port. Without a mouse
; (ms_have 0) nothing changes.
;@ ms_read()
;@   clobbers AF BC DE HL
;@   cost 34..230
;@   stack 2
; ---------------------------------------------------------------------
ms_read:
        ld a,(ms_have)
        or a
        ret z
        ld bc,$FBDF
        in a,(c)
        ld hl,ms_rx
        ld e,(hl)
        ld (hl),a
        sub e                   ; dx (signed)
        ld e,a
        ld a,(ms_x)
        ld d,MS_XMAX
        call .move
        ld (ms_x),a
        ld b,$FF
        in a,(c)
        ld hl,ms_ry
        ld e,(hl)
        ld (hl),a
        sub e
        neg                     ; dy: the counter grows upwards
        ld e,a
        ld a,(ms_y)
        ld d,MS_YMAX
        call .move
        ld (ms_y),a
        ld b,$FA
        in a,(c)
        cpl
        ld e,a                  ; bit 0 right, 1 left, 2 middle
        and 4
        bit 1,e
        jr z,.nl
        or 1
.nl:    bit 0,e
        jr z,.nr
        or 2
.nr:    ld (ms_buttons),a
        ret
; A = A + E (signed), clamped to 0..D
.move:  bit 7,e
        jr nz,.neg
        add a,e
        jr c,.max
        cp d
        ret c
.max:   ld a,d
        ret
.neg:   add a,e
        ret c                   ; still >= 0
        xor a
        ret

; ---------------------------------------------------------------------
; ms_draw: the pointer (MS_PTR, 8 bytes, or the Kit's arrow) XORed onto
; the screen at ms_x, ms_y; ms_erase XORs it off again where it was
; drawn. ms_update: erase, read, draw (once a frame).
;@ ms_draw()
;@   clobbers AF B DE HL
;@   cost 700..900
;@   stack 4
;@ ms_erase()
;@   clobbers AF B DE HL
;@   cost 20..900
;@   stack 4
;@ ms_update()
;@   clobbers AF BC DE HL
;@   cost 60..2100
;@   stack 6
; ---------------------------------------------------------------------
ms_update:
        call ms_erase
        call ms_read
ms_draw:
        ld a,(ms_x)
        ld (ms_dx),a
        ld a,(ms_y)
        ld (ms_dy),a
        ld a,1
        ld (ms_drawn),a
        jr ms_xor
ms_erase:
        ld a,(ms_drawn)
        or a
        ret z
        xor a
        ld (ms_drawn),a
; XOR the pointer at ms_dx, ms_dy: 8 lines, each over two bytes
;@ ms_xor()
;@   internal
;@   clobbers AF B DE HL
;@   cost 700..900
;@   stack 4
ms_xor: ld a,(ms_dy)
        ld e,a                  ; E = line
        ld hl,ms_arrow
        ld b,8
.l:     push bc
        push hl
        ld a,e                  ; screen address of line E, column dx/8
        and 7
        or $40
        ld h,a
        ld a,e
        rra
        rra
        rra
        and $18
        or h
        ld h,a
        ld a,e
        rla
        rla
        and $E0
        ld l,a
        ld a,(ms_dx)
        rra
        rra
        rra
        and 31
        or l
        ld l,a                  ; HL = the screen byte
        ex (sp),hl              ; HL = the pointer's row
        ld d,(hl)
        inc hl
        ex (sp),hl
        ld a,(ms_dx)
        and 7
        ld c,0                  ; D C = the row shifted right
        jr z,.x
        ld b,a
.s:     srl d
        rr c
        djnz .s
.x:     ld a,(hl)
        xor d
        ld (hl),a
        ld a,l
        and 31
        cp 31
        jr z,.n                 ; (the right edge: no second byte)
        inc l
        ld a,(hl)
        xor c
        ld (hl),a
.n:     pop hl
        pop bc
        inc e
        djnz .l
        ret

        IFDEF MS_PTR
ms_arrow equ MS_PTR
        ELSE
ms_arrow:
        db %10000000
        db %11000000
        db %11100000
        db %11110000
        db %11111000
        db %11100000
        db %10110000
        db %00011000
        ENDIF
