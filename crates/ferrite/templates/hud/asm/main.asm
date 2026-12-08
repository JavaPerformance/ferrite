; =====================================================================
; Gauges and a status display on the Ferrite Game Kit, in assembly: the
; same program as the C and BASIC versions of this template, built the
; way Gauges (games/gauges) is. Each instrument is a task of the frame
; scheduler with its own rate, so no frame draws everything at once:
;   the dial's needle   every frame (only when it moved)
;   the bar gauge       every 2nd frame
;   the readout         every 5th frame
;   the clock           every 25th frame
; What they show, `speed`, rises and falls by itself; change how in
; update and save: live reload puts it into the running program.
;
; The Kit's routines are called directly. Each one's registers are in
; its ;@ contract line (kit/*.asm): `print_u8(A=value, B=col, C=row,
; E=colour)` takes the number in A, the column in B, and so on. The
; memory the Kit needs (STACK_TOP, its tables) is placed by the build
; from [kit] in ferrite-game.toml (build/kit.asm).
; =====================================================================

DIAL_X      equ 72              ; the dial's centre and radius (pixels)
DIAL_Y      equ 100
DIAL_R      equ 44
BAR_COL     equ 16              ; the bar gauge: 16 cells from column 16, row 9
BAR_ROW     equ 9

; (INK_WHITE, PAPER_BLUE, BRIGHT and the other colours are kit/screen.asm's)

        org $8000
start:  di
        ld sp,STACK_TOP
        call kit_init           ; the machine, interrupts, the frame counter
        call mx_init            ; the maths tables (sines)
        call gx_init            ; the pixel tables
        ld a,INK_WHITE
        call cls
        ld hl,labels            ; the words, in one string (1, col, row: move)
        ld bc,9*256+0           ; B = column 9, C = row 0
        ld e,BRIGHT+INK_YELLOW
        call print_str
        xor a                   ; OR: the dial's rim and centre
        call gx_set_mode
        ld hl,DIAL_X*256+DIAL_Y ; a point is H = x, L = y
        ld a,DIAL_R
        call gx_circle
        ld hl,DIAL_X*256+DIAL_Y
        ld a,3
        call gx_circle
        ld a,1                  ; XOR: the needle comes off by drawing it again
        call gx_set_mode
        ld a,1                  ; 50 updates a second
        call fr_init
        call fr_tasks_init
        ld hl,dial_task         ; HL = the task, E = its period, C = its phase
        ld e,1
        ld c,0
        call fr_task_add
        ld hl,bar_task
        ld e,2
        ld c,1
        call fr_task_add
        ld hl,readout_task
        ld e,5
        ld c,3
        call fr_task_add
        ld hl,clock_task
        ld e,25
        ld c,2
        call fr_task_add

main:   ld a,4                  ; wait for the frame (4 at most if late)
        call fr_update          ; A = the frames since the last update
        call fr_tasks           ; run what is due
        ld hl,(ticks)
        inc hl
        ld (ticks),hl
        jr main

; What the gauges show: here a swing up and down (the Kit's sine).
; A = the frames since the last update.
update: ld hl,phase
        add a,(hl)
        ld (hl),a
        call mx_sin             ; A = sine, -127..127
        add a,128
        ld (speed),a
        ret

; Every frame: the needle, XORed off and on again when it moved. Its end
; goes from the lower left (speed 0) round to the lower right (255),
; three quarters of a turn (an angle of 256 is a whole turn).
dial_task:
        call update
        ld a,(speed)            ; angle = 160 - speed * 3 / 4
        ld l,a
        ld h,0
        ld e,l
        ld d,h
        add hl,hl
        add hl,de               ; HL = speed * 3
        srl h
        rr l
        srl h
        rr l                    ; L = speed * 3 / 4
        ld a,160
        sub l
        ld (angle),a
        call mx_cos             ; x = DIAL_X + cos * (R - 6) / 128
        ld e,DIAL_R-6
        call mx_mul8s           ; HL = the signed product
        add hl,hl               ; H = HL / 128
        ld a,DIAL_X
        add a,h
        ld (new_x),a
        ld a,(angle)            ; y = DIAL_Y - sin * (R - 6) / 128
        call mx_sin
        ld e,DIAL_R-6
        call mx_mul8s
        add hl,hl
        ld a,DIAL_Y
        sub h
        ld (new_y),a
        ld hl,(needle)          ; the end as drawn: L = y, H = x
        ld de,(new_y)           ; E = new y, D = new x
        or a
        sbc hl,de
        ret z                   ; it did not move
        ld hl,DIAL_X*256+DIAL_Y
        ld de,(needle)
        call gx_line            ; off
        ld hl,DIAL_X*256+DIAL_Y
        ld de,(new_y)
        ld (needle),de
        jp gx_line              ; on

; Every 2nd frame: the bar, one cell for each 16, green, yellow, red.
bar_task:
        ld a,(speed)
        rra
        rra
        rra
        rra
        and 15                  ; A = cells
        ld hl,bar_drawn
        cp (hl)
        ret z                   ; as drawn
        ld (hl),a
        ld d,a                  ; D = the width of the lit part
        ld b,PAPER_GREEN+BRIGHT
        cp 10
        jr c,.lit
        ld b,PAPER_YELLOW+BRIGHT
        cp 13
        jr c,.lit
        ld b,PAPER_RED+BRIGHT
.lit:   or a
        jr z,.rest              ; no cells lit
        ld a,b
        ld bc,BAR_COL*256+BAR_ROW
        ld e,2                  ; two rows high
        call fill_attr
.rest:  ld a,(bar_drawn)        ; the rest, blue
        cp 16
        ret nc
        ld b,a
        ld a,16
        sub b
        ld d,a                  ; D = 16 - cells
        ld a,BAR_COL
        add a,b
        ld b,a                  ; B = BAR_COL + cells
        ld c,BAR_ROW
        ld e,2
        ld a,PAPER_BLUE
        jp fill_attr

; Every 5th frame: the number.
readout_task:
        ld a,(speed)
        ld bc,(BAR_COL+6)*256+BAR_ROW+3
        ld e,BRIGHT+INK_WHITE
        jp print_u8

; Every 25th frame: the clock, minutes and seconds. A = elapsed frames
; (1 when on time): 25 frames each.
clock_task:
        ld b,a
        ld hl,frames_in
.add:   ld a,(hl)               ; frames_in += 25 for each
        add a,25
        cp 50
        jr c,.keep
        sub 50                  ; a second
        push af
        ld a,(secs)
        inc a
        cp 60
        jr c,.s
        ld a,(mins)             ; a minute
        inc a
        ld (mins),a
        xor a
.s:     ld (secs),a
        pop af
.keep:  ld (hl),a
        djnz .add
        ld a,(mins)
        ld bc,(BAR_COL+5)*256+BAR_ROW+8
        ld e,INK_CYAN
        call print_u8
        ld a,(secs)
        ld bc,(BAR_COL+9)*256+BAR_ROW+8
        ld e,INK_CYAN
        jp print_u8

; The words: 1, column, row moves the print position; 0 ends.
labels: db "GAUGES AND HUD"
        db 1,BAR_COL,BAR_ROW-2,"SPEED"
        db 1,BAR_COL,BAR_ROW+3,"NOW"
        db 1,BAR_COL,BAR_ROW+8,"TIME    :",0

; ---- variables ----------------------------------------------------------
speed:      db 0                ; what the gauges show, 0-255
phase:      db 0                ; where speed is in its swing
angle:      db 0                ; the needle's angle (dial_task)
needle:     db DIAL_Y,DIAL_X    ; the needle's end as drawn: y, x
new_y:      db 0                ; ... and where it goes now: y, x
new_x:      db 0
bar_drawn:  db 255              ; the bar's cells as drawn
frames_in:  db 0                ; frames into this second
secs:       db 0                ; the clock
mins:       db 0
ticks:      dw 0                ; main loop iterations (the tests read it)

; ---- the Kit ------------------------------------------------------------
        include "kit/core.asm"
        include "kit/screen.asm"
        include "kit/util.asm"
        include "kit/maths.asm"
        include "kit/pixel.asm"
        include "kit/frame.asm"
        include "kit/sched.asm"
code_end:
        assert code_end <= FR_TASK_TAB  ; below the Kit's tables (build/kit.asm)

        org GLYPHS                      ; the font
        include "gen/glyphs.asm"

        end start
