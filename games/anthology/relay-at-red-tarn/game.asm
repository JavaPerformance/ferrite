runner_x equ game_data
runner_y equ game_data+1
face equ game_data+2           ; E W S N
leg equ game_data+3
which equ game_data+4
bearings equ game_data+5
ghost_pos equ game_data+12     ; 16-bit count of recorded positions
ghost_read equ game_data+14
seconds equ game_data+16
subsec equ game_data+17
ghost_trace equ $c000          ; 2048 two-byte samples, up to 81 s at 25 Hz
game_init:
        xor a
        ld hl,game_data
        ld de,game_data+1
        ld bc,17
        ld (hl),a
        ldir
        ld a,2
        ld (runner_x),a
        ld a,10
        ld (runner_y),a
        ld a,75
        ld (seconds),a
        ret
; The three courses share a map but change the order of six sites.
stake_x: db 5,9,20,26,21,6
stake_y: db 9,3,2,6,11,12
courses: db 0,1,2,3,4,5, 1,0,5,4,3,2, 2,1,0,3,5,4
get_stake:                     ; A = course index (0..5), result D/E=y/x
        ld b,a
        ld a,(edition)
        dec a
        add a,a
        ld c,a
        add a,a
        add a,c
        add a,b
        ld hl,courses
        call lookup
        push af
        ld hl,stake_x
        call lookup
        ld c,a
        pop af
        ld hl,stake_y
        call lookup
        ld d,a
        ld e,c
        ret
game_step:
        ld hl,subsec
        inc (hl)
        ld a,(hl)
        cp 25
        jr c,.move
        ld (hl),0
        ld hl,seconds
        dec (hl)
        jr nz,.move
        call miss
        ld a,75
        ld (seconds),a
        ret
.move:  ld a,(tick)
        and 1
        jr nz,.plant
        ld a,(held)
        and 15
        jr z,.plant
        ld hl,runner_x
        bit 0,a
        jr z,.west
        ld a,(hl)
        cp 30
        jr nc,.plant
        inc (hl)
        xor a
        jr .set
.west:  bit 1,a
        jr z,.south
        ld a,(hl)
        cp 2
        jr c,.plant
        dec (hl)
        ld a,1
        jr .set
.south: ld hl,runner_y
        bit 2,a
        jr z,.north
        ld a,(hl)
        cp 13
        jr nc,.plant
        inc (hl)
        ld a,2
        jr .set
.north: ld a,(hl)
        or a
        jr z,.plant
        dec (hl)
        ld a,3
.set:   ld (face),a
.plant: call track_ghost
        ld a,(pressed)
        bit 4,a
        ret z
        ld a,(which)
        call get_stake
        ld a,(runner_x)
        cp e
        ret nz
        ld a,(runner_y)
        cp d
        ret nz
        ld a,(which)
        ld e,a
        ld d,0
        ld hl,bearings
        add hl,de
        ld a,(leg)
        or a
        jr nz,.check
        ld a,(face)
        ld (hl),a
        ld hl,which
        inc (hl)
        ld a,(hl)
        ld (points),a
        cp 6
        ret nz
        ld a,1
        ld (leg),a
        ld a,5
        ld (which),a
        ; Change over at the tent. The second runner starts apart from
        ; the final marker, so they must find its original approach.
        ld a,2
        ld (runner_x),a
        ld a,10
        ld (runner_y),a
        ret
.check: ld a,(face)
        cp (hl)
        jp nz,miss
        ld a,(which)
        or a
        jp z,advance
        dec a
        ld (which),a
        inc a
        ld (points),a
        ret
track_ghost:
        ld a,(leg)
        or a
        jr nz,.replay
        ld hl,(ghost_pos)
        ld a,h
        cp 8
        ret nc
        push hl
        add hl,hl
        ld de,ghost_trace
        add hl,de
        ld a,(runner_x)
        ld (hl),a
        inc hl
        ld a,(runner_y)
        ld (hl),a
        pop hl
        inc hl
        ld (ghost_pos),hl
        ret
.replay:ld hl,(ghost_read)
        inc hl
        ld de,(ghost_pos)
        or a
        sbc hl,de
        jr c,.next
        ld hl,0
        jr .store
.next:  add hl,de
.store: ld (ghost_read),hl
        ret
game_draw:
        ld b,6
.flags: push bc
        ld a,b
        dec a
        push af
        call get_stake
        pop bc                  ; B = course index
        ld a,(which)
        cp b
        ld a,t_stake
        jr nz,.paint
        ld a,(leg)
        or a
        jr z,.beacon
        ld a,b
        ld hl,bearings
        push de
        call lookup
        pop de
        ld b,a
        ld a,(face)
        cp b
        ld a,t_marker
        jr nz,.paint
.beacon:ld a,(tick)
        bit 2,a
        ld a,t_target
        jr z,.paint
        ld a,t_stake
.paint: call place
        pop bc
        djnz .flags
        ld a,(leg)
        or a
        jr z,.runner
        ld hl,(ghost_read)
        add hl,hl
        ld de,ghost_trace
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld a,t_ghost
        call place
.runner:ld a,(runner_x)
        ld e,a
        ld a,(runner_y)
        ld d,a
        ld a,t_runner
        jp place
