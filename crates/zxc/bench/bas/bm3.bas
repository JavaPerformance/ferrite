' BM3: BM2 with A=K/K*K+K-K in the loop.
' expect: 1000 1000
DIM a, k AS UInteger
POKE 23728, 1
k = 0
again:
k = k + 1
a = k / k * k + k - k
IF k < 1000 THEN GOTO again
POKE 23728, 2
PRINT k; " "; a
