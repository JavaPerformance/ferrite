' Lesson 9: profiling a frame.
DIM ship(7) AS UByte => {24, 24, 60, 126, 255, 219, 24, 36}
DIM x AS UByte = 0                        ' the ship's column

' 200 stars at fixed places (the same every time).
SUB drawStars
    DIM i AS UInteger
    DIM seed AS UInteger = 1
    FOR i = 1 TO 200
        seed = seed * 75 + 74
        PLOT seed MOD 256, (seed / 256) MOD 176
    NEXT i
END SUB

' One step of the game.
SUB update
    PRINT AT 10, x; " "
    x = x + 1
    IF x > 31 THEN x = 0
    PRINT AT 10, x; CHR$(144)
END SUB

POKE UInteger 23675, @ship(0)
CLS
drawStars()                               ' once: they never change
DO
    ASM
        halt
    END ASM
    update()
LOOP
