' Inline assembler, FASTCALL and STDCALL.
FUNCTION FASTCALL plus1(x AS UByte) AS UByte
    ASM
        inc a
    END ASM
END FUNCTION

FUNCTION FASTCALL add16(a AS UInteger, b AS UInteger) AS UInteger
    ASM
        pop de          ; return address
        pop bc          ; b
        push de
        add hl,bc
    END ASM
END FUNCTION

FUNCTION STDCALL sum3(a AS UInteger, b AS UInteger, c AS UByte) AS UInteger
    ASM
        ld l,(ix+4)
        ld h,(ix+5)
        ld e,(ix+6)
        ld d,(ix+7)
        add hl,de
        ld e,(ix+9)
        ld d,0
        add hl,de
    END ASM
END FUNCTION

DIM n AS UByte = 41
DIM r AS UInteger
PRINT plus1(n); " "; add16(1000, 234); " "; sum3(1, 2, 3)
ASM
    ld a,7
    ld (_n),a
END ASM
PRINT n
r = 0
ASM
    ld hl,500
    ld (_r),hl
END ASM
PRINT r
