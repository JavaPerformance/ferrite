' RND as a Float.
' differ: ignore r
RANDOMIZE 7
DIM r AS Float
r = RND
IF r >= 0 AND r < 1 THEN PRINT "ok"
