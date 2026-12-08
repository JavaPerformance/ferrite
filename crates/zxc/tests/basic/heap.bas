' String temporaries in a long loop: no leaks (the heap would run out).
DIM i AS UInteger
DIM s AS String
DIM t AS String
FOR i = 1 TO 400
    s = "n" + STR$(i) + CHR$(65 + (i MOD 26))
    t = s(1 TO 2) + s
    IF LEN(t) > 20 THEN PRINT "bad"
NEXT i
PRINT s; " "; t; " "; LEN(t)
s = ""
FOR i = 1 TO 200
    s = s + "x"
NEXT i
PRINT LEN(s)
