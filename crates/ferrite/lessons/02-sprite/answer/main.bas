' Lesson 2: a moving sprite.
' ship: our graphic, 8 rows of 8 pixels (CHR$(144)).
DIM ship(7) AS UByte => {24, 24, 60, 126, 255, 219, 24, 36}
DIM x AS UByte = 0                        ' the ship's column

SUB moveShip
    PRINT AT 10, x; " "                   ' rub out
    x = x + 1                             ' move
    IF x > 31 THEN x = 0
    PRINT AT 10, x; CHR$(144)             ' draw again
END SUB

POKE UInteger 23675, @ship(0)             ' the UDGs are our bytes
CLS
DO
    ASM
        halt                              ; wait for the next frame (50 a second)
    END ASM
    moveShip()
LOOP
