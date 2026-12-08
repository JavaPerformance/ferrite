; =====================================================================
; Ferrite Tricks Gallery (K9): one page per Kit 2 trick add-on, keys 1-7.
;   1 multicolour band (multi.asm, mc_): 8x2 colours racing the beam
;   2 two-voice beeper music (beep2 + b2slice): in the frame's idle time
;   3 AY envelope bass: the AY's hardware envelope as a buzzing bass
;   4 Kempston mouse (mouse.asm, ms_): a pointer, buttons, clamping
;   5 ULAplus palette (ulaplus.asm, up_): 32 of its 64 colours
;   6 TurboSound (tsound.asm, ts_): six voices on two AYs
;   7 digital drums (drums.asm, dr_): Specdrum / Covox / AY / beeper
; Each page says what it found and what it fell back to. The music
; (zx-music's demo song, the six-voice tune below), the drums
; (synthesised, ferrite_games::tricks) and the art are our own.
; Build: ferrite_games::tricks::project() (tests/tricks.rs).
; =====================================================================

KIT_VARS    equ $5B00
MIRROR_BUF  equ $5E00
MIRROR_START equ $DB00
FR_VARS     equ $B000
TG_VARS     equ $B010
MC_VARS     equ $B020
UP_VARS     equ $B040           ; 68
MS_VARS     equ $B090
TS_VARS     equ $B0A0           ; 96
DR_VARS     equ $B100
B2S_VARS    equ $B104
VARS        equ $B110
MC_BUF      equ $B200           ; 192
IM2_PAGE    equ $BE
STACK_TOP   equ $BE00

MC_ROW      equ 1               ; the band: rows 1-3, columns 8-23
MC_ROWS     equ 3
MC_COL      equ 8
MC_ENTRY    equ 220
MC_AIM      equ 62
TG_TURBO    equ 2400
MS_XMAX     equ 248
MS_YMAX     equ 184

page        equ VARS+0          ; the page shown (0-6)
want        equ VARS+1          ; the page asked for (keys, tests)
model       equ VARS+2          ; fr_detect
chips       equ VARS+3          ; ts_init: AY chips
dac         equ VARS+4          ; the drums' DAC (DR_SPECDRUM, DR_COVOX, 0)
mcon        equ VARS+5          ; mc_on's answer
tick        equ VARS+6          ; frames on this page
step        equ VARS+7          ; the page's sequence step
upon        equ VARS+8          ; up_load's answer
spin        equ VARS+9          ; the busy bar's column (page 2)

        org $8000
start:  di
        ld sp,STACK_TOP
        call kit_init
        call snd_init
        call fr_detect
        ld (model),a
        call ts_init
        ld (chips),a
        call ms_detect
        call up_detect
        xor a
        ld (page),a
        ld (want),a
        call enter
main:   call frame_sync
        ld hl,tick
        inc (hl)
        call frame
        call keys
        ld a,(want)
        ld hl,page
        cp (hl)
        jr z,main
        push af
        call leave
        pop af
        ld (page),a
        call enter
        jr main

; keys 1-7 ask for a page
keys:   ld a,$F7
        in a,($FE)
        cpl
        and $1F                 ; 1-5
        ld b,0
        jr nz,.bit
        ld a,$EF
        in a,($FE)
        cpl
        and $18                 ; 7 (bit 3), 6 (bit 4)
        ret z
        ld b,5
        bit 4,a
        jr nz,.got
        inc b
        jr .got
.bit:   rrca
        jr c,.got
        inc b
        jr .bit
.got:   ld a,b
        ld (want),a
        ret

; ---------------------------------------------------------------------
; the pages: enter, a frame, leave
enter:  call cls
        xor a
        ld (tick),a
        ld (step),a
        ld hl,menu              ; the page list, the current one bright
        ld de,$50E0             ; row 23
        call print
        ld a,(page)
        add a,a
        add a,a                 ; 4 columns a page
        add a,$E0
        ld l,a
        ld h,$5A
        ld b,3
.hi:    ld (hl),$70             ; yellow paper, black ink
        inc l
        djnz .hi
        ld a,(page)
        ld hl,enters
        jp jump
frame:  ld a,(page)
        ld hl,frames_t
        jp jump
leave:  ld a,(page)
        ld hl,leaves
; jump to the A-th routine of table HL
jump:   add a,a
        ld e,a
        ld d,0
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        jp (hl)

enters:   dw e_band, e_beep, e_bass, e_mouse, e_pal, e_ts, e_drum
frames_t: dw f_none, f_beep, f_bass, f_mouse, f_none, f_none, f_drum
leaves:   dw l_band, l_beep, l_bass, f_none, l_pal, l_ts, f_none
f_none: ret

; 1: the multicolour band
e_band: ld hl,t_title           ; the title's letters in the band
        ld de,$4028             ; row 1, column 8
        call print
        ld hl,t_title2
        ld de,$4048
        call print
        ld hl,t_title3
        ld de,$4068
        call print
        ld hl,band
        call mc_load
        ld hl,t_band
        call heading
        ld a,(model)
        call mc_on
        ld (mcon),a
        ld hl,t_racing
        or a
        jr nz,.s
        ld hl,t_plain
.s:     jp status
l_band: jp mc_off

; 2: b2_ in idle time; a bar runs along row 12 to show the screen moves
e_beep: ld hl,t_beep
        call heading
        ld hl,t_beepon
        call status
        ld hl,b2song
        jp b2_slice_on
f_beep: ld a,(spin)
        inc a
        and 31
        ld (spin),a
        ld hl,$5980             ; row 12
        ld b,32
.c:     ld (hl),$00
        inc l
        djnz .c
        add a,$80
        ld l,a
        ld (hl),$68             ; a bright cyan cell
        ret
l_beep: jp b2_slice_off

; 3: AY envelope bass: R13 = saw ($08) on channel B at a note's rate
e_bass: ld hl,t_bass
        call heading
        ld a,(have_ay)
        or a
        ld hl,t_noay
        jr z,.s
        ld hl,t_bassay
.s:     jp status
f_bass: ld a,(have_ay)
        or a
        ret z
        ld a,(tick)
        and 15
        ret nz                  ; a note every 16 frames
        ld a,(step)
        inc a
        and 7
        ld (step),a
        add a,a
        ld l,a
        ld h,0
        ld de,bassline
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld bc,$FFFD
        ld a,11
        out (c),a
        ld b,$BF
        out (c),e               ; envelope period
        ld b,$FF
        ld a,12
        out (c),a
        ld b,$BF
        out (c),d
        ld b,$FF
        ld a,7
        out (c),a
        ld b,$BF
        ld a,$3F                ; tones and noise off: the envelope alone
        out (c),a
        ld b,$FF
        ld a,9
        out (c),a
        ld b,$BF
        ld a,$10                ; channel B: the envelope
        out (c),a
        ld b,$FF
        ld a,13
        out (c),a
        ld b,$BF
        ld a,$08                ; saw, repeating (restarts it)
        out (c),a
        ret
l_bass: ld a,(have_ay)
        or a
        ret z
        di
        call ay_silence
        ei
        ret
; envelope periods: 1,773,400 / (256 f) for A1 A1 C2 D2 E2 E2 G1 G1
bassline: dw 126,126,106,94,84,84,141,141

; 4: the mouse pointer (or keys Q A O P without a mouse)
e_mouse:
        ld hl,t_mouse
        call heading
        ld a,(ms_have)
        or a
        ld hl,t_nomouse
        jr z,.s
        ld hl,t_mouseon
.s:     call status
        ld a,128
        ld (ms_x),a
        ld a,96
        ld (ms_y),a
        jp ms_draw
f_mouse:
        ld a,(ms_have)
        or a
        jp nz,ms_update
        call ms_erase           ; no mouse: Q A O P move it
        ld a,$FB
        in a,($FE)
        rra
        ld hl,ms_y
        jr c,.nq
        dec (hl)
        dec (hl)
.nq:    ld a,$FD
        in a,($FE)
        rra
        jr c,.na
        inc (hl)
        inc (hl)
.na:    ld a,$DF
        in a,($FE)
        ld hl,ms_x
        rra
        jr c,.np
        inc (hl)
        inc (hl)
.np:    rra
        jr c,.no
        dec (hl)
        dec (hl)
.no:    jp ms_draw

; 5: the ULAplus palette: two colour sets (BRIGHT 0 and 1) of 8 inks and
; 8 papers as 32 cells; the standard colours without ULAplus
e_pal:  ld hl,t_pal
        call heading
        ld hl,$5900             ; rows 8-11: set 0 (BRIGHT 0)
        ld c,0
        call palset
        ld hl,$5A00             ; rows 16-19: set 1 (BRIGHT 1)
        ld c,$40
        call palset
        ld hl,palette
        call up_load
        ld (upon),a
        or a
        ld hl,t_palon
        jr nz,.s
        ld hl,t_paloff
.s:     jp status
l_pal:  jp up_off
; 128 cells from HL: paper = column / 4, ink 0, C = BRIGHT
palset: ld b,128
.c:     ld a,l
        and $1C
        add a,a
        or c
        ld (hl),a
        inc hl
        djnz .c
        ret

; 6: TurboSound: six voices, or three, or the beeper's lead
e_ts:   ld hl,t_ts
        call heading
        ld a,(chips)
        ld hl,t_ts2
        cp 2
        jr z,.s
        ld hl,t_ts1
        dec a
        jr z,.s
        ld hl,t_ts0
        ld a,1
        ld (mus_beep),a         ; a bare 48K: the beeper plays voice A
        xor a
        ld (mus_lead),a
.s:     call status
        ld hl,song6
        jp ts_play
l_ts:   jp ts_stop

; 7: digital drums: kick, hat, snare, hat, a hit every 25 frames
e_drum: ld hl,t_drum
        call heading
        ld a,(have_ay)
        ld e,a
        ld a,(dac)
        call dr_pick
        ld hl,t_dbeep
        or a
        jr z,.s
        ld hl,t_day
        dec a
        jr z,.s
        ld hl,t_dspec
        dec a
        jr z,.s
        ld hl,t_dcov
.s:     jp status
f_drum: ld a,(tick)
        cp 25
        ret c
        xor a
        ld (tick),a
        ld a,(step)
        inc a
        ld (step),a
        and 3
        ld hl,dr_kick
        jr z,.p
        ld hl,dr_snare
        cp 2
        jr z,.p
        ld hl,dr_hat
.p:     jp dr_play

; ---------------------------------------------------------------------
; text: the ROM's font
heading:
        ld de,$4080             ; row 4
        jr print
status: ld de,$48A0             ; row 13
; print: HL = text (0 ends, 13 = next row), DE = the screen cell
print:  push de
.ch:    ld a,(hl)
        inc hl
        or a
        jr z,.end
        cp 13
        jr z,.nl
        push hl
        push de
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        ld bc,$3C00             ; $3D00 - 32 x 8
        add hl,bc
        ld b,8
.ln:    ld a,(hl)
        ld (de),a
        inc hl
        inc d
        djnz .ln
        pop de
        pop hl
        inc e
        jr .ch
.nl:    pop de
        ld a,e
        add a,32
        ld e,a
        jr nc,.nr
        ld a,d
        add a,8
        ld d,a
.nr:    push de
        jr .ch
.end:   pop de
        ret

; cls: bitmap 0, attributes white on black
cls:    ld hl,$4000
        ld de,$4001
        ld bc,6143
        ld (hl),0
        ldir
        ld hl,$5800
        ld de,$5801
        ld bc,767
        ld (hl),$47
        ldir
        ret

menu:     db "1MC 2B2 3BS 4MS 5UP 6TS 7DR",0
t_title:  db "  FERRITE KIT   ",0
t_title2: db "TRICKS  GALLERY ",0
t_title3: db "  8X2 COLOURS   ",0
t_band:   db 13,"1 MULTICOLOUR BAND (MC_)",0     ; (13: row 5, clear of the band)
t_racing: db "8X2 ATTRIBUTES, BEAM-RACED:",13,"16 COLUMNS, 4 COLOURS A CELL",0
t_plain:  db "FALLBACK: TURBO CPU OR AN",13,"UNKNOWN MODEL - PLAIN 8X8",13,"COLOURS (THE FIRST SLOT)",0
t_beep:   db "2 BEEPER MUSIC (B2_SLICE)",0
t_beepon: db "TWO VOICES ON THE BEEPER IN",13,"THE FRAME'S IDLE TIME: THE",13,"BAR KEEPS MOVING",0
t_bass:   db "3 AY ENVELOPE BASS",0
t_bassay: db "AY FOUND: A SAW ENVELOPE AT",13,"AUDIO RATE ON CHANNEL B",0
t_noay:   db "NO AY: NO ENVELOPE BASS",13,"(SEE PAGE 2: THE BEEPER)",0
t_mouse:  db "4 KEMPSTON MOUSE (MS_)",0
t_mouseon: db "MOUSE FOUND: MOVE IT",0
t_nomouse: db "NO MOUSE: Q A O P MOVE",13,"THE POINTER",0
t_pal:    db "5 ULAPLUS PALETTE (UP_)",0
t_palon:  db "ULAPLUS FOUND: 32 OF ITS",13,"64 COLOURS",0
t_paloff: db "NO ULAPLUS: THE STANDARD",13,"COLOURS (SAME ATTRIBUTES)",0
t_ts:     db "6 TURBOSOUND (TS_)",0
t_ts2:    db "TWO AYS: SIX VOICES",0
t_ts1:    db "ONE AY: VOICES A-C (3)",0
t_ts0:    db "NO AY: THE BEEPER PLAYS",13,"VOICE A",0
t_drum:   db "7 DIGITAL DRUMS (DR_)",0
t_dspec:  db "SPECDRUM: 8-BIT SAMPLES",0
t_dcov:   db "COVOX: 8-BIT SAMPLES",0
t_day:    db "NO DAC CHOSEN: AY VOLUME",13,"SAMPLES ON CHANNEL C",0
t_dbeep:  db "NO DAC, NO AY: A BEEPER",13,"CLICK (1-BIT SAMPLES)",0

; the ULAplus palette (G3 R3 B2): set 0 inks 0-7, papers 0-7 (a sunset
; ramp), set 1 inks, papers (a sea ramp); sets 2-3 as 0-1
palette:
        rept 2
        db $00,$03,$1C,$1F,$E0,$E3,$FC,$FF
        db $04,$08,$0C,$2D,$51,$75,$99,$BD
        db $00,$03,$1C,$1F,$E0,$E3,$FC,$FF
        db $01,$02,$23,$47,$6B,$8F,$B3,$D7
        endr

; ---------------------------------------------------------------------
; the six-voice tune (the Kit's format): A melody, B bass, C chords;
; D counter-melody, E a held pad, F high bells
MUS_INSTR:
        db 1,0                  ; 0: lead
        dw env_lead,arp_none
        db 0,0
        db 1,0                  ; 1: bass
        dw env_bass,arp_none
        db 0,0
        db 1,0                  ; 2: chords (arpeggio)
        dw env_soft,arp_maj
        db 0,0
        db 1,0                  ; 3: pad
        dw env_pad,arp_none
        db 0,0
        db 1,0                  ; 4: bells
        dw env_bell,arp_none
        db 0,0
env_lead: db 13,14,13,12,11,11,10,$FF
env_bass: db 15,14,12,11,10,$FF
env_soft: db 9,9,8,8,7,$FF
env_pad:  db 4,6,8,9,9,$FF
env_bell: db 12,9,7,5,4,3,2,1,0,$FF
arp_none: db $40,$FF
arp_maj:  db $40,$44,$47,$80+0

song6:  dw vA,vB,vC,vD,vE,vF
vA:     db $C0,$8B              ; 12 frames a note
        db 48,52,55,52,53,57,55,52
        db 48,52,55,60,57,53,55,$61
        db $F2
        dw vA
vB:     db $C1,$8B
        db 12,12,19,19,17,17,19,19
        db 12,12,19,19,17,17,19,19
        db $F2
        dw vB
vC:     db $C2,$97              ; 24 frames
        db 36,36,41,43
        db 36,36,41,43
        db $F2
        dw vC
vD:     db $C0,$97
        db 64,62,65,67,64,62,60,62
        db $F2
        dw vD
vE:     db $C3,$BF              ; 64 frames
        db 24,29,24,31
        db $F2
        dw vE
vF:     db $C4,$85              ; 6 frames
        db 74,$60,79,$60,74,$60,83,$60
        db $F2
        dw vF

        include "gen/notes.asm"
        include "gen/b2song.asm"
        include "gen/band.asm"
        include "gen/drums.asm"

        include "../kit/core.asm"
        include "../kit/frame.asm"
        include "../kit/sound.asm"
        include "../kit/ay48.asm"
        include "../kit/beep2.asm"
        include "../kit/guard.asm"
        include "../kit/multi.asm"
        include "../kit/ulaplus.asm"
        include "../kit/mouse.asm"
        include "../kit/tsound.asm"
        include "../kit/drums.asm"
        include "../kit/b2slice.asm"
code_end:
        assert code_end <= $B000
