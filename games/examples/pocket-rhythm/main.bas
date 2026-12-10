' A two-row drum machine for the stock Spectrum speaker.
' Each column holds a kick bit (1), a tick bit (2), both (3) or silence (0).
DIM beats(7) AS UByte => {1, 0, 2, 0, 1, 2, 0, 2}
DIM voice AS UByte = 1
DIM stepIndex, playing, elapsed AS UByte
DIM period AS UByte = 8
DIM k, previous AS String

SUB drawSteps
    DIM i AS UByte
    FOR i = 0 TO 7
        PRINT AT 7, 6 + 3*i; INK 7; i + 1
        IF beats(i) bAND 1 THEN
            PRINT AT 9, 6 + 3*i; INK 6; "O"
        ELSE
            PRINT AT 9, 6 + 3*i; INK 7; "."
        END IF
        IF beats(i) bAND 2 THEN
            PRINT AT 11, 6 + 3*i; INK 5; "X"
        ELSE
            PRINT AT 11, 6 + 3*i; INK 7; "."
        END IF
    NEXT i
    PRINT AT 8, 1; " "; AT 10, 1; " "
    IF voice = 1 THEN PRINT AT 8, 1; INK 6; "v" ELSE PRINT AT 10, 1; INK 5; "v"
    PRINT AT 14, 1; INK 7; "FRAMES/STEP "; period; "  "
END SUB

PAPER 0: INK 7: BORDER 0: CLS
PRINT AT 1, 1; BRIGHT 1; INK 6; "POCKET RHYTHM"
PRINT AT 3, 1; "48K BEEPER  /  EIGHT STEPS"
PRINT AT 14, 21; INK 7; "STOPPED"
PRINT AT 9, 1; INK 6; "KICK"; AT 11, 1; INK 5; "TICK"
PRINT AT 17, 1; "Q/A VOICE   1-8 TOGGLE STEP"
PRINT AT 19, 1; "SPACE PLAY/STOP   O/P TEMPO"
drawSteps()
DO
    ' Wait for the next frame interrupt. The tempo counts passes through this loop.
    ASM
        halt
    END ASM
    k = INKEY$
    IF k <> previous AND k <> "" THEN
        IF k >= "1" AND k <= "8" THEN
            DIM index AS UByte = CODE(k) - 49
            beats(index) = beats(index) bXOR voice
            drawSteps()
        ELSEIF k = "q" THEN
            voice = 1: drawSteps()
        ELSEIF k = "a" THEN
            voice = 2: drawSteps()
        ELSEIF k = "o" AND period < 16 THEN
            period = period + 1: drawSteps()
        ELSEIF k = "p" AND period > 4 THEN
            period = period - 1: drawSteps()
        ELSEIF k = " " THEN
            playing = 1 - playing: stepIndex = 0: elapsed = 0
            PRINT AT 6, 6; "                      "
            IF playing THEN PRINT AT 14, 21; INK 4; "PLAYING" ELSE PRINT AT 14, 21; INK 7; "STOPPED"
        END IF
    END IF
    previous = k
    IF playing THEN
        IF elapsed = 0 THEN
            PRINT AT 6, 6 + 3*((stepIndex+7) MOD 8); " "
            PRINT AT 6, 6 + 3*stepIndex; INK 4; "v"
            ' The 48K has one speaker bit. A step with both hits plays the low
            ' kick first, then the short high tick.
            IF beats(stepIndex) bAND 1 THEN BEEP 0.010, -20
            IF beats(stepIndex) bAND 2 THEN BEEP 0.004, 24
            stepIndex = (stepIndex + 1) MOD 8
        END IF
        elapsed = elapsed + 1
        IF elapsed >= period THEN elapsed = 0
    END IF
LOOP
