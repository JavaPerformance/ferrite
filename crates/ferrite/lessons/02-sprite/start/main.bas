' Lesson 2: a moving sprite.
' ship: our graphic, 8 rows of 8 pixels (CHR$(144)).
DIM ship(7) AS UByte => {24, 24, 60, 126, 255, 219, 24, 36}
DIM x AS UByte = 0                        ' the ship's column

SUB moveShip
    ' Rub out, move, draw again: your lines here.
    PRINT AT 10, x; CHR$(144)
END SUB

POKE UInteger 23675, @ship(0)             ' the UDGs are our bytes
CLS
DO
    ASM
        halt                              ; wait for the next frame (50 a second)
    END ASM
    moveShip()
LOOP
