' GPLOT: 1,836 PLOTs in a grid over the screen (graphics).
' expect: done
DIM x, y AS UByte
POKE 23728, 1
FOR y = 0 TO 175 STEP 5
    FOR x = 0 TO 250 STEP 5
        PLOT x, y
    NEXT x
NEXT y
POKE 23728, 2
CLS
PRINT "done"
