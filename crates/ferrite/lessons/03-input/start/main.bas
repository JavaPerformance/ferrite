' Lesson 3: keyboard and joystick.
DIM ship(7) AS UByte => {24, 24, 60, 126, 255, 219, 24, 36}
DIM x AS UByte = 15                       ' the ship's column (row 20)

SUB moveShip
    DIM k AS String
    k = INKEY$                            ' the key held now ("" for none)
    PRINT AT 20, x; " "                   ' rub out
    ' Your lines here: move x with "o" and "p" and the joystick (IN 31).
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
