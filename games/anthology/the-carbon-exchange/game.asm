; The drums rotate in opposite directions. A sheet can wait in the
; drying loop while its plate advances, changing their relative phase.
drum        equ game_data
strip_x     equ game_data+1       ; four independent carriages
selected    equ game_data+5
dry_ticks   equ game_data+6       ; one counter per carriage
brake       equ game_data+10
brake_left  equ game_data+11
fake        equ game_data+12
shear_ticks equ game_data+13
last_cut    equ game_data+14
game_init:
        ld hl,initial_press
        ld de,game_data
        ld bc,15
        ldir
        ret
initial_press: db 0,3,12,21,27,0,0,0,0,0,0,1,3,0,0
game_step:
        ld hl,shear_ticks
        ld a,(hl)
        or a
        jr z,.select
        dec (hl)
.select:
        ld a,(pressed)
        bit 0,a
        jr z,.left
        ld hl,selected
        inc (hl)
        ld a,(hl)
        and 3
        ld (hl),a
.left:  ld a,(pressed)
        bit 1,a
        jr z,.delay
        ld hl,selected
        dec (hl)
        ld a,(hl)
        and 3
        ld (hl),a
.delay: ld a,(pressed)
        bit 3,a
        jr z,.brake
        ld a,(selected)
        ld e,a
        ld d,0
        ld hl,dry_ticks
        add hl,de
        ld (hl),24
.brake: ld a,(pressed)
        bit 2,a
        jr z,.move
        ld a,(brake_left)
        or a
        jr z,.move
        xor a
        ld (brake_left),a
        ld a,38
        ld (brake),a
.move:  ld a,(tick)
        and 3
        jr nz,.cut
        ld hl,brake
        ld a,(hl)
        or a
        jr z,.rotate
        dec (hl)
        jr .sheets
.rotate:ld hl,drum
        inc (hl)
        ld a,(hl)
        cp 28
        jr c,.sheets
        ld (hl),0
.sheets:
        ld hl,strip_x
        ld de,dry_ticks
        ld b,4
.feed:  ld a,(de)
        or a
        jr z,.forward
        dec a
        ld (de),a
        jr .next
.forward:
        ld a,(edition)
        cp 3
        jr nz,.normal
        bit 0,b
        jr z,.normal
        dec (hl)
        jr nz,.next
        ld (hl),28
        jr .next
.normal:inc (hl)
        ld a,(hl)
        cp 29
        jr c,.next
        ld (hl),1
.next:  inc de
        inc hl
        djnz .feed
.cut:   ld a,(pressed)
        bit 4,a
        ret z
        ld a,(edition)
        cp 2
        jr c,.register
        ld a,(fake)
        ld b,a
        ld a,(selected)
        cp b
        jp z,miss
.register:
        ld a,(selected)
        ld hl,strip_x
        call lookup
        ld b,a
        ld a,(selected)
        rrca
        ld a,(drum)
        jr nc,.near
        neg
        add a,27
.near:  inc a
        call distance
        cp 3
        jp nc,miss
        ld a,(selected)
        ld (last_cut),a
        ld a,12
        ld (shear_ticks),a
        ld hl,fake
        inc (hl)
        ld a,(hl)
        and 3
        ld (hl),a
        ld hl,points
        inc (hl)
        ld a,(hl)
        cp 3
        jp z,advance
        ; A cut consumes the ticket. Feed its replacement from the
        ; opposite end, even if SPACE was timed at a stationary plate.
        ld a,(selected)
        ld e,a
        ld d,0
        ld hl,strip_x
        add hl,de
        ld a,29
        sub (hl)
        ld (hl),a
        ret
game_draw:
        ld a,(drum)
        inc a
        ld e,a
        ld d,1
        ld a,t_drum_a
        call place
        ld a,(drum)
        neg
        add a,28
        ld e,a
        ld d,12
        ld a,t_drum_b
        call place
        ld b,4
        ld hl,strip_x
.draw:  push bc
        push hl
        ld e,(hl)
        ld a,4
        sub b
        ld c,a
        add a,a
        add a,c
        inc a
        inc a
        ld d,a
        ld a,c
        and 1
        add a,t_sheet_a
        ld h,a
        ld a,(edition)
        cp 2
        jr c,.sheet
        ld a,(fake)
        cp c
        jr nz,.sheet
        ld h,t_counterfeit
.sheet: ld a,h
        push de
        push bc
        call place
        pop bc
        pop de
        ; A droplet above a held strip shows it is in the drying loop.
        push bc
        push de
        ld hl,dry_ticks
        ld a,c
        call lookup
        pop de
        or a
        jr z,.nodrop
        push de
        dec d
        ld a,t_dry
        call place
        pop de
.nodrop:pop bc
        ld a,(selected)
        cp c
        jr nz,.not_sel
        ld e,30
        ld a,t_shears
        call place
.not_sel:
        pop hl
        pop bc
        inc hl
        djnz .draw
        ld a,(shear_ticks)
        or a
        jr z,.proofs
        ld a,(last_cut)
        ld b,a
        add a,a
        add a,b
        inc a
        inc a
        ld d,a
        ld e,29
        ld a,t_cut
        call place
.proofs:ld a,(points)
        or a
        ret z
        ld b,a
        ld de,$0002
.stack: push bc
        push de
        ld a,t_proof
        call place
        pop de
        inc e
        pop bc
        djnz .stack
        ret
