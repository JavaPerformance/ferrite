; Hand-written reference for bench/c/sieve.c: the same sieve over 8191
; byte flags, written the way an assembler programmer would (pointers in
; registers, the stride added to the address). Returns the count in BC.
; expect: 1899
SIZE    equ 8191
        org 32768
start:
        ld a,1
        ld (23728),a
        ld hl,flags             ; all flags 1
        ld (hl),1
        ld de,flags+1
        ld bc,SIZE-1
        ldir
        ld ix,0                 ; count
        ld de,0                 ; i
        ld hl,flags             ; &flags[i]
next:
        ld a,(hl)
        or a
        jr z,skip
        push hl
        ld b,d                  ; prime = i + i + 3
        ld c,e
        sla c
        rl b
        inc bc
        inc bc
        inc bc
        add hl,bc               ; &flags[i + prime]
inner:
        ld a,l                  ; while below flags + SIZE
        sub (flags+SIZE) & 255
        ld a,h
        sbc a,(flags+SIZE) >> 8
        jr nc,done
        ld (hl),0
        add hl,bc
        jr inner
done:
        pop hl
        inc ix
skip:
        inc hl
        inc de
        ld a,e
        cp SIZE & 255
        jr nz,next
        ld a,d
        cp SIZE >> 8
        jr nz,next
        ld a,2
        ld (23728),a
        push ix
        pop bc
        ret
flags:  ds SIZE
