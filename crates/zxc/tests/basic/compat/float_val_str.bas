' M6 (B2): float val str.
DIM k AS Integer = 3
DIM f AS Float
DIM g AS Float = 0.1
DIM h AS Float
DIM n AS UInteger
DIM b AS UByte
PRINT 0.1; " "; 3.5; " "; 100000.5; " "; 1/3; " "; 7/2; " "; 2.5*2
f = 0.1 + 0.2
h = k * 0.5
PRINT f; " "; h; " "; g * 0.1; " "; g + 1
PRINT INT(-2.5); " "; INT(g - 1); " "; ABS(g - 1); " "; SGN(g - 1)
b = g * 3000
PRINT b; " "; STR$(g); " "; VAL("1.5") + 1; " "; LEN(STR$(g))
n = 0
FOR f = 0 TO 1 STEP 0.1
  n = n + 1
NEXT f
PRINT n; " "; f
f = g + g + g
PRINT f = 0.3; " "; f > 0.3; " "; f < 0.3
