' Arrays: one and two dimensions, initialisers, bounds.
DIM a(5) AS UByte
DIM b(2, 3) AS Integer
DIM c(1 TO 4) AS UInteger => {10, 20, 30, 40}
DIM d(1, 2) AS Byte => {{1, -2, 3}, {-4, 5, -6}}
DIM i AS UByte
DIM j AS UByte
FOR i = 0 TO 5
    a(i) = i * i
NEXT i
FOR i = 0 TO 2
    FOR j = 0 TO 3
        b(i, j) = i * 10 + j
    NEXT j
NEXT i
PRINT a(0); a(3); a(5); " "; b(2, 3); " "; b(1, 2)
PRINT c(1); " "; c(4); " "; d(1, 0); " "; d(0, 2)
DIM s$(3)
s$(1) = "one"
s$(2) = s$(1) + "two"
PRINT s$(1); s$(2); s$(0); LEN(s$(2))
