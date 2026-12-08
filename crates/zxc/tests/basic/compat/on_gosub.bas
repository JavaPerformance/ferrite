' M6 (B2): on gosub.
DIM n AS UByte = 1
DIM k AS Integer
ON n GOSUB one, two, three
n = 5
ON n GOSUB one, two, three
n = 0
ON n GOTO one2, two2
one2: PRINT "one2"
two2: PRINT "two2"
FOR k = -1 TO 4
ON k GOSUB one, two, three
NEXT k
n = 2
ON n GOTO one3, two3
one3: PRINT "one3"
two3: PRINT "two3"
END
one: PRINT "one": RETURN
two: PRINT "two": RETURN
three: PRINT "three": RETURN
