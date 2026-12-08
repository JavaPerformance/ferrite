' BM5: BM4 with a GOSUB to an empty subroutine in the loop.
' expect: 1000 1499
DIM a, k AS UInteger
POKE 23728, 1
k = 0
again:
k = k + 1
a = k / 2 * 3 + 4 - 5
GOSUB nothing
IF k < 1000 THEN GOTO again
POKE 23728, 2
PRINT k; " "; a
END
nothing:
RETURN
