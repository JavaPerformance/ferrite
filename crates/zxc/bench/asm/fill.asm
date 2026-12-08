; Hand-written reference for bench/c/fill.c: the same fills, copies and
; clears with LDIR. Returns the same checksum in BC.
; expect: 20736
        org 32768
start:
        ld a,1
        ld (23728),a
        xor a                   ; k * 9
round:
        push af
        ld hl,$5800             ; fill the attributes
        ld (hl),a
        ld de,$5801
        ld bc,767
        ldir
        ld hl,$4000             ; copy the top third to buf
        ld de,buf
        ld bc,2048
        ldir
        ld hl,buf               ; and back one byte on
        ld de,$4001
        ld bc,2047
        ldir
        ld hl,buf               ; clear the first 1024 bytes of buf
        ld (hl),0
        ld de,buf+1
        ld bc,1023
        ldir
        pop af
        add a,9
        cp 36
        jr nz,round
        ld a,2
        ld (23728),a
        ld hl,buf               ; checksum
        ld de,2048
        ld bc,0
        call sum
        ld hl,$5800
        ld de,768
        call sum
        ret
sum:
        ld a,(hl)
        add a,c
        ld c,a
        jr nc,$+3
        inc b
        inc hl
        dec de
        ld a,d
        or e
        jr nz,sum
        ret
buf:    ds 2048
