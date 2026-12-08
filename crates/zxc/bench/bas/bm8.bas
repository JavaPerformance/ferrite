' BM8: the square, natural logarithm and sine of the loop variable in a
' FOR loop of 100 (floating point).
' expect: 10000
DIM k AS UInteger
DIM a, b, c AS Float
POKE 23728, 1
FOR k = 1 TO 100
    a = k ^ 2
    b = LN(k)
    c = SIN(k)
NEXT k
POKE 23728, 2
PRINT a; " "; b; " "; c
