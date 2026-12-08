' Lesson 7: colour cells and clash.
DIM bird(7) AS UByte => {0, 0, 0, 102, 153, 0, 0, 0}
DIM x AS UByte

SUB drawScene
    DIM row AS UByte
    PAPER 4
    CLS                                    ' grass everywhere
    FOR row = 0 TO 11
        PRINT AT row, 0; PAPER 1; "                                "   ' the sky
    NEXT row
END SUB

SUB moveBird
    PRINT AT 5, x; PAPER 1; " "            ' rub out with sky
    x = x + 1
    IF x > 31 THEN x = 0
    PRINT AT 5, x; INK 7; PAPER 1; CHR$(144)  ' the sky's paper: no clash
END SUB

POKE UInteger 23675, @bird(0)
BORDER 1
drawScene()
DO
    ASM
        halt
    END ASM
    moveBird()
LOOP
