' 32-bit arithmetic and STR$ of large values.
DIM a AS Long = 123456
DIM b AS Long = -789
DIM u AS ULong = 3000000000
PRINT a * b; " "; a / b; " "; a MOD b
PRINT u + 1; " "; u / 7; " "; u MOD 1000; " "; u SHR 4
PRINT STR$(a * 1000); " "; STR$(u); " "; STR$(b)
PRINT a > b; u > 5; a = 123456
DIM i AS UByte
DIM f AS ULong = 1
FOR i = 1 TO 12
    f = f * i
NEXT i
PRINT f
