mirror_a equ game_data
mirror_b equ game_data+1
target_a equ game_data+2
target_b equ game_data+3
exposure equ game_data+4
game_init:
        xor a
        ld (mirror_a),a
        ld (mirror_b),a
        ld (exposure),a
        ld a,(edition)
        add a,a
        ld (target_a),a
        ld b,a
        ld a,7
        sub b
        ld (target_b),a
        ret
game_step:
        ld a,(pressed)
        bit 0,a
        jr z,.anti
        ld hl,mirror_a
        inc (hl)
        ld hl,mirror_b
        inc (hl)
.anti:  ld a,(pressed)
        bit 1,a
        jr z,.fine
        ld hl,mirror_a
        dec (hl)
        ld hl,mirror_b
        dec (hl)
.fine:  ld a,(pressed)
        bit 3,a
        jr z,.down
        ld hl,mirror_b
        inc (hl)
.down:  ld a,(pressed)
        bit 2,a
        jr z,.clamp
        ld hl,mirror_b
        dec (hl)
.clamp: ld a,(mirror_a)
        and 7
        ld (mirror_a),a
        ld a,(mirror_b)
        and 7
        ld (mirror_b),a
        ld a,(tick)
        rrca
        rrca
        and 7
        ld (exposure),a
        ld a,(pressed)
        bit 4,a
        ret z
        ld a,(mirror_a)
        ld b,a
        ld a,(target_a)
        cp b
        jp nz,miss
        ld a,(mirror_b)
        ld b,a
        ld a,(target_b)
        cp b
        jp nz,miss
        ld a,(exposure)
        cp 2
        jp nc,miss
        jp advance
; Three shutters have different open phases. Each overlaps the other
; two only at 0 and 1. The rail therefore shows exactly when to expose.
shutter_bits: db 7,7,3,1,5,4,6,2
game_draw:
        ld a,(target_a)
        call rail_x
        ld d,3
        ld a,t_focus
        call place
        ld a,(target_b)
        call rail_x
        ld d,7
        ld a,t_focus
        call place
        ld a,(mirror_a)
        call rail_x
        ld d,4
        ld a,t_star
        call place
        ld a,(mirror_b)
        call rail_x
        ld d,8
        ld a,t_star
        call place
        ld de,$0403
        ld a,t_lens
        call place
        ld de,$0803
        ld a,t_lens
        call place
        ld a,(exposure)
        ld hl,shutter_bits
        call lookup
        ld b,3
        ld c,a
        ld e,8
.shut:  push bc
        push de
        srl c
        ld a,t_closed
        jr nc,.paint
        ld a,t_open
.paint: ld d,12
        call place
        pop de
        pop bc
        ld a,e
        add a,7
        ld e,a
        srl c
        djnz .shut
        ; The two refracted trails use four previous sample points each.
        ld b,8
.stars: push bc
        ld a,(tick)
        rrca
        rrca
        add a,b
        and 7
        add a,a
        add a,6
        ld e,a
        ld a,b
        and 3
        add a,2
        ld d,a
        bit 2,b
        jr z,.upper
        inc d
        inc d
        inc d
        inc d
.upper: ld a,t_trail
        call place
        pop bc
        djnz .stars
        ret
rail_x: ld b,a
        add a,a
        add a,b
        add a,6
        ld e,a
        ret
