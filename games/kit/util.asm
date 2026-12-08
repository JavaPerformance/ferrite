; =====================================================================
; Ferrite Game Kit - utilities: random numbers, BCD scores, memory.
; =====================================================================
;@ module util uses core
;
; Variables at KIT_VARS+80..
;@ var rnd_seed:u16
rnd_seed    equ KIT_VARS+80     ; word, never 0

; ---------------------------------------------------------------------
; rand: 16-bit xorshift (7, 9, 8): period 65535.
;   Out: A = random byte (L), HL = new seed. Clobbers F.  (102 T)
;@ rand() -> A=value:u8, HL=seed:u16
;@   inline 24
;@   clobbers F
;@   cost 102
; srand: HL = seed (0 becomes 1, in L too). Clobbers AF.
;@ srand(HL=seed:u16)
;@   clobbers AF L
;@   cost 45..46
; ---------------------------------------------------------------------
rand:
        ld hl,(rnd_seed)
        ld a,h
        rra
        ld a,l
        rra
        xor h
        ld h,a                  ; hl ^= hl << 7 (as in Patrik Rak's xorshift16)
        ld a,l
        rra
        ld a,h
        rra
        xor l
        ld l,a                  ; hl ^= hl >> 9
        xor h
        ld h,a                  ; hl ^= hl << 8
        ld (rnd_seed),hl
        ld a,l
        ret

srand:
        ld a,h
        or l
        jr nz,.ok
        inc l
.ok:    ld (rnd_seed),hl
        ret

; rand_below: A = n (1-255) -> A = random 0..n-1 (multiply, no bias
; worth caring about). Clobbers F, B, DE, HL.
;@ rand_below(A=n:u8) -> A=value:u8
;@   clobbers F B DE HL
;@   cost 243..698
;@   stack 2
;@   requires n >= 1
rand_below:
        ld b,a
        call rand
        ld e,a
        ld d,0
        ld hl,0
        ld a,b
.m:     or a
        jr z,.d
        srl a
        jr nc,.s
        add hl,de
.s:     sla e
        rl d
        jr .m
.d:     ld a,h
        ret

; ---------------------------------------------------------------------
; bcd_add: add packed BCD. HL = last (least significant) byte of the
; target, DE = last byte of the value, B = bytes. Out: carry = overflow.
; Clobbers AF, B, DE, HL.
;@ bcd_add(HL=target:ptr, DE=value:ptr, B=bytes:u8) -> C=overflow:bool
;@   clobbers AF B DE HL
;@   cost ~50 per byte
; ---------------------------------------------------------------------
bcd_add:
        or a
.b:     ld a,(de)
        adc a,(hl)
        daa
        ld (hl),a
        dec de
        dec hl
        djnz .b
        ret

; bcd_cmp: compare B bytes of BCD at HL and DE (most significant first).
; Out: C if (HL) < (DE), Z if equal. Clobbers AF, BC, DE, HL.
;@ bcd_cmp(HL=a:ptr, DE=b:ptr, B=bytes:u8) -> C=less:bool, Z=equal:bool
;@   clobbers AF BC DE HL
bcd_cmp:
.b:     ld a,(de)
        ld c,a
        ld a,(hl)
        cp c
        ret nz
        inc hl
        inc de
        djnz .b
        ret

; ---------------------------------------------------------------------
; memset: HL = start, BC = length (>= 1), A = value.
; Clobbers AF, BC, DE, HL.
;@ memset(HL=start:ptr, BC=length:u16, A=value:u8)
;@   clobbers AF BC DE HL
;@   cost ~21 per byte
;@   requires BC >= 1
; ---------------------------------------------------------------------
memset:
        ld (hl),a
        dec bc
        ld a,b
        or c
        ret z
        ld d,h
        ld e,l
        inc de
        ld a,(hl)
        ldir
        ret

; mul8: HL = A * E. Keeps E. Clobbers AF, B, D.
;@ mul8(A=a:u8, E=b:u8) -> HL=product:u16
;@   inline
;@   clobbers AF B D
;@   cost 349..397
;@   pure
mul8:
        ld hl,0
        ld d,0
        ld b,8
.m:     add hl,hl
        rla
        jr nc,.n
        add hl,de
.n:     djnz .m
        ret
