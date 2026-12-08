' Lesson 6: sound on the AY chip (128K).
SUB ay(reg AS UByte, value AS UByte)
    OUT 65533, reg                        ' choose the register
    OUT 49149, value                      ' and write it
END SUB

SUB startNote
    ' Your lines here: the pitch (registers 0 and 1), the mixer (7),
    ' the volume (8).
END SUB

CLS
PRINT AT 10, 9; "AY SOUND"
startNote()
DO
    ASM
        halt
    END ASM
LOOP
