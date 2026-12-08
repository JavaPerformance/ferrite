REM Optional ByRef parameters: the default is passed by reference, so it
REM is a variable (zxbc's rule); left out, the SUB changes the default.
DIM g AS UByte = 40
DIM h AS Integer = -5
SUB s(a AS UByte, BYREF b AS UByte = g)
    PRINT a; " "; b
    b = b + 1
END SUB
FUNCTION twice(BYREF n AS Integer = h) AS Integer
    n = n * 2
    RETURN n
END FUNCTION
DIM x AS UByte = 9
DIM y AS Integer = 21
s(1, x)
s(2)
s(3)
PRINT x; " "; g
PRINT twice(y); " "; twice(); " "; y; " "; h
