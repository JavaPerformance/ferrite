; =====================================================================
; Ferrite Game Kit - input2 (in_): the Fuller joystick and the
; Kempston mouse as control methods for read_input, the key codes by
; name, and the names of the control methods (for menus).
;
;       ld a,CTRL_FULL          ; or CTRL_MOUSE: read_input reads them
;       ld (in_mode),a          ; (ui_controls offers every method)
;       call read_input         ; A = bits as the Kempston port
;
; With this module in the build, IN_EXT is defined and the base Kit's
; read_input (input.asm) passes in_mode CTRL_FULL and CTRL_MOUSE here;
; without it, input.asm assembles to the same bytes as before K5.
;
; Fuller box: port $7F, active low: bit 0 up, 1 down, 2 left, 3 right,
; 7 fire. Kempston mouse: X at $FBDF (grows rightwards), Y at $FFDF
; (grows upwards), buttons at $FADF (active low: bit 0 right, bit 1
; left). As a joystick, the mouse moved at least IN_MOUSE_STEP counts
; since its last report gives that direction (one report per move: the
; counts are used up), either button is fire.
;
; Keyboard reads in the Kit keep bits 0-4 of port $FE only: bit 6 (EAR)
; never reads as a key on an Issue 2 keyboard (docs/HARDWARE.md).
;
;@ module input2 uses core input
;@ config IN_EXT 1
;@ config IN_MOUSE_STEP 4
;@ reserve IN2_VARS 4 any
; =====================================================================

;@ const CTRL_FULL
;@ const CTRL_MOUSE
;@ const CTRL_COUNT
CTRL_FULL   equ 5       ; the Fuller box, port $7F (active low)
CTRL_MOUSE  equ 6       ; the Kempston mouse as a joystick
CTRL_COUNT  equ 7       ; control methods (CTRL_KEYS .. CTRL_MOUSE)

; Key codes (scan_key, set_key, key_name, ui_ hot keys): half-row * 5 +
; bit, rows from port $FEFE to $7FFE. KEY_NONE: no key.
;@ const KEY_NONE
;@ const KEY_CAPS
;@ const KEY_Z
;@ const KEY_X
;@ const KEY_C
;@ const KEY_V
;@ const KEY_A
;@ const KEY_S
;@ const KEY_D
;@ const KEY_F
;@ const KEY_G
;@ const KEY_Q
;@ const KEY_W
;@ const KEY_E
;@ const KEY_R
;@ const KEY_T
;@ const KEY_1
;@ const KEY_2
;@ const KEY_3
;@ const KEY_4
;@ const KEY_5
;@ const KEY_0
;@ const KEY_9
;@ const KEY_8
;@ const KEY_7
;@ const KEY_6
;@ const KEY_P
;@ const KEY_O
;@ const KEY_I
;@ const KEY_U
;@ const KEY_Y
;@ const KEY_ENTER
;@ const KEY_L
;@ const KEY_K
;@ const KEY_J
;@ const KEY_H
;@ const KEY_SPACE
;@ const KEY_SYM
;@ const KEY_M
;@ const KEY_N
;@ const KEY_B
KEY_NONE    equ $FF
KEY_CAPS    equ 0
KEY_Z       equ 1
KEY_X       equ 2
KEY_C       equ 3
KEY_V       equ 4
KEY_A       equ 5
KEY_S       equ 6
KEY_D       equ 7
KEY_F       equ 8
KEY_G       equ 9
KEY_Q       equ 10
KEY_W       equ 11
KEY_E       equ 12
KEY_R       equ 13
KEY_T       equ 14
KEY_1       equ 15
KEY_2       equ 16
KEY_3       equ 17
KEY_4       equ 18
KEY_5       equ 19
KEY_0       equ 20
KEY_9       equ 21
KEY_8       equ 22
KEY_7       equ 23
KEY_6       equ 24
KEY_P       equ 25
KEY_O       equ 26
KEY_I       equ 27
KEY_U       equ 28
KEY_Y       equ 29
KEY_ENTER   equ 30
KEY_L       equ 31
KEY_K       equ 32
KEY_J       equ 33
KEY_H       equ 34
KEY_SPACE   equ 35
KEY_SYM     equ 36
KEY_M       equ 37
KEY_N       equ 38
KEY_B       equ 39

in2_mx      equ IN2_VARS+0      ; the mouse's X and Y at its last report
in2_my      equ IN2_VARS+1
in2_ret     equ IN2_VARS+2      ; in2_mouse: 1 return, 0 on to read_input

; ---------------------------------------------------------------------
; in2_read: read_input's reader for CTRL_FULL and CTRL_MOUSE (A = the
; mode); finishes in read_input (in_force, in_new, in_now).
;@ in2_read(A=mode:u8) -> A=bits:u8
;@   internal
;@   clobbers F B DE HL
;@   cost 147..240
; ---------------------------------------------------------------------
in2_read:
        cp CTRL_MOUSE
        jr z,in_mouse.r0
        in a,($7F)              ; Fuller: active low
        cpl
        ld b,a                  ; bits 0-3 up, down, left, right, 7 fire
        xor a
        rr b                    ; reversed: up -> bit 3, right -> bit 0
        rla
        rr b
        rla
        rr b
        rla
        rr b
        rla
        bit 3,b                 ; (fire, now bit 3)
        jp z,read_input.got
        or IN_FIRE
        jp read_input.got

; ---------------------------------------------------------------------
; in_mouse: the Kempston mouse as joystick bits (IN_*): a direction
; for a move of at least IN_MOUSE_STEP counts since the last report on
; that axis (the counts are used up), IN_FIRE for either button.
; read_input calls it in CTRL_MOUSE mode; call it directly to read the
; mouse beside other controls.
;@ in_mouse() -> A=bits:u8
;@   clobbers F B DE HL
;@   cost 190..240
; ---------------------------------------------------------------------
in_mouse:
        ld a,1
        jr .go
.r0:    xor a                   ; (read_input's: on to read_input.got)
.go:    ld (in2_ret),a
        ld e,0                  ; E = the bits
        ld hl,in2_mx
        ld a,$FB                ; X
        in a,($DF)
        ld d,a
        sub (hl)                ; A = moved (signed)
        jp p,.xr
        neg
        cp IN_MOUSE_STEP
        jr c,.y
        set 1,e                 ; left
        ld (hl),d
        jr .y
.xr:    cp IN_MOUSE_STEP
        jr c,.y
        set 0,e                 ; right
        ld (hl),d
.y:     inc hl
        ld a,$FF                ; Y (grows upwards)
        in a,($DF)
        ld d,a
        sub (hl)
        jp p,.yu
        neg
        cp IN_MOUSE_STEP
        jr c,.b
        set 2,e                 ; down
        ld (hl),d
        jr .b
.yu:    cp IN_MOUSE_STEP
        jr c,.b
        set 3,e                 ; up
        ld (hl),d
.b:     ld a,$FA                ; buttons, active low
        in a,($DF)
        cpl
        and 3
        jr z,.r
        set 4,e                 ; IN_FIRE
.r:     ld a,(in2_ret)
        or a
        ld a,e
        ret nz
        jp read_input.got

; ---------------------------------------------------------------------
; in_name: the name of control method A (CTRL_KEYS .. CTRL_MOUSE), a
; 0-terminated text of at most 10 characters ("KEYBOARD", "KEMPSTON",
; "SINCLAIR 1", "SINCLAIR 2", "CURSOR", "FULLER", "MOUSE").
;@ in_name(A=mode:u8) -> HL=name:ptr<const char>
;@   clobbers AF B
;@   cost 33..399
;@   pure
;@   requires mode < CTRL_COUNT
; ---------------------------------------------------------------------
in_name:
        ld hl,in2_names
        or a
        ret z
        ld b,a
.n:     ld a,(hl)
        inc hl
        or a
        jr nz,.n
        djnz .n
        ret

in2_names:
        db "KEYBOARD",0,"KEMPSTON",0,"SINCLAIR 1",0,"SINCLAIR 2",0
        db "CURSOR",0,"FULLER",0,"MOUSE",0

; ---------------------------------------------------------------------
; in_any: NZ if any key is down or the selected controls report any
; bit (read without changing in_now / in_new). For "press any key"
; screens on every kind of control.
;@ in_any() -> NZ=pressed:bool
;@   clobbers AF B DE HL
;@   cost 85..390
;@   stack 6
; ---------------------------------------------------------------------
in_any:
        xor a
        in a,($FE)              ; every half-row at once
        cpl
        and $1F
        ret nz
        ld a,(in_mode)
        or a
        ret z                   ; (keys: already seen)
        ld hl,(in_now)          ; read_input would change in_now, in_new:
        push hl                 ; keep them (and in_force: not ORed in)
        ld a,(in_force)
        push af
        xor a
        ld (in_force),a
        ld a,(in_mode)
        cp CTRL_MOUSE           ; (the mouse: buttons only, so a still
        jr nz,.r                ; mouse never counts)
        ld a,$FA
        in a,($DF)
        cpl
        and 3
        jr .k
.r:     call read_input
.k:     ld b,a
        pop af
        ld (in_force),a
        pop hl
        ld (in_now),hl
        ld a,b
        or a
        ret
