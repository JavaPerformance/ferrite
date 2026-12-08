' IF in all its forms.
DIM n AS UByte
FOR n = 0 TO 4
    IF n = 0 THEN PRINT "zero";
    IF n = 1 THEN PRINT "one"; ELSE PRINT "-";
    IF n < 2 THEN
        PRINT "<2";
    ELSEIF n < 4 THEN
        PRINT "<4";
    ELSE
        PRINT ">=4";
    END IF
    IF n = 3 THEN PRINT "three": PRINT "!";
    PRINT
NEXT n
