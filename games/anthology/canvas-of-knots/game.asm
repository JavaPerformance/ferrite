anchor equ game_data
hands equ game_data+1
load_x equ game_data+2
bird_x equ game_data+3
invulnerable equ game_data+4
game_init:
        xor a
        ld (anchor),a
        ld (invulnerable),a
        ld a,3
        ld (hands),a
        ld (load_x),a
        ld a,26
        ld (bird_x),a
        ret
hook_x: db 3,9,15,21,27
game_step:
        ld hl,invulnerable
        ld a,(hl)
        or a
        jr z,.move
        dec (hl)
.move:  ld a,(tick)
        and 1
        jp nz,.cast
        ld hl,bird_x
        dec (hl)
        jr nz,.swing
        ld (hl),29
.swing: ld a,(anchor)
        ld hl,hook_x
        call lookup
        ld c,a
        ld hl,hands
        ld a,(held)
        bit 0,a
        jr z,.left
        ld a,(hl)
        sub c
        cp 7
        jr z,.left
        inc (hl)
.left:  ld a,(held)
        bit 1,a
        jr z,.coast
        ld a,(hl)
        cp 2
        jr c,.coast
        sub c
        cp -7
        jr z,.coast
        dec (hl)
.coast: ld a,(held)
        and 3
        jr nz,.danger
        ld a,(tick)
        and 3
        jr nz,.danger
        ld a,(hl)
        cp c
        jr z,.danger
        jr c,.back
        dec (hl)
        jr .danger
.back:  inc (hl)
.danger:
        ; The rope reeves over the anchor. Bringing the climber right
        ; pulls the counterweights left by the same distance.
        ld a,(hands)
        ld b,a
        ld a,(anchor)
        ld hl,hook_x
        call lookup
        add a,a
        sub b
        jr nc,.bound
        ld a,1
.bound: cp 31
        jr c,.store
        ld a,30
.store: ld (load_x),a
        ld a,(invulnerable)
        or a
        jr nz,.cast
        ld a,(edition)
        cp 1
        jr z,.cast
        ; The red kite dives every other pass. At rest under a hook the
        ; traveller hangs low, underneath it.
        ld a,(hands)
        ld b,a
        ld a,(bird_x)
        cp b
        jr nz,.low_bird
        ld a,(anchor)
        ld hl,hook_x
        call lookup
        call distance
        cp 3
        jr c,.cast
        jr .snag
.low_bird:
        ; A low crossing can catch the trailing sack whilst it swings.
        ld a,(held)
        and 3
        jr z,.cast
        ld a,(bird_x)
        add a,19
        and 31
        ld b,a
        ld a,(load_x)
        inc a
        cp b
        jr nz,.cast
.snag:  ld a,50
        ld (invulnerable),a
        jp miss
.cast:  ld a,(pressed)
        bit 4,a
        ret z
        ld a,(anchor)
        inc a
        ld hl,hook_x
        call lookup
        ld b,a
        ld a,(hands)
        call distance
        cp 3
        jp nc,miss
        ld a,(edition)
        cp 3
        jr c,.attach
        ; The high kite can catch a cast at the final set of cliff hooks.
        ld a,(bird_x)
        add a,11
        and 31
        cp b
        jp z,miss
.attach:ld hl,anchor
        inc (hl)
        ld a,(hl)
        ld (points),a
        cp 4
        jp z,advance
        ret
game_draw:
        ld a,(anchor)
        ld hl,hook_x
        call lookup
        ld c,a
        ld a,(hands)
        ld b,a
        add a,c
        srl a
        ld e,a
        ld d,4
        push bc
        ld a,t_rope
        call place
        pop bc
        ld a,b
        call distance_hook
        ld d,8
        cp 3
        jr c,.hang
        dec d
        dec d
.hang:  ld a,(hands)
        ld e,a
        push de
        ld a,t_climber
        call place
        pop de
        inc d
        ld a,(load_x)
        ld e,a
        push de
        ld a,t_sack
        call place
        pop de
        inc d
        inc e
        ld a,t_sack
        call place
        ld a,(bird_x)
        ld e,a
        ld d,6
        push de
        ld a,t_bird
        call place
        pop de
        ld a,e
        add a,11
        and 31
        ld e,a
        ld d,3
        push de
        ld a,t_bird
        call place
        pop de
        ld a,e
        add a,8
        and 31
        ld e,a
        ld d,10
        ld a,t_bird
        jp place
distance_hook:
        ld b,c
        jp distance
