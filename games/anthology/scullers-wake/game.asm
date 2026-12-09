lane equ game_data
gate_x equ game_data+1
gate_lane equ game_data+2
last_oar equ game_data+3
elapsed equ game_data+4
race_secs equ game_data+5
rival_x equ game_data+6
rival_lane equ game_data+7
game_init:
        ld a,1
        ld (lane),a
        ld (gate_lane),a
        ld (rival_lane),a
        xor a
        ld (last_oar),a
        ld (elapsed),a
        ld a,70
        ld (race_secs),a
        ld a,22
        ld (gate_x),a
        ld a,16
        ld (rival_x),a
        ret
lane_y: db 3,6,9
gate_order: db 1,0,2,1,2,0,1,2,0,1,2,0,2,1,0
game_step:
        ld hl,elapsed
        inc (hl)
        ld a,(hl)
        cp 25
        jr c,.steer
        ld (hl),0
        ld hl,race_secs
        dec (hl)
        jr nz,.steer
        call miss
        ld a,30
        ld (race_secs),a
        ret
.steer: ld hl,lane
        ld a,(pressed)
        bit 3,a
        jr z,.lower
        ld a,(hl)
        or a
        jr z,.lower
        dec (hl)
.lower: ld a,(pressed)
        bit 2,a
        jr z,.opponents
        ld a,(hl)
        cp 2
        jr z,.opponents
        inc (hl)
.opponents:
        ld a,(tick)
        and 7
        jr nz,.stroke
        ld hl,rival_x
        dec (hl)
        ld a,(hl)
        cp 2
        jr nc,.contact
        ld (hl),28
        ld hl,rival_lane
        inc (hl)
        ld a,(hl)
        cp 3
        jr c,.stroke
        ld (hl),0
        jr .stroke
.contact:
        cp 26                   ; the return shell is at 31 - rival_x
        jr nz,.primary
        ld a,(rival_lane)
        inc a
        cp 3
        jr c,.collision
        xor a
        jr .collision
.primary:
        cp 5
        jr nz,.stroke
        ld a,(rival_lane)
.collision:
        ld b,a
        ld a,(lane)
        cp b
        jp z,miss
.stroke:
        ld a,(pressed)
        and 3
        ret z
        cp 3
        ret z                   ; striking both oars does not advance
        ld b,a
        ld a,(last_oar)
        cp b
        ret z
        ld a,b
        ld (last_oar),a
        ld c,2
        ld a,(rival_lane)
        ld b,a
        ld a,(lane)
        cp b
        jr nz,.row
        ld a,(rival_x)
        cp 7
        jr c,.row
        cp 11
        jr nc,.row
        inc c                   ; slipstream, three cells per stroke
.row:   ld a,(gate_x)
        sub c
        ld (gate_x),a
        cp 6
        ret nc
        ld a,28
        ld (gate_x),a
        ld a,(gate_lane)
        ld b,a
        ld a,(lane)
        cp b
        jp nz,miss
        ld hl,points
        inc (hl)
        ld a,(hl)
        cp 8
        jp z,advance
        ld b,a
        ld a,(edition)
        add a,b
        ld hl,gate_order
        call lookup
        ld (gate_lane),a
        ret
game_draw:
        ; The four upcoming pairs share the approach distance. Six cells
        ; separate the gates. More distant stakes use a smaller pattern.
        ld a,(gate_x)
        sub 6
        srl a
        srl a
        add a,5
        ld e,a
        ld b,4
.buoys: push bc
        push de
        ld a,4
        sub b
        jr nz,.distant
        ld a,(gate_lane)
        ld c,t_buoy
        jr .pair
.distant:
        ld c,a
        ld a,(points)
        add a,c
        ld c,a
        ld a,(edition)
        add a,c
        ld hl,gate_order
        call lookup
        ld c,t_far_buoy
.pair:  ld hl,lane_y
        call lookup
        ld d,a
        pop hl                  ; L = preserved column
        ld e,l
        push de
        push bc
        dec d
        ld a,c
        call place
        pop bc
        pop de
        push de
        inc d
        ld a,c
        call place
        pop de
        ld a,e
        add a,6
        ld e,a
        pop bc
        djnz .buoys
        ld a,(rival_lane)
        ld hl,lane_y
        call lookup
        ld d,a
        ld a,(rival_x)
        ld e,a
        push de
        ld a,t_rival
        call place
        pop de
        dec e
        push de
        ld a,t_wake
        call place
        pop de
        dec e
        ld a,t_wake
        call place
        ; The second sculler runs the opposing lane on the return reach.
        ld a,(rival_lane)
        inc a
        cp 3
        jr c,.second
        xor a
.second:ld hl,lane_y
        call lookup
        ld d,a
        ld a,(rival_x)
        neg
        add a,31
        ld e,a
        ld a,t_rival
        call place
        ld a,(lane)
        ld hl,lane_y
        call lookup
        ld d,a
        ld e,5
        ld a,t_boat
        jp place
