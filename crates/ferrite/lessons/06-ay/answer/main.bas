' Lesson 6: sound on the AY chip (128K).
SUB ay(reg AS UByte, value AS UByte)
    OUT 65533, reg                        ' choose the register
    OUT 49149, value                      ' and write it
END SUB

SUB startNote
    ay(0, 254)                            ' channel A's period: 254 (an A)
    ay(1, 0)
    ay(7, 62)                             ' the mixer: only tone A on
    ay(8, 15)                             ' channel A at full volume
END SUB

CLS
PRINT AT 10, 9; "AY SOUND"
startNote()
DO
    ASM
        halt
    END ASM
LOOP
