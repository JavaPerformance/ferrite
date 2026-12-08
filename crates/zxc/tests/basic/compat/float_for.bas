' M6 (B2): float for.
DIM f AS Float
DIM s AS Float = 0.1
DIM n AS UInteger
DIM m AS UInteger
DIM q AS UInteger
DIM e AS Float
n = 0
FOR f = 0 TO 1 STEP s
  n = n + 1
NEXT f
e = f
m = 0
FOR f = 1 TO 0 STEP -0.25
  m = m + 1
NEXT f
q = 0
FOR f = 0.5 TO 3
  q = q + 1
NEXT f
PRINT n; " "; e; " "; m; " "; f; " "; q
