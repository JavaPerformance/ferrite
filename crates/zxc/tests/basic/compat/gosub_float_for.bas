' M6 (B2): gosub float for.
DIM f AS Float
DIM k AS UByte = 3
GOSUB one
FOR f = 0 TO k STEP 0.5
GOSUB one
NEXT f
END
one: PRINT f;" ";: RETURN
