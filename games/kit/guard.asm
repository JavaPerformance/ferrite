; =====================================================================
; Ferrite Game Kit - guard (tg_): is the CPU faster than a Spectrum's?
; Beam-racing code (multi.asm's mc_ band, scroll.asm's SCL_CHASE, any
; raster trick) counts T-states from the interrupt, so it only works at
; 3.5 MHz. Accelerator boards, clones with a turbo switch and emulators
; at 2x, 4x... run the same code faster while the frame stays 50 Hz:
; tg_check notices and the trick falls back (a plain picture).
;
;       call tg_check           ; one frame; again if the speed may change
;       or a
;       jr nz,.plain            ; A = 1: faster than 3.5 MHz
;
; How: spins of 35 T are counted from one interrupt to the next. A
; Spectrum makes 1,997 (48K), 2,026 (128K, +3) or 2,048 (Pentagon); more
; than TG_TURBO (2,400: 1.2x) is a turbo CPU. At 7 MHz it is about
; 4,000, at 14 MHz about 8,000. The count is in tg_spins.
;
; Issue 2 keyboards: bit 6 of port $FE (EAR) reads differently on the
; early 48K boards. Every keyboard read in the Kit keeps bits 0-4 only
; (and #, `and $1F`, or one key's bit), so a key never shows on either
; issue; tests/peripherals.rs checks every IN of port $FE in games/kit and runs
; the Kit's key reads on an Issue 2 machine (docs/HARDWARE.md).
;
;@ module guard uses core
;@ config TG_TURBO 2400
;@ reserve TG_VARS 4 any
; =====================================================================

;@ var tg_turbo:u8
;@ var tg_spins:u16
tg_turbo    equ TG_VARS+0       ; 1: a turbo CPU (tg_check)
tg_spins    equ TG_VARS+1       ; word: spins of 35 T in the last frame

; ---------------------------------------------------------------------
; tg_check: A = 1 if the CPU runs faster than 1.2 x 3.5 MHz (also in
; tg_turbo), else 0; tg_spins = the spins of 35 T counted between two
; interrupts. Takes one to two frames.
;@ tg_check() -> A=turbo:u8
;@   clobbers F C HL
;@   stack 0
;@   requires interrupts on, kit_init called
; ---------------------------------------------------------------------
tg_check:
        halt
        ld a,(frames)
        ld c,a
        ld hl,0
.s:     inc hl                  ; 6
        ld a,(frames)           ; 13
        cp c                    ; 4
        jr z,.s                 ; 12 (35 T a spin)
        ld (tg_spins),hl
        ld a,h
        cp TG_TURBO/256
        jr nz,.c
        ld a,l
        cp TG_TURBO&255
.c:     ld a,0
        jr c,.n
        inc a
.n:     ld (tg_turbo),a
        ret
