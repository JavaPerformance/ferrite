' BM2: the loop of BM1 written out by hand, a counter with IF and GOTO,
' 1000 times.
' expect: 1000
DIM k AS UInteger
POKE 23728, 1
k = 0
again:
k = k + 1
IF k < 1000 THEN GOTO again
POKE 23728, 2
PRINT k
