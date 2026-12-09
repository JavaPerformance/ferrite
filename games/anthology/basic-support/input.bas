' Keyboard bits are P/O/A/Q/SPACE = right/left/down/up/action.
CONST RIGHT_KEY AS UByte = 1
CONST LEFT_KEY AS UByte = 2
CONST DOWN_KEY AS UByte = 4
CONST UP_KEY AS UByte = 8
CONST FIRE_KEY AS UByte = 16
DIM controlMode, previousKeys, fresh, held AS UByte
DIM outcome, stage, ticks AS UByte

SUB readControls
#ifdef USE_KIT
    held = kit_read_input()
#else
    IF controlMode = 0 THEN
        held = ink_keys()
    ELSE
        held = ink_stick()
    END IF
#endif
    fresh = held bAND (bNOT previousKeys)
    previousKeys = held
END SUB

SUB blankCanvas
#ifdef USE_KIT
    kit_cls(7)
#else
    ink_clear(7)
#endif
END SUB

SUB waitVideo
#ifdef USE_KIT
    kit_frame_sync()
#else
    ink_frame()
#endif
END SUB

SUB numberAt(n AS UByte, x AS UByte, y AS UByte, col AS UByte)
    ink_digit(n / 10, x, y, col)
    ink_digit(n MOD 10, x+1, y, col)
END SUB
