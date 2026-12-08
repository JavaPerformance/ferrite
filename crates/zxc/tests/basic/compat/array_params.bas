REM Array parameters: always by reference (zxbc: "Array parameter 'y'
REM must be passed ByRef"), LBOUND/UBOUND on them (dimension 0: the
REM number of dimensions), global and local arrays, Integer and String.
DIM g(1 TO 5) AS UByte => {1, 2, 3, 4, 5}
DIM w(2, 3) AS Integer
DIM names$(2)
SUB fill(a() AS UByte, v AS UByte)
    DIM i AS UByte
    FOR i = LBOUND(a, 1) TO UBOUND(a, 1)
        a(i) = a(i) + v
    NEXT i
END SUB
FUNCTION total(a() AS UByte) AS UInteger
    DIM i AS UByte
    DIM t AS UInteger
    FOR i = LBOUND(a, 1) TO UBOUND(a, 1)
        t = t + a(i)
    NEXT i
    RETURN t
END FUNCTION
SUB set2(a() AS Integer)
    a(1, 2) = -7
    a(2, 3) = a(1, 2) * 3
    PRINT UBOUND(a, 0); " "; UBOUND(a, 1); " "; UBOUND(a, 2)
END SUB
SUB greet(s() AS String)
    DIM i AS UByte
    FOR i = 0 TO UBOUND(s, 1)
        s(i) = s(i) + "!"
    NEXT i
END SUB
SUB loc()
    DIM l(3 TO 6) AS UByte
    fill(l, 4)
    PRINT total(l); " "; l(6); " "; LBOUND(l, 1)
END SUB
fill(g, 10)
PRINT total(g); " "; g(1); " "; g(5)
set2(w)
PRINT w(1, 2); " "; w(2, 3)
names$(0) = "ann": names$(1) = "bo"
greet(names$)
PRINT names$(0); names$(1); names$(2)
loc()
