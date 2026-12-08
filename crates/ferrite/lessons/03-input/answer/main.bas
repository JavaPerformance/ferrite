' Lesson 3: keyboard and joystick.
DIM ship(7) AS UByte => {24, 24, 60, 126, 255, 219, 24, 36}
DIM x AS UByte = 15                       ' the ship's column (row 20)

SUB moveShip
    DIM k AS String
    DIM joy AS UByte
    k = INKEY$                            ' the key held now ("" for none)
    joy = IN 31                           ' the Kempston joystick
    PRINT AT 20, x; " "                   ' rub out
    IF (k = "p" OR (joy bAND 1) <> 0) AND x < 31 THEN x = x + 1
    IF (k = "o" OR (joy bAND 2) <> 0) AND x > 0 THEN x = x - 1
    PRINT AT 20, x; CHR$(144)             ' draw again
END SUB

POKE UInteger 23675, @ship(0)
CLS
DO
    ASM
        halt
    END ASM
    moveShip()
LOOP
