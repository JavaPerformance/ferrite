' Dodge: a small game in Boriel ZX BASIC, compiled by zxc (Ferrite M2).
' Rocks fall; move with O and P and keep clear of them. Every rock that
' lands scores a point, and they fall faster as the score rises.
'
' Plain BASIC (no Kit): PRINT AT with colours, user-defined graphics,
' IN for the keys, INKEY$, BEEP, BORDER, arrays, SUBs and FUNCTIONs, and
' one ASM line (HALT) to keep to the 50 Hz frame.

CONST ROCKS AS UByte = 6
CONST TOP AS UByte = 2
CONST FLOOR AS UByte = 21

DIM rockX(ROCKS - 1) AS UByte
DIM rockY(ROCKS - 1) AS UByte
DIM playerX AS UByte = 15
DIM score AS UInteger
DIM best AS UInteger
DIM games AS UInteger
DIM seed AS UInteger = 4321
DIM frames AS UInteger
DIM alive AS UByte

' Two graphics: \A the player, \B a rock (UDG points at them).
DIM udg(15) AS UByte => {24, 24, 60, 126, 255, 189, 36, 102, _
                         60, 126, 223, 255, 251, 255, 126, 60}

FUNCTION rand(n AS UByte) AS UByte
    seed = seed * 25173 + 13849
    RETURN (seed / 256) MOD n
END FUNCTION

SUB waitFrame
    ASM
        halt
    END ASM
    frames = frames + 1
END SUB

SUB showScore
    PRINT AT 0, 0; INK 7; "SCORE "; score; AT 0, 22; "BEST "; best; " "
END SUB

SUB dropRock(i AS UByte)
    rockX(i) = rand(32)
    rockY(i) = TOP - 1 - rand(12)
END SUB

SUB moveRocks
    DIM i AS UByte
    FOR i = 0 TO ROCKS - 1
        IF rockY(i) >= TOP AND rockY(i) <= FLOOR THEN PRINT AT rockY(i), rockX(i); " "
        rockY(i) = rockY(i) + 1
        IF rockY(i) = FLOOR + 1 THEN
            score = score + 1
            showScore
            BEEP 0.004, 30
            dropRock(i)
        ELSEIF rockY(i) >= TOP AND rockY(i) <= FLOOR THEN
            PRINT AT rockY(i), rockX(i); INK 2; BRIGHT 1; CHR$(145)
            IF rockY(i) = FLOOR AND rockX(i) = playerX THEN alive = 0
        END IF
    NEXT i
END SUB

SUB movePlayer
    DIM k AS UByte = IN(57342)
    DIM i AS UByte
    DIM x AS UByte = playerX
    IF (k bAND 2) = 0 AND x > 0 THEN x = x - 1
    IF (k bAND 1) = 0 AND x < 31 THEN x = x + 1
    IF x = playerX THEN RETURN
    PRINT AT FLOOR, playerX; " "
    playerX = x
    PRINT AT FLOOR, playerX; INK 5; BRIGHT 1; CHR$(144)
    FOR i = 0 TO ROCKS - 1
        IF rockY(i) = FLOOR AND rockX(i) = playerX THEN alive = 0
    NEXT i
END SUB

SUB playGame
    DIM i, delay, wait AS UByte
    BORDER 1
    CLS
    score = 0
    playerX = 15
    alive = 1
    FOR i = 0 TO ROCKS - 1
        dropRock(i)
    NEXT i
    PRINT AT 1, 0; INK 4; "--------------------------------"
    PRINT AT FLOOR, playerX; INK 5; BRIGHT 1; CHR$(144)
    showScore
    DO
        IF score < 60 THEN delay = 8 - score / 10 ELSE delay = 2
        FOR wait = 1 TO delay
            waitFrame
            IF (frames bAND 1) = 0 THEN movePlayer
        NEXT wait
        moveRocks
    LOOP WHILE alive
    games = games + 1
    IF score > best THEN best = score
    showScore
    BORDER 2
    PRINT AT 11, 11; INK 6; FLASH 1; "GAME OVER"
    BEEP 0.3, -10
    FOR i = 1 TO 50
        waitFrame
    NEXT i
END SUB

SUB title
    BORDER 0
    PAPER 0
    INK 7
    CLS
    PRINT AT 6, 11; INK 6; BRIGHT 1; "D O D G E"
    PRINT AT 9, 8; INK 5; CHR$(144); INK 7; " you   "; INK 2; CHR$(145); INK 7; " rocks"
    PRINT AT 12, 4; "O and P: left and right"
    PRINT AT 15, 5; INK 4; "press a key to start"
    IF games > 0 THEN PRINT AT 18, 9; "best score "; best
    DO
        waitFrame
    LOOP UNTIL INKEY$ <> ""
END SUB

POKE UInteger 23675, @udg(0)
DO
    title
    playGame
LOOP
