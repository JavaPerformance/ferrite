' Lesson 5: sound on the beeper.
DIM score AS UInteger
DIM frames AS UByte

SUB scored
    score = score + 1
    PRINT AT 0, 0; "SCORE "; score
    BEEP 0.05, 24                         ' a short high note
END SUB

CLS
DO
    ASM
        halt
    END ASM
    frames = frames + 1
    IF frames = 50 THEN
        frames = 0
        scored()
    END IF
LOOP
