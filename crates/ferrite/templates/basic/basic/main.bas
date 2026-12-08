' Catch: stars fall; move the basket with O and P and catch them. Each
' star caught scores a point; three missed and the game starts again.
'
' Plain BASIC (no Kit): PRINT AT with colours, user-defined graphics,
' the keys through INKEY$, BEEP, BORDER, SUBs and FUNCTIONs, and one ASM
' line (HALT) to keep to the 50 Hz frame. Change it and save: live
' reload puts the change into the running program.

CONST FLOOR AS UByte = 20                 ' the basket's row

DIM basketX AS UByte = 15                 ' the basket's column
DIM starX AS UByte                        ' the star's column and row
DIM starY AS UByte
DIM score AS UInteger
DIM missed AS UByte
DIM frames AS UInteger                    ' main loop iterations (the tests read it)
DIM seed AS UInteger = 2026
DIM fall AS UByte                         ' frames to the star's next step

' Two graphics: CHR$(144) the basket, CHR$(145) a star (UDG points at them).
DIM udg(15) AS UByte => {0, 0, 129, 129, 129, 66, 60, 0, _
                         16, 16, 56, 254, 56, 108, 68, 0}

FUNCTION rand(n AS UByte) AS UByte
    seed = seed * 25173 + 13849
    RETURN (seed / 256) MOD n
END FUNCTION

SUB newStar
    starX = rand(30) + 1
    starY = 2
END SUB

SUB drawScore
    PRINT AT 0, 0; INK 7; "SCORE "; score; "  MISSED "; missed; " "
END SUB

SUB newGame
    CLS
    score = 0
    missed = 0
    drawScore()
    newStar()
END SUB

' The basket: O and P move it a column.
SUB moveBasket
    DIM k AS String
    k = INKEY$
    PRINT AT FLOOR, basketX; "  "
    IF k = "o" AND basketX > 0 THEN basketX = basketX - 1
    IF k = "p" AND basketX < 30 THEN basketX = basketX + 1
    PRINT AT FLOOR, basketX; INK 6; CHR$(144); CHR$(144)
END SUB

' The star: down one row every few frames; caught or missed at the floor.
SUB moveStar
    IF fall > 0 THEN
        fall = fall - 1
        RETURN
    END IF
    fall = 4
    PRINT AT starY, starX; " "
    starY = starY + 1
    IF starY = FLOOR THEN
        IF starX = basketX OR starX = basketX + 1 THEN
            score = score + 1
            BEEP 0.02, 24
        ELSE
            missed = missed + 1
            BEEP 0.1, -12
        END IF
        drawScore()
        IF missed = 3 THEN newGame()
        newStar()
    END IF
    PRINT AT starY, starX; INK 5; BRIGHT 1; CHR$(145)
END SUB

POKE UInteger 23675, @udg(0)
BORDER 1
PAPER 0
INK 7
newGame()
DO
    ASM
        halt
    END ASM
    moveBasket()
    moveStar()
    frames = frames + 1
LOOP
