; Planted bug: down + fire together (A and SPACE, or the joystick) jumps through a table
; entry that is not there, into the ROM's empty space.
STACK_TOP   equ $FF00

            org $8000
start:      di
            ld sp,STACK_TOP
            ei
loop:       halt
            call beat
            call input
            and $14             ; down | fire
            cp $14
            jr nz,loop
            ld hl,(actions+8)   ; the bug: the table has 4 entries
            jp (hl)

; Directions and fire as Kit bits (fire 16, up 8, down 4, left 2,
; right 1), from a Kempston joystick or Q A O P and SPACE.
input:      in a,($1F)
            and $1F
            ld c,a
            ld a,$FD            ; A S D F G
            in a,($FE)
            bit 0,a
            jr nz,noa
            set 2,c
noa:        ld a,$7F            ; SPACE SYM M N B
            in a,($FE)
            bit 0,a
            jr nz,nosp
            set 4,c
nosp:       ld a,$FB            ; Q W E R T
            in a,($FE)
            bit 0,a
            jr nz,noq
            set 3,c
noq:        ld a,$DF            ; P O I U Y
            in a,($FE)
            bit 0,a
            jr nz,no_p
            set 0,c
no_p:       bit 1,a
            jr nz,noo
            set 1,c
noo:        ld a,c
            ret

beat:       ld hl,$57FF
            inc (hl)
            ret

actions:    dw loop, loop, loop, loop
            dw $3A00            ; past the table: the ROM's empty space
            end start
