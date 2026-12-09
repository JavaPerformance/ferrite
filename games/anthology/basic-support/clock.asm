; Chordsmith's Bench. Three oscillators and a fading envelope for the mechanism.
;@ clock_note(A=tooth:u8)
;@   clobbers AF BC DE HL
clock_note:
        and 7
        ld hl,clock_remaining
        ld (hl),12
        add a,a
        ld e,a
        ld d,0
        ld hl,.periods
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        xor a
        call .tone
        sla e
        rl d
        ld a,2
        call .tone
        ld a,e
        add a,3
        ld e,a
        ld a,4
        call .tone
        ld a,7
        ld e,$38
        call .write
        ld a,8
        ld e,12
        call .write
        ld a,9
        ld e,7
        call .write
        ld a,10
        ld e,5
        jp .write
.tone:  push af
        call .write
        pop af
        inc a
        push de
        ld e,d
        call .write
        pop de
        ret
.write: ld bc,$FFFD
        out (c),a
        ld b,$BF
        out (c),e
        ret
.periods: dw 424,377,336,318,283,252,224,212

; Advance the three decays once per interrupt, including between teeth.
;@ clock_tick()
;@   clobbers AF BC DE HL
clock_tick:
        ld hl,clock_remaining
        ld a,(hl)
        or a
        ret z
        dec (hl)
        ld e,(hl)
        ld a,8
        call clock_note.write
        srl e
        ld a,9
        call clock_note.write
        srl e
        ld a,10
        jp clock_note.write
clock_remaining: db 0

;@ clock_quiet()
;@   clobbers AF BC DE
clock_quiet:
        xor a
        ld (clock_remaining),a
        ld e,0
        ld a,8
        call clock_note.write
        ld a,9
        call clock_note.write
        ld a,10
        jp clock_note.write
