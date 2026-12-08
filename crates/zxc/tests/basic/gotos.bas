' Line numbers, labels, GOTO and GOSUB.
10 DIM n AS UByte = 0
20 GOSUB 100
30 n = n + 1
40 IF n < 3 THEN GOTO 20
50 GOSUB show
60 GOTO done
100 PRINT "sub "; n
110 RETURN
show:
    PRINT "show "; n
    RETURN
done:
PRINT "end"
