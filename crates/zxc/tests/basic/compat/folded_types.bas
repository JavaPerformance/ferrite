' M6 (B2): the types of folded constants (zxbc: an operator on constants
' gives a number typed by its value, Fixed for a fraction).
DIM n AS Integer = 0
DIM f1 AS Float
DIM f2 AS Float
DIM f3 AS Float
DIM f4 AS Float
DIM f5 AS Float
DIM f6 AS Float
DIM f7 AS Float
DIM f8 AS Float
f1 = SIN(200)
f2 = SIN(200) + n
f3 = -(SIN(200)) + n
f4 = PI / 7 + n
f5 = SQR(2) + n
f6 = ATN(44587) * n + 0.5
f7 = SIN(2e2) * 1000 + n
f8 = ABS(-0.3) + n
PRINT f1
PRINT f2
PRINT f3
PRINT f4
PRINT f5
PRINT f6
PRINT f7
PRINT f8
' ABS of a constant is a new number too; a maths function is Float.
PRINT LN(35.3) + n
PRINT ABS(LN(36)) + n
PRINT ABS(SIN(200)) + n
PRINT SIN(0.5) + n
PRINT ABS(PI) + n
PRINT ABS(LN(36))
' INT is a Long, also of an integer.
DIM b AS UByte = 150
DIM u AS UInteger = 60000
PRINT -(INT(b)); " "; INT(b) - 200; " "; INT(u) + 10000; " "; INT(b) * 1000
DIM g AS Float = -3.15
PRINT SGN(g) - INT(44688)
