' ON ... GOTO and ON ... GOSUB.
DIM n AS UByte = 2
ON n GOSUB one, two, three
PRINT "done"
END
one: PRINT "one": RETURN
two: PRINT "two": RETURN
three: PRINT "three": RETURN
