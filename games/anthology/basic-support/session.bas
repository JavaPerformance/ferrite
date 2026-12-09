' Every game supplies setupRound, tickGame and drawBoard in its BASIC source.
' The title sits on its own screen so restarting never reuses a previous puzzle.
#ifdef USE_KIT
kit_setup()
#endif
DO
    blankCanvas()
    ink_poster()
    ink_line(0, 1, 9, 71)
    ink_line(1, 1, 11, 69)
    ink_line(2, 1, 13, 7)
    ink_line(3, 1, 14, 7)
    ink_line(4, 1, 16, 70)
    ink_line(5, 1, 17, 70)
    ink_line(6, 1, 20, 67)
    DO
        waitVideo()
    LOOP UNTIL ink_keys() = 0 AND ink_k() = 0
    DO
        waitVideo()
        IF ink_k() THEN
            controlMode = 1
            EXIT DO
        END IF
        IF ink_keys() bAND FIRE_KEY THEN
            controlMode = 0
            EXIT DO
        END IF
    LOOP
#ifdef USE_KIT
    kit_in_mode = controlMode
#endif
    stage = 1
    DO
        outcome = 0
        ticks = 0
        blankCanvas()
        ink_line(0, 1, 0, 71)
        ink_digit(stage, 29, 0, 70)
        ink_line(4, 1, 21, 69)
        ink_line(5, 1, 22, 69)
        setupRound()
        drawBoard()
        readControls()
        DO
            waitVideo()
#ifdef CLOCK_GAME
            clock_tick()
#endif
            readControls()
            tickGame()
        LOOP UNTIL outcome <> 0
        IF outcome = 2 OR stage = 3 THEN EXIT DO
        stage = stage + 1
    LOOP
#ifdef CLOCK_GAME
    clock_quiet()
#endif
    blankCanvas()
    ink_poster()
    IF outcome = 1 THEN
        ink_line(7, 2, 11, 70)
    ELSE
        ink_line(8, 2, 11, 66)
    END IF
    ink_line(9, 2, 15, 71)
    DO
        waitVideo()
        readControls()
    LOOP UNTIL fresh bAND FIRE_KEY
LOOP
