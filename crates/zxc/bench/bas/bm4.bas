' BM4: BM2 with A=K/2*3+4-5 in the loop (constant operands).
' expect: 1000 1499
DIM a, k AS UInteger
POKE 23728, 1
k = 0
again:
k = k + 1
a = k / 2 * 3 + 4 - 5
IF k < 1000 THEN GOTO again
POKE 23728, 2
PRINT k; " "; a
