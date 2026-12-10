; =====================================================================
; Ferrite Game Kit - frame (fr_): the main loop's pace (50, 25 or
; 16.7 fps) with the elapsed frames for true-time physics, the double
; buffer's flip done by the interrupt, paging that returns the old bank,
; the spare time of each frame, and which Spectrum this is.
;
;       ld a,1                  ; 1 = every frame (50 fps), 2 = 25 fps...
;       call fr_init            ; after snd_init: chains its ISR hook
;   main:
;       ld a,4                  ; catch up at most 4 frames
;       call fr_update          ; A = frames since the last update (1..4)
;       ... move things A frames on ...
;       call fr_begin           ; wait for the last frame's flip, db_begin
;       ... draw ...
;       call db_end             ; the ISR shows it at the next interrupt
;       jr main
;
; Who runs when: the interrupt (50 Hz) only counts frames, plays sound
; and flips; everything else runs in the main loop at its rate (or in
; the task scheduler, sched.asm, at lower rates); the time left over is
; fr_spare. With fr_ the main program must not call db_flip or
; show_screen: the ISR flips (one writer of the screen bit, see
; core.asm, "Paging").
;
;@ module frame uses core
;@ reserve FR_VARS 16 fast
; =====================================================================

;@ var fr_rate:u8
;@ var fr_spare:u16
;@ var fr_model:u8
;@ var fr_updates:u16
;@ const FR_SPIN 35
fr_rate     equ FR_VARS+0       ; frames per main loop (1 = 50 fps)
fr_last     equ FR_VARS+1       ; frames (low) at the last fr_update
fr_spare    equ FR_VARS+2       ; word: spins of FR_SPIN T fr_update waited
                                ; ($FFFF: unknown, another idle hook ran)
fr_model    equ FR_VARS+4       ; fr_detect's answer
fr_next     equ FR_VARS+5       ; 3 bytes: the hook fr_isr passes on to
fr_el       equ FR_VARS+8       ; sched.asm: this update's elapsed frames
fr_due      equ FR_VARS+9       ; sched.asm: frames (low) of the next update
fr_wait     equ FR_VARS+10      ; word: fr_update's spins so far
fr_updates  equ FR_VARS+12      ; word: updates fr_update gave (wraps)
FR_SPIN     equ 35              ; T-states of one fr_update idle spin

; ---------------------------------------------------------------------
; fr_init: A = frames per main loop (1-3: 50, 25, 16.7 fps). Puts fr_isr
; in the ISR hook, passing on to the hook that was there (music: call
; fr_init after snd_init). Again: only the rate changes.
;@ fr_init(A=rate:u8)
;@   clobbers AF BC DE HL
;@   requires kit_init called, rate >= 1
; ---------------------------------------------------------------------
fr_init:
        ld (fr_rate),a
        ld a,(frames)
        ld (fr_last),a
        ld hl,(isr_hook+1)      ; already chained?
        ld de,fr_isr
        or a
        sbc hl,de
        ret z
        ld hl,isr_hook          ; the old hook, a JP or a RET
        ld de,fr_next
        ld bc,3
        ldir
        ld hl,fr_isr            ; JP fr_isr: the address first (one
        ld (isr_hook+1),hl      ; store, so a hook JP is never half
        ld a,$C3                ; written), then the opcode
        ld (isr_hook),a
        ret

; fr_isr: the ISR hook. A frame finished (db_end set flip_req): show it
; and draw into the other screen next. Then the hook that was there,
; copied into fr_next (a JP or a RET, like isr_hook):
;@ fr_next()
;@   internal
;@   clobbers all
;@   stack ?
;@ fr_isr()
;@   internal
;@   clobbers all
;@   stack 4+
fr_isr:
        ld a,(flip_req)
        or a
        jp z,fr_next
        xor a
        ld (flip_req),a
        ld a,(draw_buf)
        call show_screen
        ld a,(draw_buf)
        xor 1
        ld (draw_buf),a
        jp fr_next

; ---------------------------------------------------------------------
; fr_begin: start drawing a frame: wait until the ISR has shown the last
; one (at most a frame; never on a 48K), then db_begin.
;@ fr_begin()
;@   clobbers AF
;@   stack 2
;@   requires interrupts on
; ---------------------------------------------------------------------
fr_begin:
        ld a,(flip_req)
        or a
        jr nz,fr_begin
        jp db_begin

; ---------------------------------------------------------------------
; fr_update: A = the most frames to report. Waits until fr_rate frames
; have passed since the last update, then returns them (more if the
; loop was late: counted in `overruns`; capped at A). While it waits it
; counts spins of FR_SPIN T in fr_spare (0 when it did not wait), with
; the Kit's own idle hook; another idle hook (the beeper) is called
; instead and fr_spare is $FFFF.
;@ fr_update(A=max:u8) -> A=elapsed:u8
;@   clobbers F BC DE HL
;@   requires interrupts on, max >= 1
;@   stack 4+
; ---------------------------------------------------------------------
fr_update:
        ld e,a                  ; E = the cap
        ld hl,0
        ld (fr_wait),hl
.w:     ld a,(fr_last)
        ld d,a
        ld a,(frames)
        sub d                   ; frames since the last update
        ld hl,fr_rate
        cp (hl)
        jr nc,.go
        ld hl,(idle_hook+1)     ; the Kit's HALT? spin and count instead
        ld bc,idle_halt
        or a
        sbc hl,bc
        jr nz,.hook
        ld a,(fr_rate)
        add a,d
        ld c,a                  ; wait for frames = last + rate
.s:     inc hl                  ; (HL = 0)
        ld a,(frames)
        cp c
        jr nz,.s
        ld (fr_wait),hl
        jr .w
.hook:  push de
        call idle_hook
        pop de
        ld hl,$FFFF
        ld (fr_wait),hl
        jr .w
.go:    ld hl,(fr_updates)      ; one more update (telemetry)
        inc hl
        ld (fr_updates),hl
        ld b,a                  ; B = elapsed
        ld hl,(fr_wait)
        ld (fr_spare),hl
        ld hl,fr_rate
        ; Advance the clock by the full elapsed count. The cap below limits
        ; this physics update and drops excess time after a stall.
        add a,d
        ld (fr_last),a
        ld a,b
        cp (hl)                 ; more than the rate: late
        jr z,.cap
        ld hl,(overruns)
        inc hl
        ld (overruns),hl
.cap:   ld a,b
        cp e
        ret c
        ld a,e
        ret

; fr_stats: where the frame module's counters are, for tools (nothing in
; the game reads it): the studio's performance view finds it through the
; debug info (docs/studio/PERF.md) and reads the updates fr_update gave,
; the frames (interrupts), the overruns (late updates and frame_syncs),
; the rate and the last wait. With fr_update's entry and its .go (the
; wait is over) it times each update.
;@ struct fr_telemetry 11
;@   field version:u8 @0
;@   field updates:ptr<u16> @1
;@   field frames:ptr<u16> @3
;@   field overruns:ptr<u16> @5
;@   field rate:ptr<u8> @7
;@   field spare:ptr<u16> @9
;@ var fr_stats:fr_telemetry
fr_stats:
        db 1
        dw fr_updates, frames, overruns, fr_rate, fr_spare

; ---------------------------------------------------------------------
; fr_page: A = the RAM bank to page at $C000 (128K; a 48K keeps the
; number only), returns the bank that was there. page_c000's rule: no
; DI, the screen bit kept even if the ISR flips meanwhile.
;@ fr_page(A=bank:u8) -> A=previous:u8
;@   clobbers F BC
;@   cost 118..238
;@   stack 4
; ---------------------------------------------------------------------
fr_page:
        ld c,a
        ld a,(bank_port)
        and 7
        ld b,a
        ld a,c
        call page_c000
        ld a,b
        ret

; ---------------------------------------------------------------------
; fr_detect: A = which Spectrum (also in fr_model):
;   0 48K (or a 128K locked in 48K mode)  1 128K / +2  2 +2A / +3
;   3 Pentagon 128  4 Timex TC2048  5 16K
; RAM at $FFFF first (a 16K reads $FF there). No paging: port $FF in the
; top border (a 48K's floating bus reads $FF, the TC2048 its SCLD
; register, written 0: standard screen). Paging: the spins of a frame
; (the Pentagon's frame is 772 T longer, FR_PENT spins or more), then
; reading bank 4 against bank 0 during a frame (contended on the
; +2A/+3 only: FR_PLUS3 spins fewer or more). About 4 frames; the ISR
; hook is borrowed meanwhile (sound pauses). The counting loop reads
; nothing but $C000 and its own code (the interrupt ends it by writing
; into that code), so the counts do not depend on where KIT_VARS and
; FR_VARS are. On a 16K the code and stack are of course below $8000.
;@ fr_detect() -> A=model:u8
;@   clobbers F BC DE HL
;@   stack 10
;@   requires kit_init called, interrupts on, code and stack in $8000-$BFFF
; ---------------------------------------------------------------------
FR_PENT     equ 1970            ; spins per frame: 128K 1959, Pentagon 1980
FR_PLUS3    equ 32              ; bank 4 slower by this many: +2A/+3 (64)

fr_detect:
        ld hl,$FFFF             ; RAM there? (first: kit_init's paging
        ld a,(hl)               ; test takes a 16K, $FF everywhere above
        ld b,a                  ; $7FFF, for a 128K)
        cpl
        ld (hl),a
        cp (hl)
        ld (hl),b
        ld a,5
        jr nz,.done             ; nothing stored: a 16K
        ld a,(machine)
        or a
        jr nz,.paged
        halt                    ; the top border
        xor a
        out ($FF),a             ; Timex: standard screen, interrupts on
        in a,($FF)
        inc a
        ld a,0
        jr z,.done              ; $FF: the floating bus of a 48K
        ld a,4                  ; the SCLD: a TC2048
        jr .done
.paged: ld a,(bank_port)
        push af
        xor a
        call .count             ; bank 0
.c0:    push hl
        ld de,FR_PENT
        or a
        sbc hl,de
        ld a,3
        jr nc,.pent
        ld a,4
        call .count             ; bank 4
.c4:    ex de,hl
        pop hl
        push hl
        or a
        sbc hl,de               ; bank 0's spins - bank 4's
        ld de,FR_PLUS3
        or a
        sbc hl,de
        ld a,1
        bit 7,h
        jr nz,.pent             ; (signed: noise can make it negative)
        inc a                   ; bank 4 contended: +2A / +3
.pent:  pop hl
        ld b,a
        pop af
        call page_c000          ; the bank as it was
        ld a,b
.done:  ld (fr_model),a
        ret

; .count: HL = spins (36 T each) from one interrupt to the next, reading
; $C000 with bank A paged there. The ISR hook is borrowed: no hook for
; the HALT's interrupt, then .stop for the next one, which writes 1 into
; the loop's own LD A,0: the loop reads nothing else, so its timing does
; not depend on where the Kit's variables are (only the code must be in
; $8000-$BFFF). The hook is put back as it was.
.count: call page_c000
        ld hl,(isr_hook+1)
        push hl
        ld a,(isr_hook)
        push af
        ld a,$C9
        ld (isr_hook),a         ; RET: the HALT's interrupt runs no hook
        halt
        xor a
        ld (.f+1),a
        ld hl,.stop
        ld (isr_hook+1),hl
        ld a,$C3
        ld (isr_hook),a         ; JP .stop for the next interrupt
        ld bc,$C000
        ld hl,0
.cl:    inc hl                  ; 6
        ld a,(bc)               ; 7: bank A's contention, if any
.f:     ld a,0                  ; 7: .stop makes it 1
        or a                    ; 4
        jr z,.cl                ; 12
        pop af
        ld (isr_hook),a
        pop bc
        ld (isr_hook+1),bc
        ret
; (the borrowed ISR hook: the count is over)
.stop:  ld a,1
        ld (.f+1),a
        ret
