' Lesson 10: debugging. The score should go up by 10 every second.
DIM score AS UInteger                     ' the player's score (0 to 65535)
DIM frames AS UByte

SUB addPoints(points AS UByte)
    score = score + points
    PRINT AT 0, 0; "SCORE "; score; "    "
END SUB

CLS
PRINT AT 0, 0; "SCORE 0"
DO
    ASM
        halt
    END ASM
    frames = frames + 1
    IF frames = 50 THEN
        frames = 0
        addPoints(10)
    END IF
LOOP
