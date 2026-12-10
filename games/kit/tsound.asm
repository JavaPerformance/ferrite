; =====================================================================
; Ferrite Game Kit - tsound (ts_): Kit sound on every AY there is.
; * have_ay: an AY on a 48K (snd_ay48) plays the Kit's AY music, as the
;   128K does (the base Kit's snd_isr asks `machine` and stays as it was).
; * TurboSound: a second AY gives the song's voices D-F; with one AY the
;   song plays its first three voices (A-C), the fallback.
; * The note table per AY clock: a 48K's add-on AY and the Pentagon's
;   run at 1.75 MHz, the 128K/+2/+3's at 1.7734 MHz; with TS_NOTES175
;   (a second table, assets.rs `note_tables_asm_for`) ts_init copies the
;   1.75 MHz periods over MUS_NOTES, so the music is in tune (a 1.7734
;   table plays 22.9 cents flat there).
;
;       call snd_init           ; the Kit's sound first
;       call fr_detect          ; the model (for the AY's clock)
;       call ts_init            ; A = AY chips: 0, 1 or 2 (TurboSound)
;       ld hl,song6
;       call ts_play            ; voices A-C on the first AY, D-F on the
;                               ; second (if there is one)
;
; A six-voice song is the Kit's format with six streams:
;       DW stream A, B, C, D, E, F
; (the same bytes, instruments MUS_INSTR and notes as mus_play's). A
; three-voice song for mus_play is a six-voice song's first 6 bytes.
; Without an AY, the Kit's beeper lead plays voice A's line on a 48K
; (mus_beep, as before).
;
; The ISR: ts_isr replaces snd_isr in the ISR hook (ts_init puts it
; there): the Kit's music and effects; on a 48K with an AY the AY is
; written as on a 128K (effects stay on the beeper there); then voices
; D-F on the second AY (about 1,700 T more a frame).
;
;@ module tsound uses core sound ay48
;@ reserve TS_VARS 96 fast
; =====================================================================

;@ var have_ay:u8 readonly
;@ var ts_chips:u8 readonly
have_ay     equ TS_VARS+0       ; 1: an AY to play (a 128K, or a 48K with one)
ts_chips    equ TS_VARS+1       ; AY chips: 0, 1, 2 (TurboSound)
ts_on       equ TS_VARS+2       ; 1: voices D-F playing
ts_regs     equ TS_VARS+4       ; the second AY's registers 0-13
ts_ch       equ TS_VARS+20      ; voices D-F: 3 x MUS_CH (72) bytes

; ---------------------------------------------------------------------
; ts_init: A = the model (fr_detect: 0 48K, 1 128K/+2, 2 +2A/+3, 3
; Pentagon). Sets have_ay (a 128K, or snd_ay48 on a 48K), then looks for
; TurboSound's second AY; puts ts_isr in the ISR hook in snd_isr's
; place; on a 1.75 MHz AY copies TS_NOTES175 over MUS_NOTES (if the game
; has one). A = the chips (0, 1 or 2), also in ts_chips.
;@ ts_init(A=model:u8) -> A=chips:u8
;@   clobbers F BC DE HL
;@   stack 8
;@   requires snd_init called, interrupts on
; ---------------------------------------------------------------------
ts_init:
        ld e,a
        di
        ld a,(machine)
        or a
        ld a,1
        jr nz,.ay
        push de
        call snd_ay48
        pop de
.ay:    ld (have_ay),a
        ld (ts_chips),a
        or a
        jr z,.hook
        xor a
        ld (mus_beep),a         ; the AY plays the music, not the beeper
        call .two
        IFDEF TS_NOTES175
        ld a,e                  ; 48K (an add-on AY) or Pentagon: 1.75 MHz
        or a
        jr z,.t
        cp 3
        jr nz,.hook
.t:     ld hl,TS_NOTES175
        ld de,MUS_NOTES
        ld bc,192
        ldir
        ENDIF
.hook:  xor a
        ld (ts_on),a
        ld hl,ts_isr
        ld (isr_hook+1),hl
        ld a,$C3
        ld (isr_hook),a
        ei
        ld a,(ts_chips)
        ret
; A second AY? Chip 0's R0 = $A5; select chip 1 ($FE), R0 = $5A; select
; chip 0 ($FF): R0 still $A5 only if the $5A went to another chip.
.two:   ld bc,$FFFD
        ld a,$FF
        out (c),a               ; chip 0 (TurboSound; else R15 selected)
        xor a
        out (c),a               ; R0
        ld b,$BF
        ld a,$A5
        out (c),a
        ld b,$FF
        ld a,$FE
        out (c),a               ; chip 1
        xor a
        out (c),a
        ld b,$BF
        ld a,$5A
        out (c),a
        ld b,$FF
        ld a,$FF
        out (c),a               ; chip 0
        xor a
        out (c),a
        in a,(c)
        cp $A5
        ret nz                  ; one chip
        ld a,2
        ld (ts_chips),a
        ld a,$FE                ; chip 1's R0 back to 0, chip 0 selected
        out (c),a
        xor a
        out (c),a
        ld b,$BF
        out (c),a
        ld b,$FF
        ld a,$FF
        out (c),a
        ret

; ---------------------------------------------------------------------
; ts_play: HL = a six-voice song: A-C start on the Kit's player
; (mus_play), D-F on the second AY when there is one.
;@ ts_play(HL=song:ptr)
;@   clobbers AF B DE HL IX
;@   stack 8
;@   ei
; ts_stop: all six voices stop (both AYs muted).
;@ ts_stop()
;@   clobbers AF BC DE HL
;@   stack 4
; ---------------------------------------------------------------------
ts_play:
        push hl
        call mus_play
        pop hl
        ld a,(ts_chips)
        cp 2
        ret nz                  ; one AY or none: voices A-C only
        ld de,6
        add hl,de
        di
        ld ix,ts_ch
        ld b,3
.ch:    ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld (ix+C_PTR),e
        ld (ix+C_PTR+1),d
        ld (ix+C_WAIT),1
        ld (ix+C_LEN),1
        ld (ix+C_ON),1
        ld (ix+C_VOL),0
        ld (ix+C_NOTE),24
        push hl
        ld hl,mus_silent
        ld (ix+C_INS),l
        ld (ix+C_INS+1),h
        call mus_start_ins
        ld hl,MUS_INSTR
        ld (ix+C_SEL),l
        ld (ix+C_SEL+1),h
        pop hl
        ld de,MUS_CH
        add ix,de
        djnz .ch
        ld a,1
        ld (ts_on),a
        ei
        ret

ts_stop:
        xor a
        ld (ts_on),a
        call mus_stop
        ld a,(have_ay)
        or a
        ret z
        ld a,(machine)          ; (mus_stop mutes a 128K's AY itself)
        or a
        jr nz,.two
        di
        call ay_silence
        ei
.two:   ld a,(ts_chips)
        cp 2
        ret nz
        di
        ld hl,ts_regs
        ld b,14
.c:     ld (hl),0
        inc hl
        djnz .c
        ld a,$3F
        ld (ts_regs+7),a
        call ts_out
        ei
        ret

; ---------------------------------------------------------------------
; ts_isr: the ISR hook (in snd_isr's place): as snd_isr, with have_ay in
; place of `machine` (a 48K with an AY plays the AY); then voices D-F on
; the second AY.
;@ ts_isr()
;@   internal
;@   clobbers all
;@   stack 10+
; ---------------------------------------------------------------------
ts_isr:
        ld a,(have_ay)
        or a
        jp z,snd_isr            ; no AY: the Kit's own (the beeper)
        ld a,(mus_xhook)
        cp $C3
        jp z,snd_isr            ; an external player: the Kit's own
        call mus_frame
        call sfx_frame
        call ay_out
        ld a,(ts_on)
        or a
        ret z
        ld ix,ts_ch
        call mus_chan
        ld ix,ts_ch+MUS_CH
        call mus_chan
        ld ix,ts_ch+2*MUS_CH
        call mus_chan
        ld hl,(ts_ch+C_PER)
        ld (ts_regs+0),hl
        ld hl,(ts_ch+MUS_CH+C_PER)
        ld (ts_regs+2),hl
        ld hl,(ts_ch+2*MUS_CH+C_PER)
        ld (ts_regs+4),hl
        ld a,(ts_ch+C_VOL)
        ld (ts_regs+8),a
        ld a,(ts_ch+MUS_CH+C_VOL)
        ld (ts_regs+9),a
        ld a,(ts_ch+2*MUS_CH+C_VOL)
        ld (ts_regs+10),a
        ld a,(ts_ch+2*MUS_CH+C_NOISE)
        ld (ts_regs+6),a
        ld c,$3F                ; mixer: bit set = off
        ld a,(ts_ch+C_MIX)
        ld b,%00001001
        call .mix
        ld a,(ts_ch+MUS_CH+C_MIX)
        ld b,%00010010
        call .mix
        ld a,(ts_ch+2*MUS_CH+C_MIX)
        ld b,%00100100
        call .mix
        ld a,c
        ld (ts_regs+7),a
        jp ts_out
.mix:   rrca
        jr nc,.nt
        ld e,a
        ld a,b
        and 7
        cpl
        and c
        ld c,a
        ld a,e
.nt:    rrca
        ret nc
        ld a,b
        and $38
        cpl
        and c
        ld c,a
        ret

; ts_out: ts_regs 0-12 to the second AY (chip 1 selected meanwhile).
;@ ts_out()
;@   internal
;@   clobbers AF BC E HL
;@   cost 900..1000
ts_out:
        ld bc,$FFFD
        ld a,$FE
        out (c),a               ; chip 1
        ld hl,ts_regs
        ld e,0
.r:     ld b,$FF                ; 7
        out (c),e               ; 12
        ld b,$BF                ; 7
        ld a,(hl)               ; 7
        out (c),a               ; 12
        inc hl                  ; 6
        inc e                   ; 4
        ld a,e                  ; 4
        cp 13                   ; 7
        jr nz,.r                ; 12 (78 T a register)
        ld b,$FF
        ld a,$FF
        out (c),a               ; chip 0 again
        ret
