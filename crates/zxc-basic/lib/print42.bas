' print42.bas: zxc's own 42-column printing, written from zxbc's public
' documentation of its print42.bas (printat42, print42) and its observed
' behaviour; the font is zxc's own design (5 pixels wide in 6-pixel
' cells, 8 rows; 127 is the copyright sign, 128 a solid block).
'
' printat42(y, x) sets the position: row y (0-23), column x (0-41).
' print42(s) prints s there and moves on: a column past 41 goes to the
' start of the next row, a row past 23 (also by a newline) to the top:
' the screen does not scroll. Characters 32-128 come from the font,
' 144-164 from the UDGs (their left 6 columns cleared, all 8 bits ORed
' in); CHR$(13) starts the next row, CHR$(8) goes back one column (from
' column 0 to the end of the row above, from the top row to the bottom
' one), CHR$(22) row column is AT (a 22 the string ends inside is
' ignored); other control codes and 129-143, 165-255 print nothing. Each
' character's cells take the permanent colours (ATTR P); OVER and
' INVERSE are not used.
#pragma once
#pragma push(case_insensitive)
#pragma case_insensitive = true

DIM zxcP42Row AS UByte
DIM zxcP42Col AS UByte

SUB printat42(y AS UByte, x AS UByte)
    zxcP42Row = y
    zxcP42Col = x
END SUB

SUB FASTCALL print42(characters AS String)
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
        ld (_zxcP42Row),a
        inc hl
        ld a,(hl)
        ld (_zxcP42Col),a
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
        ld (_zxcP42Col),a
        ld hl,_zxcP42Row
        inc (hl)
        ld a,(hl)
        cp 24
        ret c
        ld (hl),0
        ret
.notcr: cp 8
        jr nz,.notbs
        ld hl,_zxcP42Col        ; backspace
        ld a,(hl)
        or a
        jr z,.bsrow
        dec (hl)
        ret
.bsrow: ld (hl),41
        ld hl,_zxcP42Row
        ld a,(hl)
        or a
        jr nz,.bsup
        ld (hl),24
.bsup:  dec (hl)
        ret
.notbs: cp 32
        ret c                   ; other control codes
        cp 129
        jr nc,.udg
        sub 32
        ld de,.font
        jr .glyph
.udg:   cp 144
        ret c                   ; 129-143
        cp 165
        ret nc                  ; 165-255
        sub 144
        ld de,($5C7B)           ; UDG
.glyph: ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,de
        push hl                 ; the 8 rows
        ld a,(_zxcP42Col)       ; past the last column: the next row
        cp 42
        jr c,.colok
        xor a
        ld (_zxcP42Col),a
        ld hl,_zxcP42Row
        inc (hl)
.colok: ld a,(_zxcP42Row)       ; past the bottom row: the top one
        cp 24
        jr c,.rowok
        xor a
        ld (_zxcP42Row),a
.rowok: ld a,(_zxcP42Col)       ; pixel column 6 * col
        ld e,a
        add a,a
        add a,e
        add a,a
        ld e,a
        and 7
        ld (.shift),a
        ld b,a                  ; the cell's 6 bits shifted: AC
        ld a,$FC
        ld c,0
        inc b
        jr .msk1
.msk:   srl a
        rr c
.msk1:  djnz .msk
        cpl
        ld (.mskhi),a           ; what stays of the two screen bytes
        ld a,c
        cpl
        ld (.msklo),a
        ld a,e                  ; HL = the first screen byte (row's line 0)
        rrca
        rrca
        rrca
        and $1F
        ld e,a                  ; E = the byte column
        ld a,(_zxcP42Row)
        ld d,a
        and $18
        or $40
        ld h,a
        ld a,d
        rrca
        rrca
        rrca
        and $E0
        or e
        ld l,a
        pop de                  ; DE = the rows
        push hl
        ld b,8
.line:  push bc
        ld a,(.shift)
        ld b,a
        inc b
        ld a,(de)
        inc de
        push de
        ld e,0
        jr .sh1
.sh:    srl a
        rr e
.sh1:   djnz .sh
        ld d,a                  ; DE = the row, shifted
        ld a,(.mskhi)
        and (hl)
        or d
        ld (hl),a
        inc l
        ld a,(.msklo)
        and (hl)
        or e
        ld (hl),a
        dec l
        inc h
        pop de
        pop bc
        djnz .line
        pop hl                  ; the attribute(s): ATTR P
        ld a,h
        rrca
        rrca
        rrca
        and 3
        or $58
        ld h,a
        ld a,($5C8D)
        ld (hl),a
        ld a,(.msklo)
        inc a
        jr z,.next              ; all in one byte
        inc l
        ld a,($5C8D)
        ld (hl),a
.next:  ld hl,_zxcP42Col
        inc (hl)
        ret
.shift: defb 0
.mskhi: defb 0
.msklo: defb 0
.font:
        defb $00,$00,$00,$00,$00,$00,$00,$00   ; 32
        defb $00,$20,$20,$20,$20,$00,$20,$00   ; 33
        defb $00,$50,$50,$00,$00,$00,$00,$00   ; 34
        defb $00,$50,$F8,$50,$50,$F8,$50,$00   ; 35
        defb $00,$20,$78,$A0,$70,$28,$F0,$20   ; 36
        defb $00,$C8,$D0,$20,$40,$98,$18,$00   ; 37
        defb $00,$60,$90,$60,$A8,$90,$68,$00   ; 38
        defb $00,$20,$20,$40,$00,$00,$00,$00   ; 39
        defb $00,$10,$20,$20,$20,$20,$10,$00   ; 40
        defb $00,$40,$20,$20,$20,$20,$40,$00   ; 41
        defb $00,$00,$20,$A8,$70,$A8,$20,$00   ; 42
        defb $00,$00,$20,$20,$F8,$20,$20,$00   ; 43
        defb $00,$00,$00,$00,$00,$20,$20,$40   ; 44
        defb $00,$00,$00,$00,$70,$00,$00,$00   ; 45
        defb $00,$00,$00,$00,$00,$00,$20,$00   ; 46
        defb $00,$00,$08,$10,$20,$40,$80,$00   ; 47
        defb $00,$70,$88,$98,$A8,$C8,$70,$00   ; 48
        defb $00,$20,$60,$20,$20,$20,$70,$00   ; 49
        defb $00,$70,$88,$10,$20,$40,$F8,$00   ; 50
        defb $00,$70,$88,$30,$08,$88,$70,$00   ; 51
        defb $00,$10,$30,$50,$90,$F8,$10,$00   ; 52
        defb $00,$F8,$80,$F0,$08,$88,$70,$00   ; 53
        defb $00,$70,$80,$F0,$88,$88,$70,$00   ; 54
        defb $00,$F8,$08,$10,$20,$40,$40,$00   ; 55
        defb $00,$70,$88,$70,$88,$88,$70,$00   ; 56
        defb $00,$70,$88,$88,$78,$08,$70,$00   ; 57
        defb $00,$00,$00,$20,$00,$00,$20,$00   ; 58
        defb $00,$00,$20,$00,$00,$20,$20,$40   ; 59
        defb $00,$00,$10,$20,$40,$20,$10,$00   ; 60
        defb $00,$00,$00,$F8,$00,$F8,$00,$00   ; 61
        defb $00,$00,$40,$20,$10,$20,$40,$00   ; 62
        defb $00,$70,$88,$10,$20,$00,$20,$00   ; 63
        defb $00,$70,$88,$B8,$A8,$B0,$80,$70   ; 64
        defb $00,$70,$88,$88,$F8,$88,$88,$00   ; 65
        defb $00,$F0,$88,$F0,$88,$88,$F0,$00   ; 66
        defb $00,$70,$88,$80,$80,$88,$70,$00   ; 67
        defb $00,$E0,$90,$88,$88,$90,$E0,$00   ; 68
        defb $00,$F8,$80,$F0,$80,$80,$F8,$00   ; 69
        defb $00,$F8,$80,$F0,$80,$80,$80,$00   ; 70
        defb $00,$70,$80,$80,$B8,$88,$70,$00   ; 71
        defb $00,$88,$88,$F8,$88,$88,$88,$00   ; 72
        defb $00,$70,$20,$20,$20,$20,$70,$00   ; 73
        defb $00,$08,$08,$08,$88,$88,$70,$00   ; 74
        defb $00,$90,$A0,$C0,$A0,$90,$88,$00   ; 75
        defb $00,$80,$80,$80,$80,$80,$F8,$00   ; 76
        defb $00,$88,$D8,$A8,$88,$88,$88,$00   ; 77
        defb $00,$88,$C8,$A8,$98,$88,$88,$00   ; 78
        defb $00,$70,$88,$88,$88,$88,$70,$00   ; 79
        defb $00,$F0,$88,$88,$F0,$80,$80,$00   ; 80
        defb $00,$70,$88,$88,$A8,$90,$68,$00   ; 81
        defb $00,$F0,$88,$88,$F0,$90,$88,$00   ; 82
        defb $00,$70,$80,$70,$08,$88,$70,$00   ; 83
        defb $00,$F8,$20,$20,$20,$20,$20,$00   ; 84
        defb $00,$88,$88,$88,$88,$88,$70,$00   ; 85
        defb $00,$88,$88,$88,$88,$50,$20,$00   ; 86
        defb $00,$88,$88,$88,$A8,$D8,$88,$00   ; 87
        defb $00,$88,$50,$20,$20,$50,$88,$00   ; 88
        defb $00,$88,$50,$20,$20,$20,$20,$00   ; 89
        defb $00,$F8,$10,$20,$40,$80,$F8,$00   ; 90
        defb $00,$70,$40,$40,$40,$40,$70,$00   ; 91
        defb $00,$00,$80,$40,$20,$10,$08,$00   ; 92
        defb $00,$70,$10,$10,$10,$10,$70,$00   ; 93
        defb $00,$20,$50,$88,$00,$00,$00,$00   ; 94
        defb $00,$00,$00,$00,$00,$00,$00,$F8   ; 95
        defb $00,$30,$48,$40,$E0,$40,$F8,$00   ; 96
        defb $00,$00,$70,$08,$78,$88,$78,$00   ; 97
        defb $00,$80,$80,$F0,$88,$88,$F0,$00   ; 98
        defb $00,$00,$70,$80,$80,$80,$70,$00   ; 99
        defb $00,$08,$08,$78,$88,$88,$78,$00   ; 100
        defb $00,$00,$70,$88,$F8,$80,$70,$00   ; 101
        defb $00,$30,$40,$E0,$40,$40,$40,$00   ; 102
        defb $00,$00,$78,$88,$88,$78,$08,$70   ; 103
        defb $00,$80,$80,$F0,$88,$88,$88,$00   ; 104
        defb $00,$20,$00,$60,$20,$20,$70,$00   ; 105
        defb $00,$10,$00,$10,$10,$10,$90,$60   ; 106
        defb $00,$80,$90,$A0,$C0,$A0,$90,$00   ; 107
        defb $00,$60,$20,$20,$20,$20,$30,$00   ; 108
        defb $00,$00,$D0,$A8,$A8,$A8,$A8,$00   ; 109
        defb $00,$00,$F0,$88,$88,$88,$88,$00   ; 110
        defb $00,$00,$70,$88,$88,$88,$70,$00   ; 111
        defb $00,$00,$F0,$88,$88,$F0,$80,$80   ; 112
        defb $00,$00,$78,$88,$88,$78,$08,$08   ; 113
        defb $00,$00,$B0,$C0,$80,$80,$80,$00   ; 114
        defb $00,$00,$78,$80,$70,$08,$F0,$00   ; 115
        defb $00,$40,$40,$E0,$40,$40,$30,$00   ; 116
        defb $00,$00,$88,$88,$88,$88,$70,$00   ; 117
        defb $00,$00,$88,$88,$50,$50,$20,$00   ; 118
        defb $00,$00,$88,$A8,$A8,$A8,$50,$00   ; 119
        defb $00,$00,$88,$50,$20,$50,$88,$00   ; 120
        defb $00,$00,$88,$88,$88,$78,$08,$70   ; 121
        defb $00,$00,$F8,$10,$20,$40,$F8,$00   ; 122
        defb $00,$18,$20,$60,$20,$20,$18,$00   ; 123
        defb $00,$20,$20,$20,$20,$20,$20,$00   ; 124
        defb $00,$C0,$20,$30,$20,$20,$C0,$00   ; 125
        defb $00,$00,$00,$48,$B0,$00,$00,$00   ; 126
        defb $00,$78,$84,$B4,$A4,$B4,$84,$78   ; 127
        defb $FC,$FC,$FC,$FC,$FC,$FC,$FC,$FC   ; 128
.end:
    END ASM
END SUB

#pragma pop(case_insensitive)
