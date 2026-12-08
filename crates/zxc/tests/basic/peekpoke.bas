' PEEK, POKE, @ and DIM AT.
DIM a AS UInteger = 1000
DIM b AS UByte AT 40000
DIM w AS UInteger AT 40002
POKE 40000, 77
POKE UInteger 40002, 4660
PRINT PEEK(40000); " "; b; " "; w; " "; PEEK(UInteger, 40002)
POKE @a, 1
PRINT a; " "; PEEK(@a + 1)
DIM arr(3) AS UByte
arr(2) = 9
PRINT PEEK(@arr(2))
POKE 16384, 255
