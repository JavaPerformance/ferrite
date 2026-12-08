' BM6: BM5 with an array DIM M(5) and an empty inner FOR loop of 1 to 5.
' expect: 1000 1499 6
DIM a, k, l AS UInteger
DIM m(5) AS UInteger
POKE 23728, 1
k = 0
again:
k = k + 1
a = k / 2 * 3 + 4 - 5
GOSUB nothing
FOR l = 1 TO 5
NEXT l
IF k < 1000 THEN GOTO again
POKE 23728, 2
PRINT k; " "; a; " "; l
END
nothing:
RETURN
