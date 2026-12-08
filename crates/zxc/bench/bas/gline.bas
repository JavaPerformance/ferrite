' GLINE: 76 long lines across the screen, both ways (graphics).
' expect: done
DIM i AS Integer
POKE 23728, 1
FOR i = 0 TO 175 STEP 4
    PLOT 0, i
    DRAW 255, 175 - 2 * i
NEXT i
FOR i = 0 TO 255 STEP 8
    PLOT i, 0
    DRAW 255 - 2 * i, 175
NEXT i
POKE 23728, 2
CLS
PRINT "done"
