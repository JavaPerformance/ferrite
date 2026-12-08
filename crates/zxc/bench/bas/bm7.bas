' BM7: BM6 storing A into M(L) inside the inner loop.
' expect: 1000 1499 1499
DIM a, k, l AS UInteger
DIM m(5) AS UInteger
POKE 23728, 1
k = 0
again:
k = k + 1
a = k / 2 * 3 + 4 - 5
GOSUB nothing
FOR l = 1 TO 5
    m(l) = a
NEXT l
IF k < 1000 THEN GOTO again
POKE 23728, 2
PRINT k; " "; a; " "; m(5)
END
nothing:
RETURN
