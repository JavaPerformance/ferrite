; =====================================================================
; Ferrite Game Kit - input: redefinable keys, Kempston, Sinclair 1 / 2
; (Interface 2) and cursor joysticks, read into one Kempston-style byte.
; =====================================================================
;@ module input uses core
;
; Result bits (as the Kempston port):
;@ const IN_RIGHT flag
;@ const IN_LEFT flag
;@ const IN_DOWN flag
;@ const IN_UP flag
;@ const IN_FIRE flag
IN_RIGHT    equ $01
IN_LEFT     equ $02
IN_DOWN     equ $04
IN_UP       equ $08
IN_FIRE     equ $10
; Control methods (in_mode):
;@ const CTRL_KEYS
;@ const CTRL_KEMP
;@ const CTRL_SIN1
;@ const CTRL_SIN2
;@ const CTRL_CURS
CTRL_KEYS   equ 0       ; the redefinable keys in in_keys
CTRL_KEMP   equ 1       ; Kempston, port $1F (active high)
CTRL_SIN1   equ 2       ; Sinclair 1 = Interface 2 left/player 1 = 6 7 8 9 0
CTRL_SIN2   equ 3       ; Sinclair 2 = Interface 2 right/player 2 = 1 2 3 4 5
CTRL_CURS   equ 4       ; cursor / Protek / AGF = 5 8 6 7 0
; (Kit 5's input2.asm adds CTRL_FULL, the Fuller joystick, and
; CTRL_MOUSE, the Kempston mouse: with it in the build (IN_EXT),
; read_input passes those modes to in2_read. Without it these lines
; assemble to the same bytes as before.)
;
; Every keyboard read here keeps bits 0-4 only, so bit 6 (EAR: an
; Issue 2 keyboard, or a tape signal) never reads as a key.
;
; Key codes 0-39: half-row * 5 + bit, rows from port $FEFE to $7FFE
; (Caps Z X C V, A S D F G, Q W E R T, 1 2 3 4 5, 0 9 8 7 6, P O I U Y,
; Enter L K J H, Space Sym M N B).
;
; Variables at KIT_VARS+64..79:
;@ var in_mode:u8
;@ var in_now:u8 readonly by read_input
;@ var in_new:u8 readonly by read_input
;@ var in_force:u8
in_keys     equ KIT_VARS+64     ; 5 x (row port high byte, bit mask): R L D U F
in_mode     equ KIT_VARS+74
in_now      equ KIT_VARS+75     ; bits read by the last read_input
in_new      equ KIT_VARS+76     ; bits that went down at the last read_input
in_force    equ KIT_VARS+77     ; ORed into the result (demo autopilot, tests)

; ---------------------------------------------------------------------
; input_init: default keys (P right, O left, A down, Q up, SPACE fire),
; keyboard mode. Clobbers AF, BC, DE, HL.
;@ input_init()
;@   setup 30
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
input_init:
        ld hl,in_default
        ld de,in_keys
        ld bc,10
        ldir
        xor a
        ld (in_mode),a
        ld (in_now),a
        ld (in_new),a
        ld (in_force),a
        ret

in_default:
        db $DF,$01              ; P
        db $DF,$02              ; O
        db $FD,$01              ; A
        db $FB,$01              ; Q
        db $7F,$01              ; SPACE
; fixed key sets for the joysticks that are wired to keys (R L D U F)
in_sin1:
        db $EF,$08, $EF,$10, $EF,$04, $EF,$02, $EF,$01  ; 7 6 8 9 0
in_sin2:
        db $F7,$02, $F7,$01, $F7,$04, $F7,$08, $F7,$10  ; 2 1 3 4 5
in_curs:
        db $EF,$04, $F7,$10, $EF,$10, $EF,$08, $EF,$01  ; 8 5 6 7 0

; ---------------------------------------------------------------------
; read_input: read the selected controls.
;   Out: A = in_now = bits (IN_*), in_new = bits newly pressed
;   Clobbers: F, B, DE, HL.  Keys: 533-568 T (Sinclair / cursor up to
;   621 T); Kempston: 136 T.
;@ read_input() -> A=bits:u8
;@   frame end 20
;@   clobbers F B DE HL
;@   cost 136..621
; ---------------------------------------------------------------------
read_input:
        ld a,(in_mode)
        cp CTRL_KEMP
        jr z,.kemp
        IFDEF IN_EXT
        cp CTRL_FULL            ; Kit 5 (input2.asm): Fuller, mouse
        jp nc,in2_read
        ENDIF
        ld hl,in_keys
        or a
        jr z,.keys
        ld hl,in_sin1
        cp CTRL_SIN1
        jr z,.keys
        ld hl,in_sin2
        cp CTRL_SIN2
        jr z,.keys
        ld hl,in_curs
.keys:  ld de,$0100             ; D = bit, E = result
        ld b,5
.k:     ld a,(hl)
        inc hl
        in a,($FE)
        cpl
        and (hl)
        inc hl
        jr z,.up
        ld a,e
        or d
        ld e,a
.up:    sla d
        djnz .k
        ld a,e
        jr .got
.kemp:  xor a                   ; port $001F
        in a,($1F)
        and $1F
.got:   ld hl,in_force
        or (hl)
        ld b,a
        ld a,(in_now)
        cpl
        and b
        ld (in_new),a
        ld a,b
        ld (in_now),a
        ret

; ---------------------------------------------------------------------
; scan_key: A = code (0-39) of a pressed key, or $FF if none (the lowest
; code wins). Clobbers AF, BC, E.
;@ scan_key() -> A=key:u8
;@   clobbers F BC E
;@   cost 82..645
; ---------------------------------------------------------------------
scan_key:
        ld bc,$FEFE
        ld e,0
.row:   in a,(c)
        cpl
        and $1F
        jr nz,.found
        ld a,e
        add a,5
        ld e,a
        rlc b
        jr c,.row
        ld a,$FF
        ret
.found: rrca
        jr c,.got
        inc e
        jr .found
.got:   ld a,e
        ret

; any_key: NZ if any key is pressed (or fire on the selected joystick).
; Clobbers AF.
;@ any_key() -> NZ=pressed:bool
;@   clobbers AF
;@   cost 37..90
any_key:
        xor a
        in a,($FE)              ; all half-rows at once
        cpl
        and $1F
        ret nz
        ld a,(in_mode)
        cp CTRL_KEMP
        jr nz,.no
        xor a
        in a,($1F)
        and IN_FIRE
        ret
.no:    xor a
        ret

; ---------------------------------------------------------------------
; key_bits: A = key code -> D = row port high byte, E = bit mask.
; Clobbers AF, B.
;@ key_bits(A=key:u8) -> D=port_hi:u8, E=mask:u8
;@   clobbers AF B
;@   pure
; set_key: A = key code, C = control index (0 R, 1 L, 2 D, 3 U, 4 F):
; store it in in_keys. Clobbers AF, B, DE, HL.
;@ set_key(A=key:u8, C=control:u8)
;@   clobbers AF B DE HL
;@   stack 2
; ---------------------------------------------------------------------
key_bits:
        ld d,$FE                ; row 0
        ld e,a
.r:     ld a,e
        cp 5
        jr c,.b
        sub 5
        ld e,a
        rlc d
        jr .r
.b:     ld b,a
        ld a,1
        inc b
.s:     dec b
        jr z,.e
        add a,a
        jr .s
.e:     ld e,a
        ret

set_key:
        call key_bits
        ld hl,in_keys
        ld a,c
        add a,a
        add a,l
        ld l,a
        jr nc,.n
        inc h
.n:     ld (hl),d
        inc hl
        ld (hl),e
        ret

; key_name: A = key code -> HL = its name (0-terminated). Clobbers AF, B.
;@ key_name(A=key:u8) -> HL=name:ptr
;@   clobbers AF B
;@   pure
;@   requires code 0-39
key_name:
        ld hl,key_names
        or a
        ret z
        ld b,a
.n:     ld a,(hl)
        inc hl
        or a
        jr nz,.n
        djnz .n
        ret

key_names:
        db "CAPS",0,"Z",0,"X",0,"C",0,"V",0
        db "A",0,"S",0,"D",0,"F",0,"G",0
        db "Q",0,"W",0,"E",0,"R",0,"T",0
        db "1",0,"2",0,"3",0,"4",0,"5",0
        db "0",0,"9",0,"8",0,"7",0,"6",0
        db "P",0,"O",0,"I",0,"U",0,"Y",0
        db "ENTER",0,"L",0,"K",0,"J",0,"H",0
        db "SPACE",0,"SYM",0,"M",0,"N",0,"B",0
