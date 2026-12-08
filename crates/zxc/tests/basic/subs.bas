' SUB and FUNCTION: ByVal, ByRef, recursion, locals.
FUNCTION fact(n AS UByte) AS ULong
    IF n < 2 THEN RETURN 1
    RETURN n * fact(n - 1)
END FUNCTION

SUB swap(BYREF a AS Integer, BYREF b AS Integer)
    DIM t AS Integer
    t = a
    a = b
    b = t
END SUB

FUNCTION twice(s AS String) AS String
    RETURN s + s
END FUNCTION

SUB counter
    DIM c AS UByte
    c = c + 1
    PRINT "c="; c
END SUB

DIM x AS Integer = 3
DIM y AS Integer = 4
swap(x, y)
PRINT x; " "; y
PRINT fact(10); " "; fact(12)
PRINT twice("ab"); twice("")
counter
counter
