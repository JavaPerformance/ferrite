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

; tw_ays: B (register, value) pairs from HL to the AY (the 128K's
; sound: main.c writes the engine's note once an update and starts the
; effects on the AY's envelope).
;@ tw_ays(HL=pairs:ptr, B=n:u8)
;@   clobbers AF BC DE HL
;@   cost 70..600
tw_ays:
        ld d,b
.l:     ld a,(hl)
        inc hl
        ld e,(hl)
        inc hl
        ld bc,$FFFD
        out (c),a
        ld b,$BF
        out (c),e
        dec d
        jr nz,.l
        ret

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
