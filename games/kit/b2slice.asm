; =====================================================================
; Ferrite Game Kit 2 - b2slice (b2_slice_): beep2's two-voice music in
; the time a moving 48K screen leaves free (the 48K sound rule:
; docs/kit2/BEEPER.md). The screen runs its own loop exactly as on the
; 128K; frame_sync's idle hook (the HALT's place) reads the song's ticks
; due, one a frame, and plays b2_'s voices until the frame's interrupt;
; the ISR hook turns the sound loops' jumps to their ends (at most 128 T
; later), so the next frame's work starts at once. The music gets only
; what the frame leaves: a frame with no idle time is silent, never late.
;
;       call snd_init           ; the Kit's sound (effects come first)
;       ld hl,b2_song           ; zx-music's to_beeper song (one tick a
;       call b2_slice_on        ; 48K frame: tick_seconds 69888/3500000)
;   loop:
;       call frame_sync         ; the music plays here
;       ... the screen's work ...
;       call b2_slice_off       ; the hooks as they were
;
; Moved from the Glimmerwood A/B variant (crates/ferrite-games/examples/
; beep_ab.rs, measured there: 1,203 of 1,203 firefly updates, as on the
; AY). A Kit sound effect (snd_period set) plays first, in the Kit's own
; idle loop.
;
;@ module b2slice uses core sound beep2
;@ reserve B2S_VARS 2 any
; =====================================================================

b2s_frame   equ B2S_VARS+0      ; frames (low) at the last tick read

; ---------------------------------------------------------------------
; b2_slice_on: HL = a b2_ song: set up (its first tick read, not
; played), then the hooks: the ISR's (b2_sl_isr, then the hook that was
; there) and frame_sync's idle hook (b2_sl_idle). Interrupts on after.
;@ b2_slice_on(HL=song:ptr<const u8>)
;@   clobbers AF BC DE HL alt
;@   stack 10+
;@   requires snd_init called, code in uncontended RAM
; b2_slice_off: the hooks as they were before b2_slice_on.
;@ b2_slice_off()
;@   clobbers A HL
;@   cost 120
; ---------------------------------------------------------------------
b2_slice_on:
        ld de,b2_sl_stop        ; b2_play stops at its first hook
        ld bc,0
        call b2_play
        ld hl,b2_wait
        dec (hl)
        ld a,(frames)
        ld (b2s_frame),a
        di
        ld hl,(isr_hook+1)      ; the hooks: ours, then the Kit's
        ld (b2_sl_isr.next+1),hl
        ld hl,(idle_hook+1)
        ld (b2_sl_idle.fx+1),hl
        ld hl,b2_sl_isr
        ld (isr_hook+1),hl
        ld hl,b2_sl_idle
        ld (idle_hook+1),hl
        ei
        jr b2_sl_go

b2_slice_off:
        di
        ld hl,(b2_sl_isr.next+1)
        ld (isr_hook+1),hl
        ld hl,(b2_sl_idle.fx+1)
        ld (idle_hook+1),hl
        ei
; b2_sl_go: the sound loops' own jumps (they run until the ISR's turn).
;@ b2_sl_go() -> A=quit:u8
;@   internal
;@   cost 70
b2_sl_go:
        ld a,(b2_sound.loop-(b2_sound.borb+9))&255
        ld (b2_sound.borb+8),a
        ld a,(b2_drums.noise-(b2_drums.sparse-1))&255
        ld (b2_drums.sparse-2),a
        ld a,(b2_drums.sparse-(b2_drums.kick-5))&255
        ld (b2_drums.kick-6),a
        ld a,$FD
        ld (b2_drums.kd+2),a
; b2_sl_stop: b2_play's hook in b2_slice_on: stop at once.
;@ b2_sl_stop() -> A=quit:u8
;@   internal
;@   cost 7
b2_sl_stop:
        ld a,1
        ret

; b2_sl_isr: the ISR hook: the sound loops end at their next jump (128 T
; at most); then the hook that was there (the Kit's sound).
;@ b2_sl_isr()
;@   internal
;@   stack 4
b2_sl_isr:
        ld a,2
        ld (b2_sound.borb+8),a
        ld a,(b2_drums.end-(b2_drums.sparse-1))&255
        ld (b2_drums.sparse-2),a
        ld a,(b2_drums.end-(b2_drums.kick-5))&255
        ld (b2_drums.kick-6),a
        ld a,(b2_drums.end-(b2_drums.kd+3))&255
        ld (b2_drums.kd+2),a
.next:  jp 0                    ; (patched)

; b2_sl_idle: frame_sync's idle hook (interrupts on): a Kit sound effect
; first (the Kit's idle loop plays it); else the ticks due, then the
; tick's drum and the voices until the interrupt. Keeps BC' DE' HL'.
;@ b2_sl_idle()
;@   internal
;@   clobbers AF BC DE HL
;@   stack 10
b2_sl_idle:
        ld a,(snd_period)
        or a
.fx:    jp nz,0                 ; (patched: the Kit's idle hook)
        call b2_sl_go           ; (an interrupt meanwhile: seen below)
        ld hl,frames
.due:   ld a,(last_frame)
        cp (hl)
        ret nz                  ; the interrupt came: the frame's work
        ld a,(hl)
        ld hl,b2s_frame
        cp (hl)
        jr z,.play
        inc (hl)                ; a tick due (one a frame)
        ld a,(b2_wait)
        or a
        call z,b2_event
        call b2_voices
        ld hl,b2_wait
        dec (hl)
        ld hl,frames
        jr .due
.play:  exx
        push bc
        push de
        push hl
        ld a,(b2_drum)
        or a
        call nz,b2_drums
        ld hl,$FFFF             ; until the interrupt
        call b2_sound
        pop hl
        pop de
        pop bc
        exx
        ret
