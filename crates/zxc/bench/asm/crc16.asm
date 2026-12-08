; Hand-written reference for bench/c/crc16.c: CRC-16/CCITT bit by bit
; over the first 1024 bytes of the ROM. Returns the CRC in BC.
; expect: 4508
        org 32768
start:
        ld a,1
        ld (23728),a
        ld hl,$FFFF             ; crc
        ld de,0                 ; data pointer
        ld bc,1024
byte:
        ld a,(de)
        xor h
        ld h,a
        inc de
        push bc
        ld b,8
bit:
        add hl,hl               ; crc << 1, the top bit into carry
        jr nc,nox
        ld a,h                  ; ^ $1021
        xor $10
        ld h,a
        ld a,l
        xor $21
        ld l,a
nox:
        djnz bit
        pop bc
        dec bc
        ld a,b
        or c
        jr nz,byte
        ld a,2
        ld (23728),a
        ld b,h
        ld c,l
        ret
