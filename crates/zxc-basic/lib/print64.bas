' print64.bas: zxc's own 64-column printing, written from zxbc's public
' documentation of its print64.bas (printat64, print64) and its observed
' behaviour; the font is zxc's own design (3 pixels wide in 4-pixel
' cells, 8 rows, two characters to a byte; 127 is the copyright sign,
' 128 a solid block).
'
' printat64(y, x) sets the position: row y (0-23), column x (0-63).
' print64(s) prints s there and moves on: a column past 63 goes to the
' start of the next row, a row past 23 (also by a newline) to the top:
' the screen does not scroll. Characters 32-128 come from the font;
' CHR$(13) starts the next row, CHR$(22) row column is AT (a 22 the
' string ends inside is ignored); other control codes and 129-255 print
' nothing. Each character's cell takes the permanent colours (ATTR P);
' OVER and INVERSE are not used.
#pragma once
#pragma push(case_insensitive)
#pragma case_insensitive = true

DIM zxcP64Row AS UByte
DIM zxcP64Col AS UByte

SUB printat64(y AS UByte, x AS UByte)
    zxcP64Row = y
    zxcP64Col = x
END SUB

SUB FASTCALL print64(characters AS String)
    ASM
        ld a,h
        or l
        jp z,.end
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl                  ; HL = the characters, BC = how many
.loop:  ld a,b
        or c
        jp z,.end
        ld a,(hl)
        inc hl
        dec bc
        cp 22
        jr nz,.one
        ld a,b                  ; AT: a row and a column follow
        or a
        jr nz,.at
        ld a,c
        cp 2
        jp c,.end
.at:    ld a,(hl)
        ld (_zxcP64Row),a
        inc hl
        ld a,(hl)
        ld (_zxcP64Col),a
        inc hl
        dec bc
        dec bc
        jr .loop
.one:   push hl
        push bc
        call .char
        pop bc
        pop hl
        jr .loop

; One character A (not 22).
.char:  cp 13
        jr nz,.notcr
        xor a                   ; newline (below the bottom row: the top)
        ld (_zxcP64Col),a
        ld hl,_zxcP64Row
        inc (hl)
        ld a,(hl)
        cp 24
        ret c
        ld (hl),0
        ret
.notcr: cp 32
        ret c                   ; other control codes
        cp 129
        ret nc                  ; 129-255
        sub 32
        ld c,$F0                ; even: the high half of the font byte
        srl a
        jr nc,.even
        ld c,$0F
.even:  ld l,a
        ld a,c
        ld (.src),a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        ld de,.font
        add hl,de
        push hl                 ; the 8 rows
        ld a,(_zxcP64Col)       ; past the last column: the next row
        cp 64
        jr c,.colok
        xor a
        ld (_zxcP64Col),a
        ld hl,_zxcP64Row
        inc (hl)
.colok: ld a,(_zxcP64Row)       ; past the bottom row: the top one
        cp 24
        jr c,.rowok
        xor a
        ld (_zxcP64Row),a
.rowok: ld a,(_zxcP64Col)
        ld e,$0F                ; even column: the screen byte's high half
        srl a
        jr nc,.left
        ld e,$F0
.left:  ld c,a                  ; C = the byte column
        ld a,e
        ld (.keep),a
        ld a,(.src)
        xor e                   ; 0: the font's half is the screen's: swap
        ld (.swap),a
        ld a,(_zxcP64Row)
        ld d,a
        and $18
        or $40
        ld h,a
        ld a,d
        rrca
        rrca
        rrca
        and $E0
        or c
        ld l,a                  ; HL = the screen byte (row's line 0)
        pop de                  ; DE = the rows
        push hl
        ld b,8
.line:  ld a,(.src)
        ld c,a
        ld a,(de)
        inc de
        and c
        ld c,a
        ld a,(.swap)
        or a
        ld a,c
        jr nz,.same
        rrca
        rrca
        rrca
        rrca
.same:  ld c,a
        ld a,(.keep)
        and (hl)
        or c
        ld (hl),a
        inc h
        djnz .line
        pop hl                  ; the attribute: ATTR P
        ld a,h
        rrca
        rrca
        rrca
        and 3
        or $58
        ld h,a
        ld a,($5C8D)
        ld (hl),a
        ld hl,_zxcP64Col
        inc (hl)
        ret
.src:   defb 0
.keep:  defb 0
.swap:  defb 0
.font:
        defb $00,$00,$04,$04,$04,$00,$04,$00   ; 32 33
        defb $00,$00,$AA,$AE,$0A,$0E,$0A,$00   ; 34 35
        defb $00,$40,$6A,$82,$44,$28,$CA,$40   ; 36 37
        defb $00,$00,$44,$A4,$40,$A0,$60,$00   ; 38 39
        defb $00,$00,$28,$44,$44,$44,$28,$00   ; 40 41
        defb $00,$00,$00,$A4,$4E,$A4,$00,$00   ; 42 43
        defb $00,$00,$00,$00,$0E,$00,$40,$80   ; 44 45
        defb $00,$00,$02,$02,$04,$08,$48,$00   ; 46 47
        defb $00,$00,$E4,$AC,$A4,$A4,$EE,$00   ; 48 49
        defb $00,$00,$CC,$22,$44,$82,$EC,$00   ; 50 51
        defb $00,$00,$AE,$A8,$EC,$22,$2C,$00   ; 52 53
        defb $00,$00,$6E,$82,$E4,$A4,$E4,$00   ; 54 55
        defb $00,$00,$EE,$AA,$EE,$A2,$EC,$00   ; 56 57
        defb $00,$00,$00,$44,$00,$44,$08,$00   ; 58 59
        defb $00,$00,$20,$4E,$80,$4E,$20,$00   ; 60 61
        defb $00,$00,$8C,$42,$24,$40,$84,$00   ; 62 63
        defb $00,$00,$44,$AA,$EE,$8A,$6A,$00   ; 64 65
        defb $00,$00,$C6,$A8,$C8,$A8,$C6,$00   ; 66 67
        defb $00,$00,$CE,$A8,$AC,$A8,$CE,$00   ; 68 69
        defb $00,$00,$E6,$88,$CA,$8A,$86,$00   ; 70 71
        defb $00,$00,$AE,$A4,$E4,$A4,$AE,$00   ; 72 73
        defb $00,$00,$2A,$2A,$2C,$AA,$4A,$00   ; 74 75
        defb $00,$00,$8A,$8E,$8E,$8A,$EA,$00   ; 76 77
        defb $00,$00,$C4,$AA,$AA,$AA,$A4,$00   ; 78 79
        defb $00,$00,$C4,$AA,$CA,$8C,$86,$00   ; 80 81
        defb $00,$00,$C6,$A8,$C4,$A2,$AC,$00   ; 82 83
        defb $00,$00,$EA,$4A,$4A,$4A,$4E,$00   ; 84 85
        defb $00,$00,$AA,$AA,$AE,$AE,$4A,$00   ; 86 87
        defb $00,$00,$AA,$AA,$44,$A4,$A4,$00   ; 88 89
        defb $00,$00,$EC,$28,$48,$88,$EC,$00   ; 90 91
        defb $00,$00,$86,$82,$42,$22,$26,$00   ; 92 93
        defb $00,$00,$40,$A0,$00,$00,$00,$0E   ; 94 95
        defb $00,$00,$60,$46,$EA,$4A,$E6,$00   ; 96 97
        defb $00,$00,$80,$C6,$A8,$A8,$C6,$00   ; 98 99
        defb $00,$00,$20,$64,$AE,$A8,$66,$00   ; 100 101
        defb $00,$00,$20,$46,$EA,$46,$42,$0C   ; 102 103
        defb $00,$00,$84,$C0,$A4,$A4,$A4,$00   ; 104 105
        defb $00,$00,$28,$0A,$2C,$2A,$AA,$40   ; 106 107
        defb $00,$00,$C0,$4E,$4E,$4A,$EA,$00   ; 108 109
        defb $00,$00,$00,$C4,$AA,$AA,$A4,$00   ; 110 111
        defb $00,$00,$00,$C6,$AA,$C6,$82,$82   ; 112 113
        defb $00,$00,$00,$66,$88,$82,$8C,$00   ; 114 115
        defb $00,$00,$40,$EA,$4A,$4A,$26,$00   ; 116 117
        defb $00,$00,$00,$AA,$AA,$AE,$4E,$00   ; 118 119
        defb $00,$00,$00,$AA,$4A,$46,$A2,$0C   ; 120 121
        defb $00,$00,$06,$E4,$68,$C4,$E6,$00   ; 122 123
        defb $00,$00,$4C,$44,$42,$44,$4C,$00   ; 124 125
        defb $00,$00,$0F,$C9,$6B,$09,$0F,$00   ; 126 127
        defb $F0,$F0,$F0,$F0,$F0,$F0,$F0,$F0   ; 128
.end:
    END ASM
END SUB

#pragma pop(case_insensitive)
