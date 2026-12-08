; =====================================================================
; Ferrite Game Kit 2 - drums (dr_): digital drum samples on a Specdrum
; (port $DF) or a Covox (port $FB), else as AY volume samples (channel
; C's volume written at the sample rate), else as a beeper click (the
; sample cut to one bit).
;
;       ld a,DR_SPECDRUM        ; the player's choice (no read-back exists:
;       ld e,1                  ; the menu asks); E = have_ay
;       call dr_pick            ; A = the device used (the fallback chain)
;       ld hl,kick
;       call dr_play            ; the CPU plays it (about 0.1-0.3 s)
;
; A sample: DW n, then n bytes, unsigned 8 bit (128 = silence), one per
; DR_RATE loop (448 T: 7.8 kHz on a 48K). zx-music or a Rust generator
; makes them (ferrite_games::tricks, the gallery's own drums).
;
; dr_play takes the CPU while the drum sounds, interrupts on (the ISR
; makes a gap of its own length once a frame): the 48K sound rule says
; a drum is for a title, a jingle or a pause, never inside a frame's
; work. On the AY path channel C is borrowed (tone and noise off) and
; given back.
;
;@ module drums
;@ const DR_BEEP 0
;@ const DR_AY 1
;@ const DR_SPECDRUM 2
;@ const DR_COVOX 3
;@ const DR_RATE 448
;@ reserve DR_VARS 2 any
; =====================================================================

;@ var dr_dev:u8 readonly
dr_dev      equ DR_VARS+0
DR_BEEP     equ 0
DR_AY       equ 1
DR_SPECDRUM equ 2
DR_COVOX    equ 3
DR_RATE     equ 448

; ---------------------------------------------------------------------
; dr_pick: A = the DAC the player chose (DR_SPECDRUM, DR_COVOX, or 0 for
; none), E = have_ay: the device dr_play uses (A, also dr_dev): the DAC,
; else the AY, else the beeper.
;@ dr_pick(A=dac:u8, E=ay:u8) -> A=dev:u8
;@   clobbers F
;@   cost 30..60
; ---------------------------------------------------------------------
dr_pick:
        cp DR_SPECDRUM
        jr z,.ok
        cp DR_COVOX
        jr z,.ok
        ld a,e
        or a
        jr z,.ok                ; A = 0: the beeper
        ld a,DR_AY
.ok:    ld (dr_dev),a
        ret

; ---------------------------------------------------------------------
; dr_play: HL = a sample (DW n, n bytes): played on dr_dev, DR_RATE T a
; sample (interrupts on; each interrupt adds its own time once).
;@ dr_play(HL=sample:ptr<const u8>)
;@   clobbers AF BC DE HL
;@   cost 448 per byte + 300
;@   stack 2
; ---------------------------------------------------------------------
dr_play:
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld a,d
        or e
        ret z
        ld a,(dr_dev)
        cp DR_SPECDRUM
        jr z,.dac
        cp DR_COVOX
        jr z,.dac
        cp DR_AY
        jr z,.ay
; the beeper: a click, the sample cut to one bit
.bp:    ld a,(hl)               ; 7
        rlca                    ; 4
        rlca                    ; 4
        rlca                    ; 4
        rlca                    ; 4
        rlca                    ; 4   bit 7 -> bit 4
        and $10                 ; 7
        out ($FE),a             ; 11
        inc hl                  ; 6
        dec de                  ; 6
        ld b,(DR_RATE-89)/13    ; 7
.bw:    djnz .bw
        ld a,d                  ; 4
        or e                    ; 4
        jr nz,.bp               ; 12
        xor a
        out ($FE),a
        ret
; Specdrum ($DF) or Covox ($FB): the byte as it is
.dac:   ld c,$DF
        cp DR_COVOX
        jr nz,.d
        ld c,$FB
.d:     ld a,(hl)               ; 7
        out (c),a               ; 12
        inc hl                  ; 6
        dec de                  ; 6
        ld b,(DR_RATE-55)/13    ; 7
.dw:    djnz .dw
        nop                     ; 4
        ld a,d                  ; 4
        or e                    ; 4
        jr nz,.d                ; 12
        ld a,128
        out (c),a               ; silence
        ret
; the AY: channel C's volume (R10) follows the sample's top 5 bits
; through dr_vol (linear to the AY's log steps); tone and noise C off
.ay:    push hl
        ld bc,$FFFD
        ld a,7
        out (c),a
        in a,(c)
        ld (.mix+1),a           ; the mixer, given back at the end
        or $24
        ld b,$BF
        out (c),a
        ld b,$FF
        ld a,10
        out (c),a               ; R10 selected
        ld b,$BF
        pop hl
.a:     ld a,(hl)               ; 7
        rrca                    ; 4
        rrca                    ; 4
        rrca                    ; 4
        nop                     ; 4   (the 448 T loop)
        and 31                  ; 7
        push hl                 ; 11
        ld hl,dr_vol            ; 10
        add a,l                 ; 4
        ld l,a                  ; 4
        adc a,h                 ; 4
        sub l                   ; 4
        ld h,a                  ; 4
        ld a,(hl)               ; 7
        ld b,$FF                ; 7
        ld l,10                 ; 7
        out (c),l               ; 12  R10 again (the ISR selects others)
        ld b,$BF                ; 7
        out (c),a               ; 12
        pop hl                  ; 10
        inc hl                  ; 6
        dec de                  ; 6
        push bc                 ; 11
        ld b,(DR_RATE-193)/13   ; 7
.aw:    djnz .aw
        pop bc                  ; 10
        ld a,d                  ; 4
        or e                    ; 4
        jr nz,.a                ; 12
        ld b,$FF
        ld a,10
        out (c),a
        ld b,$BF
        xor a
        out (c),a               ; R10 = 0
        ld b,$FF
        ld a,7
        out (c),a
        ld b,$BF
.mix:   ld a,0                  ; (patched: the mixer as it was)
        out (c),a
        ret

; Sample level (top 5 bits: 0 = the most negative, 16 = silence) to an
; AY volume: |level - 16| on the AY's 3 dB steps (15 + 2 log2(d / 16)),
; so the DAC's swing becomes the volume's (a one-sided, rectified wave:
; drums still read).
dr_vol: db 15,15,15,14,14,14,14,13,13,13,12,12,11,10,9,7
        db 0,7,9,10,11,12,12,13,13,13,14,14,14,14,15,15
