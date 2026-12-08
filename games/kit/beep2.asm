; =====================================================================
; Ferrite Game Kit 2 - beep2 (b2_): two-voice beeper music for the 48K.
; Title and menu music: the song plays while b2_play runs, taking all of
; the CPU, with interrupts off. Songs come from zx-music's AY-to-beeper
; converter (zx_music::beeper_music::to_beeper, then to_asm, to_c or
; to_basic; the studio's music tab plays them: "48K beeper"), so a 128K
; tune and its 48K version are one song. docs/kit2/BEEPER.md has more.
;
;       ld hl,song_title        ; zx-music export (any address)
;       ld de,title_hook        ; called once a tick (50 Hz); 0 = stop on
;       ld bc,400               ;   any key; BC = the hook's T-states
;       call b2_play            ; returns A = the hook's answer (0 = the
;                               ; song ended: it had no loop)
;       ...                     ; redraw something, then go on with
;       call b2_cont            ; the same DE and BC: carries on playing
;
; The sound: two pulse-wave voices (16-bit phase accumulators: steps of
; 0.42 Hz on the 48K), each with its own pulse width, the only
; volume a beeper has. The loop is 128 T with one OUT per voice every
; 64 T, so the voices are equally loud, and every OUT gap is a multiple
; of 8 T: on the 48K the ULA's I/O contention then delays no OUT after
; the first (pitches stay exact over the screen area). Tick = one AY frame
; (the song's tempo, set by the converter): voices take their next pulse
; width and pitch from their instrument (a decay, an arpeggio); events
; start notes and drums (a falling-pitch kick, a noise snare and hi-hat,
; a few milliseconds that interrupt the tones).
;
; Where it runs: the code must be in uncontended RAM ($8000-$FFFF on the
; 48K) or the screen's contention bends every pitch; the song data may be
; anywhere. On the 128K and +2A/+3 it plays 1.3% sharp and fast (a faster
; clock), and the 128K's 228-T line lets some OUTs be delayed: use the AY
; there.
;
; Interrupts: off while playing, on again when b2_play returns (as a Kit
; program runs them; IX and IY are kept for the ROM's IM 1). The Kit's
; `frames` stops meanwhile; b2_ticks counts the ticks played. Keys are read by the hook
; (IN works with interrupts off): b2_anykey is the hook used for DE = 0.
;
; The hook: a routine called once a tick (every 20 ms) before the tick's
; sound, with A free to answer: 0 = go on, anything else = stop (b2_play
; returns it). It may change every register and use the stack. While it
; runs the speaker is still, so keep it short: each 700 T is 1% of a
; tick's tone. Tell b2_play its T-states (BC) and the tempo stays exact;
; a hook that takes more or less than that moves the music by the
; difference. The voices' phases stand still between two ticks' loops,
; so the converter raises the pitches by that time: convert for the
; hook's T-states too (BeeperOptions::hook_t, 36 by default: b2_anykey)
; or the music is flat or sharp by about 2.5 cents per 100 T off. A hook
; that needs longer work stops the music, does it and calls b2_cont.
;
; The 48K sound rule (docs/kit2/BEEPER.md): music only ever uses time
; that animation and gameplay leave free. b2_play takes the CPU, so it is
; for screens that stand still. A screen that moves on the 128K plays b2_
; in frame_sync's idle time instead, until the frame's interrupt (the
; Glimmerwood animated variant does it; b2_slice is proposed).
;
;@ callback b2_hook_fn() -> A=done:u8
;@   clobbers all
;
; Costs (48K, uncontended code; every path is constant-time): B2_TICK_T
; between two ticks' loops (the hook's T-states on top), an event's own
; (B2_EVENT_T, + B2_EV_NOTE per note or instrument byte, B2_EV_BYTE per
; drum or ticks byte, B2_EV_START per voice started) and a drum's
; (B2_KICK_T, B2_SNARE_T, B2_HAT_T). All are taken from the tick's
; loops, so they cost tone, not tempo: the tempo is exact (to 8 T on a
; tick whose loops fall below 513).
;
; Song format (zx-music writes it; offsets are from the song's start, so
; a song can be anywhere):
;     +0 "B2", +2 flags (bit 0: loop), +3 tick fraction (1/256 loop),
;     +4 loops per tick (word, 128 T each), +6 pitch table (word offset:
;     a 16-bit phase step per note index), +8 instrument table (word
;     offset: per instrument the word offset of its envelope), +10
;     events (word offset), +12 where the loop goes on (word offset).
; An instrument's envelope is one step a tick: pulse width (0-127),
; note offset (-128..127) and where the next step is (a signed byte,
; from itself: 1 for the next, back for the loop; every envelope loops,
; -2 holds the last step). Instrument 0 is silent.
; An event is a flags byte and the bytes it announces, in this order:
;     bit 0 voice A note (pitch index), bit 1 voice A instrument, bit 2
;     voice B note, bit 3 voice B instrument, bit 4 drum (1 kick, 2
;     snare, 3 hat), bit 5 ticks to the next event (1-255; else as
;     before). A note or an instrument restarts the voice's envelope.
;     $80 ends the events (loop, or b2_play returns 0).
;
;@ module beep2
;@ const B2_LOOP_T 128
;@ const B2_TICK_T 921
;@ const B2_EVENT_T 526
;@ const B2_EV_NOTE 29
;@ const B2_EV_BYTE 21
;@ const B2_EV_START 157
;@ const B2_KICK_T 10579
;@ const B2_SNARE_T 9551
;@ const B2_HAT_T 2831
;@ const B2_KICK 1
;@ const B2_SNARE 2
;@ const B2_HAT 3
;@ var b2_border:u8
;@ var b2_ticks:u16 readonly
;@ var b2_events:u16 readonly
; =====================================================================
B2_LOOP_T   equ 128             ; T-states of one sound loop
B2_TICK_T   equ 921               ; T between a tick's loops and the next's
B2_EVENT_T  equ 526               ; an event with no fields
B2_EV_NOTE  equ 29              ; + each note or instrument byte
B2_EV_BYTE  equ 21              ; + a drum or ticks byte
B2_EV_START equ 157               ; + each voice started
B2_KICK_T   equ 10579               ; the drums (tones stop meanwhile)
B2_SNARE_T  equ 9551
B2_HAT_T    equ 2831
B2_KICK     equ 1
B2_SNARE    equ 2
B2_HAT      equ 3

; ---------------------------------------------------------------------
; b2_play: play the song at HL from its start. DE = the hook (0 =
; b2_anykey: any key stops), BC = the hook's T-states (keeps the tempo;
; at most 30000). Returns A = what stopped it: the hook's answer, or 0
; at the song's end (a song without a loop). Interrupts on (EI) when it
; returns, whatever they were.
;@ b2_play(HL=song:ptr<const u8>, DE=hook:fn<b2_hook_fn>, BC=hook_t:u16) -> A=why:u8
;@   clobbers F BC DE HL alt
;@   stack 8+
;@   requires code in uncontended RAM, hook_t <= 30000
; ---------------------------------------------------------------------
b2_play:
        ld (b2_song),hl
        push de
        ld de,6                 ; the header's offsets (+6..+13) made
        add hl,de               ; absolute: b2_pitch, b2_instp, b2_evp,
        ld de,b2_pitch          ; b2_loopp
        ld a,4
.abs:   push af
        ld a,(hl)
        inc hl
        push hl
        ld h,(hl)
        ld l,a
        push de
        ld de,(b2_song)
        add hl,de
        pop de
        ex de,hl
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ex de,hl
        pop hl
        inc hl
        pop af
        dec a
        jr nz,.abs
        ld hl,(b2_pitch)        ; into the voices' code
        ld (b2_voices.pta+1),hl
        ld (b2_voices.ptb+1),hl
        ld hl,(b2_evp)          ; the events from their start
        ld (b2_ptr),hl
        ld hl,(b2_instp)        ; both voices: instrument 0 (silent)
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld hl,(b2_song)
        add hl,de
        ld (b2_va_env),hl
        ld (b2_vb_env),hl
        ld hl,0
        ld (b2_acc_a),hl
        ld (b2_acc_b),hl
        ld (b2_ticks),hl
        ld (b2_events),hl
        ld (b2_evl),hl
        xor a
        ld (b2_va_note),a
        ld (b2_vb_note),a
        ld (b2_va_inst),a
        ld (b2_vb_inst),a
        ld (b2_wait),a
        ld (b2_waitn),a
        ld (b2_frac),a
        ld (b2_drum),a
        ld hl,$ACE1
        ld (b2_lfsr),hl
        pop de
        ; and on: b2_cont

; ---------------------------------------------------------------------
; b2_cont: go on playing the song where b2_play (or b2_cont) stopped:
; the tick the hook stopped plays (without calling the hook again), then
; the rest. DE, BC and the result as b2_play. After the end of a song
; without a loop it returns 0 at once.
;@ b2_cont(DE=hook:fn<b2_hook_fn>, BC=hook_t:u16) -> A=why:u8
;@   clobbers F BC DE HL alt
;@   stack 8+
;@   requires b2_play called before, code in uncontended RAM, hook_t <= 30000
;@ patch b2_cont.hook -> b2_hook_fn
; ---------------------------------------------------------------------
b2_cont:
        push ix
        push iy
        di
        ld a,d
        or e
        jr nz,.h
        ld de,b2_anykey         ; (and its T-states)
        ld bc,36
.h:     ld (.hook+1),de
        ; T-states taken from every tick: the engine's and the hook's,
        ; in 1/256 loops (2 per T)
        ld hl,B2_TICK_T
        add hl,bc
        add hl,hl
        ex de,hl
        ld hl,(b2_song)
        ld bc,3
        add hl,bc
        ld a,(hl)               ; tick fraction
        sub e
        ld (b2_tickf),a
        inc hl
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a                  ; HL = loops a tick
        ld e,d
        ld d,0
        sbc hl,de               ; (with the borrow of the fraction)
        ld (b2_tickn),hl
        ld a,(b2_border)        ; the border colour, into the loop
        and 7
        ld (b2_sound.bora+1),a
        ld (b2_sound.borb+1),a
        ld a,(b2_wait)
        or a
        jr nz,.go               ; the hook stopped a tick: it plays now
.event: call b2_event           ; NC: an event; C: the end
        jr c,.done
.tick:  call b2_voices          ; this tick's pulse widths and pitches
        ld hl,(b2_ticks)
        inc hl
        ld (b2_ticks),hl
.hook:  call 0                  ; (the hook, patched) A = stop?
        or a
        jr nz,.stop
        ; loops this tick: the tick (and its fraction carried) less the
        ; event's work and drum on its first tick, all in 1/256 loops
.go:    ld a,(b2_frac)
        ld hl,b2_tickf
        add a,(hl)
        ld hl,(b2_tickn)
        ld bc,0
        adc hl,bc
        ld de,(b2_evl)
        sub e
        ld (b2_frac),a
        ld e,d
        ld d,b
        sbc hl,de
        ld (b2_evl),bc
        jr z,.one
        jp p,.n
.one:   ld hl,1                 ; never 0 or less
.n:     ld a,(b2_drum)
        or a
        call nz,b2_drums
        call b2_sound
        ld hl,b2_wait
        dec (hl)
        jr nz,.tick
        jr .event
.done:  xor a                   ; the end of a song without a loop
.stop:  ld (b2_why),a
        ld a,(b2_border)        ; speaker low
        and 7
        out ($FE),a
        pop iy
        pop ix
        ld a,(b2_why)
        ei
        ret

; ---------------------------------------------------------------------
; b2_anykey: the hook for DE = 0: A = the keys pressed on any half-row
; (bits 0-4; 0 = none).
;@ b2_anykey() -> A=keys:u8
;@   clobbers F
;@   cost 36
; ---------------------------------------------------------------------
b2_anykey:
        xor a
        in a,($FE)
        cpl
        and $1F
        ret

; ---------------------------------------------------------------------
; b2_event: read the next event: notes, instruments, drum, ticks, and
; its cost (b2_evl: the event's work and its drum, in 1/256 loops).
; Carry: the song ended (no loop). Internal.
;@ b2_event() -> C=ended:bool
;@   clobbers A BC DE HL
;@   stack 2
;@   internal
; ---------------------------------------------------------------------
b2_event:
        ld hl,(b2_ptr)
.again: ld a,(hl)
        inc hl
        cp $80
        jr c,.ev
        ld hl,(b2_song)         ; the end: loop?
        inc hl
        inc hl
        bit 0,(hl)
        scf
        ret z
        ld hl,(b2_loopp)
        jr .again
.ev:    ld (b2_evf),a           ; the flags (for the cost)
        ld c,a
        ld b,0                  ; B: voices to restart (bit 0 A, bit 1 B)
        rr c
        jr nc,.f1
        ld a,(hl)
        inc hl
        ld (b2_va_note),a
        set 0,b
.f1:    rr c
        jr nc,.f2
        ld a,(hl)
        inc hl
        ld (b2_va_inst),a
        set 0,b
.f2:    rr c
        jr nc,.f3
        ld a,(hl)
        inc hl
        ld (b2_vb_note),a
        set 1,b
.f3:    rr c
        jr nc,.f4
        ld a,(hl)
        inc hl
        ld (b2_vb_inst),a
        set 1,b
.f4:    rr c
        jr nc,.f5
        ld a,(hl)
        inc hl
        ld (b2_drum),a
.f5:    rr c
        jr nc,.f6
        ld a,(hl)
        inc hl
        ld (b2_waitn),a
.f6:    ld (b2_ptr),hl
        ld a,(b2_waitn)
        ld (b2_wait),a
        ld hl,(b2_events)
        inc hl
        ld (b2_events),hl
        bit 0,b
        jr z,.nb
        ld hl,b2_va_note
        call b2_start
        ld (b2_va_env),hl
.nb:    bit 1,b
        jr z,.cost
        ld hl,b2_vb_note
        call b2_start
        ld (b2_vb_env),hl
.cost:  ld a,(b2_evf)           ; the event's cost by its flags
        add a,a
        ld l,a
        ld h,0
        ld de,b2_evcost
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld a,(b2_drum)          ; and its drum's (0: none)
        add a,a
        ld l,a
        ld h,0
        ld bc,b2_drumcost
        add hl,bc
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        add hl,de
        ld (b2_evl),hl
        or a                    ; NC: an event
        ret

; b2_start: HL -> a voice's note, instrument: HL = the instrument's
; envelope. Internal.
;@ b2_start(HL=voice:ptr<u8>) -> HL=envelope:ptr<const u8>
;@   clobbers AF DE
;@   cost 119
;@   internal
b2_start:
        inc hl
        ld a,(hl)               ; the instrument
        ld hl,(b2_instp)
        ld e,a
        ld d,0
        add hl,de
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld hl,(b2_song)
        add hl,de
        ret

; ---------------------------------------------------------------------
; b2_voices: a tick of both voices' envelopes: pulse widths and phase
; steps, into the loop's code. Internal.
;@ b2_voices()
;@   clobbers AF C DE HL
;@   cost 420
;@   internal
; ---------------------------------------------------------------------
b2_voices:
        ld hl,(b2_va_env)
        ld a,(hl)               ; width
        ld (b2_sound.dutya+1),a
        inc hl
        ld a,(b2_va_note)
        add a,(hl)              ; + note offset
        ld c,a
        inc hl
        ld a,(hl)               ; the next step, from here (signed)
        ld e,a
        rla
        sbc a,a
        ld d,a
        add hl,de
        ld (b2_va_env),hl
        ld l,c                  ; the pitch's phase step
        ld h,0
        add hl,hl
.pta:   ld de,0                 ; (patched: the pitch table)
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ld (b2_sound.ia+1),hl
        ld hl,(b2_vb_env)       ; voice B the same
        ld a,(hl)
        ld (b2_sound.wb+1),a
        inc hl
        ld a,(b2_vb_note)
        add a,(hl)
        ld c,a
        inc hl
        ld a,(hl)
        ld e,a
        rla
        sbc a,a
        ld d,a
        add hl,de
        ld (b2_vb_env),hl
        ld l,c
        ld h,0
        add hl,hl
.ptb:   ld de,0                 ; (patched: the pitch table)
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ld (b2_sound.ib+1),hl
        ret

; ---------------------------------------------------------------------
; b2_sound: HL = loops (1-65535) of both voices; a wrap is each pass of
; 256 loops after the first (8 T: the DJNZ). Internal.
;@ b2_sound(HL=loops:u16)
;@   clobbers AF BC DE HL BC' DE' HL'
;@   cost 128 per loop + 8 per wrap + 157
;@   internal
; ---------------------------------------------------------------------
b2_sound:
        ld c,l                  ; first pass: L loops (0 = 256)
        ld a,l                  ; then the rest in passes of 256: B =
        add a,$FF               ; H + 1 if L > 0 (carry), else H
        ld a,h
        adc a,0
        ld b,a
        exx
        ld hl,(b2_acc_b)
.ib:    ld de,0                 ; (patched: voice B's phase step)
.wb:    ld b,0                  ; (patched: voice B's width)
        ld c,$10
        exx
        ld hl,(b2_acc_a)
.ia:    ld de,0                 ; (patched: voice A's phase step)
; The loop: 128 T, OUT A and OUT B 64 T apart (and 72 once per 256).
.loop:
        nop                     ; 4
        ld a,h                  ; 4   voice A: high while H < width
.dutya:
        cp 0                    ; 7   (patched: voice A's width)
        sbc a,a                 ; 4
        and $10                 ; 7
.bora:
        or 0                    ; 7   (patched: the border)
        out ($FE),a             ; 11  OUT A
        add hl,de               ; 11
        exx                     ; 4
        add hl,de               ; 11  voice B
        ld a,h                  ; 4
        cp b                    ; 4   B' = voice B's width
        sbc a,a                 ; 4
        and c                   ; 4   C' = $10
.borb:
        or 0                    ; 7   (patched: the border)
        nop                     ; 4
        out ($FE),a             ; 11  OUT B
        exx                     ; 4
        dec c                   ; 4
        jr nz,.loop           ; 12
        djnz .loop            ; 13 (once per 256 loops: 8 T more)
        ld (b2_acc_a),hl
        exx
        ld (b2_acc_b),hl
        exx
        ret

; ---------------------------------------------------------------------
; b2_drums: A = drum (B2_KICK, B2_SNARE, B2_HAT): play it. Each takes a
; fixed time (the event took it from the tick's loops). Keeps HL.
; Internal.
;@ b2_drums(A=drum:u8)
;@   clobbers AF BC DE
;@   cost 2824..10572
;@   stack 2
;@   internal
; ---------------------------------------------------------------------
b2_drums:
        push hl
        ld e,a
        xor a
        ld (b2_drum),a
        ld a,(b2_border)
        and 7
        ld d,a                  ; D = the border (speaker low)
        dec e
        jr z,.kick
        ld hl,(b2_lfsr)
        dec e
        ld b,40                 ; hat: 40 dense samples
        ld c,1                  ; and 1 sparse
        jr nz,.noise
        ld b,70                 ; snare: 70 dense, 70 sparse
        ld c,70
.noise: add hl,hl               ; 11  the LFSR (x^16+x^5+x^3+x^2+1)
        sbc a,a                 ; 4
        and $2D                 ; 7
        xor l                   ; 4
        ld l,a                  ; 4
        and $10                 ; 7
        or d                    ; 4
        out ($FE),a             ; 11
        djnz .noise             ; 13  (65 T a sample)
        ld b,c
.sparse:
        add hl,hl               ; 11  the same, high only when two
        sbc a,a                 ; 4   bits are: quieter
        and $2D                 ; 7
        xor l                   ; 4
        ld l,a                  ; 4
        and h                   ; 4
        and $10                 ; 7
        or d                    ; 4
        out ($FE),a             ; 11
        djnz .sparse            ; 13  (69 T a sample)
        ld (b2_lfsr),hl
        jr .end
.kick:  ld b,4                  ; four half periods, each longer:
        ld c,100                ; 100, 140, 180, 220 x 16 T
        ld a,d
.k:     xor $10
        out ($FE),a             ; 11
        ld e,c                  ; 4
.kd:    dec e                   ; 4
        jr nz,.kd               ; 12 (16 T a step)
        ld e,a                  ; 4
        ld a,c                  ; 4
        add a,40                ; 7
        ld c,a                  ; 4
        ld a,e                  ; 4
        djnz .k                 ; 13
        ld a,d
        out ($FE),a             ; speaker low again
.end:   pop hl
        ret

; An event's cost by its flags (b2_event), and the drums', in 1/256
; loops (2 per T).
b2_evcost:
        dw 2*B2_EVENT_T         ; flags 0, then 1-63
        rept 63,k
        dw 2*(B2_EVENT_T+B2_EV_NOTE*(((k+1)&1)+(((k+1)>>1)&1)+(((k+1)>>2)&1)+(((k+1)>>3)&1))+B2_EV_BYTE*((((k+1)>>4)&1)+(((k+1)>>5)&1))+B2_EV_START*((((k+1)&3)!=0)+(((k+1)&12)!=0)))
        endr
b2_drumcost:
        dw 0,2*B2_KICK_T,2*B2_SNARE_T,2*B2_HAT_T

; ---- variables (in the module: b2_ is self-contained) ----------------
b2_border:  db 0                ; border colour while playing (0-7)
b2_ticks:   dw 0                ; ticks played (from b2_play)
b2_events:  dw 0                ; events read (from b2_play)
b2_song:    dw 0
b2_pitch:   dw 0                ; absolute: pitch table, instruments,
b2_instp:   dw 0                ; events, loop (b2_play's order)
b2_evp:     dw 0
b2_loopp:   dw 0
b2_ptr:     dw 0                ; the next event
b2_evf:     db 0                ; its flags
b2_wait:    db 0                ; ticks left in this event
b2_waitn:   db 0                ; ticks of an event
b2_tickn:   dw 0                ; loops a tick (less the engine and hook)
b2_tickf:   db 0                ; and the fraction
b2_frac:    db 0
b2_evl:     dw 0                ; 1/256 loops the event's first tick loses
b2_drum:    db 0
b2_lfsr:    dw 0
b2_why:     db 0
b2_va_note: db 0                ; voice A: note index, instrument, the
b2_va_inst: db 0                ; envelope's next step, phase
b2_va_env:  dw 0
b2_acc_a:   dw 0
b2_vb_note: db 0                ; voice B the same
b2_vb_inst: db 0
b2_vb_env:  dw 0
b2_acc_b:   dw 0
