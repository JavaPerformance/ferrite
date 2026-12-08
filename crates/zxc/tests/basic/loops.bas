' FOR/STEP, WHILE, DO/LOOP, EXIT and CONTINUE.
DIM i AS Integer
DIM s AS Integer = 0
FOR i = 10 TO 0 STEP -3
    PRINT i; " ";
NEXT i
PRINT
FOR i = 1 TO 20
    IF i MOD 2 = 0 THEN CONTINUE FOR
    IF i > 11 THEN EXIT FOR
    s = s + i
NEXT i
PRINT s; " "; i
i = 0
WHILE i < 5
    i = i + 1
WEND
PRINT i
DO
    i = i - 1
LOOP UNTIL i = 2
PRINT i
DO WHILE i < 9
    i = i + 2
LOOP
PRINT i
DO
    i = i + 1
    IF i > 12 THEN EXIT DO
LOOP
PRINT i
DIM k AS UByte
FOR k = 5 TO 1
    PRINT "never"
NEXT k
PRINT k
