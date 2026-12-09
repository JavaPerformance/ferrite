metal_x equ game_data
metal_y equ game_data+1
jet equ game_data+2
outer equ game_data+3
inner equ game_data+4
game_init:
        ld a,(edition)
        add a,12
        ld (metal_x),a
        ld a,9
        ld (metal_y),a
        xor a
        ld (jet),a
        ld (outer),a
        ld a,6
        ld (inner),a
        ret
game_step:
        ld a,(tick)
        and 3
        jr nz,.choose
        ld a,(outer)
        inc a
        and 15
        ld (outer),a
        ld a,(tick)
        and 7
        jr nz,.choose
        ld a,(inner)
        dec a
        and 15
        ld (inner),a
.choose:ld a,(pressed)
        bit 0,a
        jr z,.left
        ld a,(jet)
        inc a
        and 3
        ld (jet),a
.left:  ld a,(pressed)
        bit 1,a
        jr z,.push
        ld a,(jet)
        dec a
        and 3
        ld (jet),a
.push:  ld a,(pressed)
        bit 3,a
        jr z,.cast
        ld a,(jet)
        or a
        jr nz,.east
        ld hl,metal_y
        ld a,(hl)
        cp 10
        jr nc,.cast
        inc (hl)
        jr .cast
.east:  dec a
        jr nz,.south
        ld hl,metal_x
        ld a,(hl)
        cp 12
        jr c,.cast
        dec (hl)
        jr .cast
.south: dec a
        jr nz,.west
        ld hl,metal_y
        ld a,(hl)
        cp 4
        jr c,.cast
        dec (hl)
        jr .cast
.west:  ld hl,metal_x
        ld a,(hl)
        cp 20
        jr nc,.cast
        inc (hl)
.cast:  ld a,(pressed)
        bit 4,a
        ret z
        ld a,(metal_x)
        cp 16
        jp nz,miss
        ld a,(metal_y)
        cp 7
        jp nz,miss
        ld a,(inner)
        ld b,a
        ld a,(outer)
        sub b
        and 15
        cp 15
        jp z,advance
        cp 2
        jp nc,miss
        jp advance
; Clockwise teeth of the outer and inner dies. Positions come in x,y pairs.
outer_teeth: db 16,1,21,1,25,2,28,4,28,7,28,9,25,11,21,12,16,12,11,12,7,11,4,9,4,7,4,4,7,2,11,1
inner_teeth: db 16,3,19,3,22,4,23,5,24,7,23,8,22,9,19,10,16,10,13,10,10,9,9,8,8,7,9,5,10,4,13,3
jet_pos: db 16,2,26,7,16,11,6,7
at_pair: add a,a
        ld e,a
        ld d,0
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld a,c
        jp place
game_draw:
        ld de,$0710
        ld a,t_centre
        call place
        ; The sixteen static teeth are already part of the scenery.
        ld b,4
.jets:  push bc
        ld a,b
        dec a
        ld c,a
        ld a,(jet)
        cp c
        ld a,c
        ld c,t_jet
        jr nz,.cold
        ld c,t_hotjet
.cold:  ld hl,jet_pos
        call at_pair
        pop bc
        djnz .jets
        ld a,(outer)
        ld hl,outer_teeth
        ld c,t_outer
        call at_pair
        ld a,(inner)
        ld hl,inner_teeth
        ld c,t_inner
        call at_pair
        ld a,(metal_y)
        ld d,a
        ld a,(metal_x)
        ld e,a
        ld a,t_metal
        jp place
