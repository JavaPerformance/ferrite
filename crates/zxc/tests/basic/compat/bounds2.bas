' M6 (B2): bounds2.
DIM a(2 TO 7) AS UByte
DIM b(3, 1 TO 4) AS Integer
PRINT LBOUND(a, 1); " "; UBOUND(a, 1)
PRINT LBOUND(b, 2); " "; UBOUND(b, 1); " "; UBOUND(b, 0); " "; LBOUND(b, 1)
DIM u AS ULong = UBOUND(b, 2) * 70000
PRINT u
