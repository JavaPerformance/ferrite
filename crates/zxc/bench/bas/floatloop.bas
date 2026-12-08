' Float loops (M7's Float demotion): FOR loops over Float counters (as
' a Sinclair BASIC program ported to Boriel BASIC has them, every number a
' Float) with whole-number bounds: an empty delay loop, an array fill,
' nested loops indexing the array, and a count down with a negative step
' that also sums the counter as a Float. The results are printed so the
' loops cannot be dropped.
' expect: 6630 32640 6630 -5 16
DIM i, j, t AS Float
DIM a(255) AS UByte
DIM s AS UInteger
DIM n AS Long
POKE 23728, 1
FOR i = 1 TO 300
NEXT i
FOR i = 0 TO 255
    a(i) = 255 - i
NEXT i
FOR j = 0 TO 15
    FOR i = 0 TO 15
        n = n + a(j * 16 + i)
    NEXT i
NEXT j
FOR i = 255 TO 0 STEP -5
    s = s + a(i)
    t = t + i
NEXT i
POKE 23728, 2
PRINT s; " "; n; " "; t; " "; i; " "; j
