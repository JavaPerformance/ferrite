; Tideway: the front end (Kit 5: games/kit/front.asm and what it uses),
; code that runs between games or once an update outside the game's own
; frame, placed where the game's main block does not reach:
;   * contended RAM after the Kit's blocks (COLD up to the game's code
;     at $7600): the title, menus, hi-scores, scenes, replay, controls;
;   * bank 0 at $C000-$DAFF (the 128K's second screen is bank 7's):
;     saving (only from the front end's pages, where bank 0 is paged),
;     its buffers, and the recording of the last game.
; On the 48K (no bank 0: the same addresses in main RAM) the road's
; shadow (road_shadow $C0) takes $C800-$D7FF and $D900-$DABF, so saving
; sits below $C800 and the 48K's recording is a short one at $D800.
; The first hi-scores (tideway_best) are here; main.c has the front
; end's record (a C initialiser) and calls fe_run.
;@ var tideway_best:hs_entry[] readonly
;@ const REC_BUF
;@ const REC_SIZE
;@ const REC48
;@ const REC48_SIZE

COLD        equ $65C0           ; after the Kit's blocks (asserted below)
SCN_FADE    equ $7500           ; scene.asm's fade table (a page), last

SAV_BUF     equ $C000           ; save.asm's blocks (256, 256, 294 bytes)
SAV_SEC     equ $C100
SAV_CODE    equ $C200           ; save.asm
SAV_SYS     equ $C6C0
REC_BUF     equ $C800           ; 128K: the recording, up to the mirror region
REC_SIZE    equ MIRROR_START-REC_BUF
REC48       equ $D800           ; 48K: the shadow's unused colour rows 0-7
REC48_SIZE  equ 256
MX_SIN      equ 0               ; no sines (mx_trig = 0): defining the name
                                ; drops maths.asm's 768-byte reserve, which
                                ; the [kit] setting alone does not

        org COLD
        include "../kit/input2.asm"
        include "../kit/replay.asm"
        include "../kit/hiscore.asm"
        include "../kit/scene.asm"
        include "../kit/ui.asm"
        include "../kit/front.asm"

tideway_best:                   ; BCD scores, initials
        db $00,$30,$00,"EBB"
        db $00,$24,$00,"NIP"
        db $00,$18,$00,"SET"
        db $00,$12,$00,"RIP"
        db $00,$06,$00,"SLK"
        assert HS_N = 5 && HS_BYTES = 3 && HS_NAME = 3

; The 128K's sound (README.md "Sound"): tw_isr, on the Kit's ISR hook,
; writes the AY every frame and glides the notes between the targets
; main.c sets once an update. main.c never writes the AY itself.
;   A: the van's engine: the envelope as the waveform (a sawtooth, shape
;      8; the tone and noise off), its period the revs (R11).
;   B: the nearest other car's engine (a tone), its volume the distance
;      and its period doppler shifted; the swamping's noise takes it.
;   C: the effects by priority (the swamping 4, the post box's chime 3,
;      a bump 2), then the screech (the tyres: a wobbling high tone and
;      noise; off the road: gravel, noise), its volume how hard.
; The glides: a target word each (8.8; B's period 12.4). At an update
; (tw_new) each steps 3/16 of the way a frame for 5 frames (constant for
; a steady climb: the update's change in 5 equal steps).
;@ var tw_live:u8
;@ var tw_new:u8
;@ var tw_eng:u8
;@ var tw_sk:u8
;@ var tw_te:u16
;@ var tw_tb:u16
;@ var tw_tv:u16
;@ var tw_ts:u16
SCR_TP      equ 60              ; the squeal's tone period (1.5-1.8 kHz)

; tw_snd_init: the 128K: tw_isr on the ISR hook (before fr_init, which
; chains it after fr_isr).
;@ tw_snd_init()
;@   clobbers AF HL
;@   cost 50
tw_snd_init:
        ld hl,tw_isr            ; the address first, then the JP
        ld (isr_hook+1),hl
        ld a,$C3
        ld (isr_hook),a
        ret

; tw_fx: start effect HL (10 bytes: priority, frames, volume 4.4, its
; fall a frame 4.4, C's tone period (word), its sweep a frame (signed),
; the noise period, the mixer's B and C bits, 1 = B's noise too) unless
; one of a higher priority is sounding.
;@ tw_fx(HL=effect:ptr)
;@   clobbers AF BC DE HL
;@   cost 60..300
tw_fx:
        ld a,(fx_t)
        or a
        jr z,.go
        ld a,(fx_rec)
        cp (hl)
        jr z,.go
        ret nc                  ; (a higher one sounds)
.go:    xor a
        ld (fx_t),a             ; (tw_isr leaves it while it is copied)
        ld de,fx_rec
        ld bc,10
        ldir
        ld a,(fx_rec+1)
        ld (fx_t),a
        ret

; tw_isr: the ISR hook (after fr_isr), the 128K only: about 1.3 kT.
;@ tw_isr()
;@   internal
;@   clobbers all
;@   stack 4
tw_isr:
        ld hl,tw_live           ; C = live: main.c's updates keep it up;
        ld a,(hl)               ; 0 (game over, the pilot, a pause, the
        or a                    ; front end): the engine, the car and the
        jr z,.l0                ; screech quiet
        dec (hl)
.l0:    ld c,a
        ld a,(tw_new)
        or a
        jr z,.gl
        xor a
        ld (tw_new),a
        ld a,5
        ld (tw_gk),a
        ld hl,tw_ce
        call .step
        ld hl,tw_cb
        call .step
        ld hl,tw_cv
        call .step
        ld hl,tw_cs
        call .step
.gl:    ld hl,tw_gk
        ld a,(hl)
        or a
        jr z,.held
        dec (hl)
        ld hl,(tw_ce)
        ld de,(tw_se)
        add hl,de
        ld (tw_ce),hl
        ld hl,(tw_cb)
        ld de,(tw_sb)
        add hl,de
        ld (tw_cb),hl
        ld hl,(tw_cv)
        ld de,(tw_sv)
        add hl,de
        ld (tw_cv),hl
        ld hl,(tw_cs)
        ld de,(tw_ss)
        add hl,de
        ld (tw_cs),hl
.held:  ; A: the engine
        ld a,(tw_ce+1)
        ld (tw_ay+11),a
        ld a,c
        or a
        jr z,.a
        ld a,(tw_eng)
.a:     ld (tw_ay+8),a
        or a
        jr nz,.a1
        ld (tw_aon),a
        jr .b
.a1:    ld a,(tw_aon)           ; turned on: start the sawtooth at the
        or a                    ; target's note (no glide from the last)
        jr nz,.b
        inc a
        ld (tw_aon),a
        ld hl,(tw_te)
        ld (tw_ce),hl
        ld a,h
        ld (tw_ay+11),a
        ld l,0
        ld h,l
        ld (tw_se),hl
        push bc
        ld bc,$FFFD
        ld a,13
        out (c),a
        ld b,$BF
        ld a,8                  ; (shape 8: falls, repeating)
        out (c),a
        pop bc
.b:     ; B: the other car (while it is silent its note follows the
        ; target at once: no glide in from the last)
        ld a,(tw_cv+1)
        or a
        jr nz,.b1
        ld hl,(tw_tb)
        ld (tw_cb),hl
        ld l,a
        ld h,a
        ld (tw_sb),hl
.b1:
        ld hl,(tw_cb)
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l
        ld (tw_ay+2),hl
        ld a,c
        or a
        jr z,.b0
        ld a,(tw_cv+1)
.b0:    ld (tw_ay+9),a
        ld b,$09|$10            ; A off; B's tone (its noise off)
        ; C: an effect, or the screech
        ld a,(fx_t)
        or a
        jr z,.scr
        dec a
        ld (fx_t),a
        ld hl,fx_rec+3
        ld a,(fx_rec+2)         ; the volume falls
        sub (hl)
        jr nc,.v
        xor a
.v:     ld (fx_rec+2),a
        rrca
        rrca
        rrca
        rrca
        and 15
        ld (tw_ay+10),a
        ld e,a
        ld hl,(fx_rec+4)        ; the tone sweeps
        ld a,(fx_rec+6)
        push de
        ld e,a
        add a,a
        sbc a,a
        ld d,a
        add hl,de
        pop de
        ld (fx_rec+4),hl
        ld (tw_ay+4),hl
        ld a,(fx_rec+7)
        ld (tw_ay+6),a
        ld a,(fx_rec+9)         ; B's noise too: B its volume, not its tone
        or a
        ld a,(fx_rec+8)
        jr z,.mx
        ld b,a
        ld a,e
        ld (tw_ay+9),a
        ld a,b
        ld b,$09|$02
        jr .mx
.scr:   ld a,c
        or a
        jr z,.s0
        ld a,(tw_cs+1)
.s0:    ld (tw_ay+10),a
        or a
        ld a,$24                ; quiet: C's tone and noise off
        jr z,.mx
        ld a,(tw_sk)
        or a
        jr nz,.grav
        ld a,r                  ; the tyres: the squeal wobbles
        and 15
        add a,SCR_TP
        ld (tw_ay+4),a
        xor a
        ld (tw_ay+5),a
        inc a
        ld (tw_ay+6),a          ; the noise at its highest
        xor a                   ; C's tone and noise
        jr .mx
.grav:  ld a,14
        ld (tw_ay+6),a
        ld a,$04                ; gravel: C's noise only
.mx:    or b
        ld (tw_ay+7),a
        ; R2-R12 to the AY
        ld hl,tw_ay+2
        ld de,$020B             ; D the register, E the count
        ld c,$FD
.w:     ld b,$FF
        out (c),d
        ld b,$C0                ; (OUTI: B-1 = $BF, the data port)
        outi
        inc d
        dec e
        jr nz,.w
        ret

; .step: HL = a glide (cur, target, step): step = 3/16 (target - cur),
; rounded towards 0 (5 steps never pass the target).
.step:  ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        push hl
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        or a
        sbc hl,de               ; carry: the target is below
        push af
        call c,.neg             ; |target - cur|
        srl h
        rr l
        srl h
        rr l
        srl h
        rr l                    ; /8
        ld d,h
        ld e,l
        srl h
        rr l                    ; /16
        add hl,de
        pop af
        call c,.neg
        ex de,hl
        pop hl
        inc hl
        inc hl
        ld (hl),e
        inc hl
        ld (hl),d
        ret
.neg:   ld a,l
        cpl
        ld l,a
        ld a,h
        cpl
        ld h,a
        inc hl
        ret

; The state (RAM in this block, below $C000: the ISR sees it whatever
; bank is paged).
tw_live:    db 0
tw_new:     db 0
tw_eng:     db 0                ; 16: the engine sounds
tw_sk:      db 0                ; the screech: 0 the tyres, 1 gravel
tw_aon:     db 0
tw_gk:      db 0                ; frames of the glides left
tw_ce:      dw 0                ; the engine's envelope period (8.8)
tw_te:      dw 0
tw_se:      dw 0
tw_cb:      dw 0                ; the car's tone period (12.4)
tw_tb:      dw 0
tw_sb:      dw 0
tw_cv:      dw 0                ; its volume (8.8)
tw_tv:      dw 0
tw_sv:      dw 0
tw_cs:      dw 0                ; the screech's volume (8.8)
tw_ts:      dw 0
tw_ss:      dw 0
fx_t:       db 0                ; the effect's frames left
fx_rec:     ds 10               ; the effect (tw_fx's record, sounding)
tw_ay:      ds 14               ; R0-R13 (R2-R12 written each frame)

; tw_beep: the 48K's beeper: B half cycles, C x 16 T (and 31) apart: a
; blip at an event, inside the update (a few kT).
;@ tw_beep(B=n:u8, C=period:u8)
;@   clobbers AF B D
;@   cost 100..20000
tw_beep:
        xor a                   ; (the border is black)
.l:     xor $10
        out ($FE),a
        ld d,c
.w:     dec d
        jr nz,.w
        djnz .l
        ret
cold_end:
        assert cold_end <= SCN_FADE
        assert SCN_VARS+16 <= COLD && UI_VARS+32 <= COLD
        assert FE_VARS+24 <= COLD && REC_VARS+12 <= COLD && HS_VARS+2 <= COLD
        assert HS_TAB+HS_N*HS_SIZE <= COLD && IN2_VARS+4 <= COLD && SAV_VARS+64 <= COLD

        org SAV_CODE
        include "../kit/save.asm"
save_end:
        assert save_end <= SAV_SYS && SAV_SYS+294 <= REC_BUF
        assert REC_SIZE >= $1000
