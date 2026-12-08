' String building: concatenation, STR$, slices, LEN, CHR$ (the heap and
' temporaries).
' expect: 14 S1015
DIM s, t AS String
DIM i, n AS UInteger
POKE 23728, 1
s = ""
n = 0
FOR i = 1 TO 150
    s = s + STR$(i * 7) + ","
    IF LEN(s) > 60 THEN
        t = s(LEN(s) - 20 TO)
        s = CHR$(65 + i MOD 26) + t
        n = n + 1
    END IF
NEXT i
POKE 23728, 2
PRINT n; " "; s
