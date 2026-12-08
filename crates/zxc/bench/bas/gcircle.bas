' GCIRCLE: 43 circles, radius 2 to 86 (graphics).
' expect: done
DIM r AS UByte
POKE 23728, 1
FOR r = 2 TO 86 STEP 2
    CIRCLE 128, 88, r
NEXT r
POKE 23728, 2
CLS
PRINT "done"
