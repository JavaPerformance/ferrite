' A library include: putchars.bas (putChars, putCharsOverMode, getChars,
' paint, paintData, getPaintData).
#include <putchars.bas>
DIM i AS UInteger
CLS
PRINT AT 0, 0; "putchars"
FOR i = 0 TO 255: POKE 50000 + i, (i * 29 + 7) bAND 255: NEXT i
putChars(2, 3, 3, 2, 50000)
FOR i = 0 TO 7: POKE 51000 + i, 64 + i: NEXT i
paintData(2, 3, 3, 2, 51000)
paint(10, 1, 2, 3, 23)
FOR i = 0 TO 2047 STEP 7: POKE 18432 + i, i bAND 255: NEXT i
putCharsOverMode(20, 8, 2, 2, 1, 50000)
putCharsOverMode(20, 11, 2, 2, 2, 50000)
putCharsOverMode(23, 11, 2, 2, 3, 50000)
putCharsOverMode(26, 11, 2, 2, 6, 50000)
putChars(0, 7, 1, 2, 50000)
paint(0, 20, 32, 1, 69)
getChars(20, 8, 2, 3, 52000)
putChars(25, 18, 2, 3, 52000)
getPaintData(1, 0, 4, 3, 53000)
paintData(26, 20, 4, 3, 53000)
FOR i = 0 TO 7
    putChars(i * 2, 22, 1, 1, 15616 + (33 + i) * 8)
    paint(i * 2, 22, 1, 1, 56 + i)
NEXT i
