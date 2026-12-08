' Lesson 11: releasing. A finished (small) program to release.
DIM frames AS UInteger

CLS
PRINT AT 8, 4; INK 2; "MY FIRST SPECTRUM GAME"
PRINT AT 12, 7; "PRESS ANY KEY TO PLAY"
DO
    ASM
        halt
    END ASM
    frames = frames + 1
    PRINT AT 20, 0; "FRAMES "; frames
LOOP
