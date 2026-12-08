' GARC: 40 arcs (DRAW x, y, angle) there and back (graphics).
' expect: done
DIM i AS UByte
POKE 23728, 1
FOR i = 1 TO 20
    PLOT 60, 88
    DRAW 100, 0, i / 5
    DRAW -100, 0, i / 5
NEXT i
POKE 23728, 2
CLS
PRINT "done"
