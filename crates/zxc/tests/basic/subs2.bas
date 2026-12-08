' SUBs and FUNCTIONs: RETURN from a SUB, String results and ByRef
' Strings, local arrays, deep recursion, nested GOSUB.
FUNCTION fib(n AS UByte) AS UInteger
    IF n < 2 THEN RETURN n
    RETURN fib(n - 1) + fib(n - 2)
END FUNCTION

FUNCTION firstpos(s AS String, c AS UByte) AS Integer
    DIM i AS UByte
    FOR i = 0 TO LEN(s) - 1
        IF CODE(s(i)) = c THEN RETURN i
    NEXT i
    RETURN -1
END FUNCTION

SUB shout(BYREF s AS String)
    s = s + "!"
END SUB

FUNCTION rev(s AS String) AS String
    DIM r AS String
    DIM i AS Integer
    IF LEN(s) = 0 THEN RETURN ""
    FOR i = LEN(s) - 1 TO 0 STEP -1
        r = r + s(i)
    NEXT i
    RETURN r
END FUNCTION

SUB early(n AS UByte)
    IF n > 2 THEN RETURN
    PRINT "small "; n
END SUB

FUNCTION sumsq(n AS UByte) AS UInteger
    DIM a(9) AS UInteger
    DIM i AS UByte
    DIM t AS UInteger
    FOR i = 0 TO n
        a(i) = i * i
    NEXT i
    FOR i = 0 TO n
        t = t + a(i)
    NEXT i
    RETURN t
END FUNCTION

DIM w AS String = "hey"
PRINT fib(15); " "; firstpos("hello", 108); " "; firstpos("abc", 122)
shout(w)
shout(w)
PRINT w; " "; rev("Ferrite"); rev("")
early(1)
early(5)
PRINT sumsq(9)
GOSUB outer
PRINT "back"
END
outer:
    PRINT "outer"
    GOSUB inner
    PRINT "outer again"
    RETURN
inner:
    PRINT "inner"
    RETURN
