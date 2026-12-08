' Loop forms: LOOP WHILE, END WHILE, CONTINUE and EXIT of every kind.
DIM i AS UByte = 0
DIM n AS UInteger = 0
DO
    i = i + 1
    IF i = 3 THEN CONTINUE DO
    n = n + i
LOOP WHILE i < 6
PRINT i; " "; n
WHILE i > 0
    i = i - 1
    IF i = 4 THEN CONTINUE WHILE
    IF i = 2 THEN EXIT WHILE
    PRINT i;
END WHILE
PRINT
DO UNTIL i = 7
    i = i + 1
LOOP
PRINT i
DIM j AS Byte
FOR j = -3 TO 3 STEP 2
    PRINT j;
NEXT j
PRINT
DIM s AS Integer = 2
DIM k AS Integer
FOR k = 10 TO 1 STEP -s
    PRINT k;
NEXT k
PRINT
FOR i = 1 TO 2
    FOR j = 1 TO 3
        IF j = 2 THEN EXIT FOR
        PRINT i; j; " ";
    NEXT j
NEXT i
PRINT
