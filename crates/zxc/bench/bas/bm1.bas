' BM1 (after the 1985 Crash magazine compiler benchmarks): an empty
' FOR loop run 1000 times. Typed integers; the result is printed so the
' loop cannot be dropped.
' expect: 1001
DIM k AS UInteger
POKE 23728, 1
FOR k = 1 TO 1000
NEXT k
POKE 23728, 2
PRINT k
