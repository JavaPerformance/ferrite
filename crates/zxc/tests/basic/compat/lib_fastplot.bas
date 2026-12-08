' A library include: fastplot.bas (fastPlotXOR, fastPlotXORAttr).
#include <fastplot.bas>
DIM i AS UInteger
DIM x, y AS UByte
CLS
FOR i = 0 TO 2000
    x = (i * 73) bAND 255
    y = (i * 151 + i SHR 3) MOD 200
    IF i bAND 1 THEN
        fastPlotXOR(x, y)
    ELSE
        fastPlotXORAttr(x, y, i bAND 127)
    END IF
NEXT i
fastPlotXOR(255, 191): fastPlotXOR(0, 0)
fastPlotXORAttr(255, 0, 9): fastPlotXORAttr(0, 191, 10)
PLOT 10, 10
fastPlotXOR(200, 100)
DRAW 5, 5
PRINT AT 0, 0; "plotted"
