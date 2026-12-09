; Shared bare-metal display and input primitives for the BASIC teaching games.
; Screen tables and the panel strings live in each game's data.asm.
;@ ink_tile(A=tile:u8, B=col:u8, C=row:u8, E=colour:u8)
;@   clobbers AF BC DE HL
ink_tile:
        ld hl,game_tiles
        jr ink_glyph
;@ ink_line(A=line:u8, B=col:u8, C=row:u8, E=colour:u8)
;@   clobbers AF BC DE HL
ink_line:
        ld hl,game_text
        add a,a
        add a,l
        ld l,a
        jr nc,.ptr
        inc h
.ptr:   ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
.next:  ld a,(hl)
        or a
        ret z
        push hl
        push bc
        push de
        ld hl,$3C00
        call ink_glyph
        pop de
        pop bc
        pop hl
        inc b
        inc hl
        jr .next
;@ ink_digit(A=value:u8, B=col:u8, C=row:u8, E=colour:u8)
;@   clobbers AF BC DE HL
ink_digit:
        add a,48
        ld hl,$3C00
ink_glyph:
        push de
        ld e,a
        ld d,0
        ex de,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,de
        ex de,hl
        ld a,c
        and 7
        rrca
        rrca
        rrca
        or b
        ld l,a
        ld a,c
        and $18
        or $40
        ld h,a
        ld b,8
.line:  ld a,(de)
        ld (hl),a
        inc de
        inc h
        djnz .line
        ld a,c
        rrca
        rrca
        rrca
        and 3
        or $58
        ld h,a
        pop de
        ld (hl),e
        ret

;@ ink_clear(A=colour:u8)
;@   clobbers AF BC DE HL
ink_clear:
        push af
        xor a
        ld hl,$4000
        ld de,$4001
        ld bc,$17FF
        ld (hl),a
        ldir
        pop af
        ld hl,$5800
        ld de,$5801
        ld bc,767
        ld (hl),a
        ldir
        ret

;@ ink_poster()
;@   clobbers AF BC DE HL
ink_poster:
        ld hl,game_poster
        ld de,$4000
        ld bc,2048
        ldir
        ld de,$5800
        ld bc,256
        ldir
        ret

;@ ink_frame()
;@   clobbers AF
ink_frame:
        ei
        halt
        ret

;@ ink_keys() -> A=bits:u8
;@   clobbers F BC DE
ink_keys:
        ld bc,$DFFE
        in a,(c)
        cpl
        and 3
        ld e,a
        ld b,$FD
        in a,(c)
        rra
        jr c,.up
        set 2,e
.up:    ld b,$FB
        in a,(c)
        rra
        jr c,.fire
        set 3,e
.fire:  ld b,$7F
        in a,(c)
        rra
        jr c,.finish
        set 4,e
.finish: ld a,e
        ret

;@ ink_stick() -> A=bits:u8
;@   clobbers F
ink_stick:
        in a,($1F)
        and 31
        cp 31
        ret nz
        xor a
        ret

;@ ink_k() -> A=pressed:u8
;@   clobbers F BC
ink_k:
        ld bc,$BFFE
        in a,(c)
        cpl
        and 4
        ret

;@ ink_chime(A=pitch:u8)
;@   clobbers AF BC
ink_chime:
        ld c,a
        ld b,18
.pulse: push bc
        ld b,c
        ld a,16
        out (254),a
.high:  djnz .high
        ld b,c
        xor a
        out (254),a
.low:   djnz .low
        pop bc
        djnz .pulse
        ret
