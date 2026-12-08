' Integer types: ranges and wrap-around on assignment.
DIM a AS UByte = 250
DIM b AS Byte = 120
DIM c AS UInteger = 65530
DIM d AS Integer = 32760
DIM e AS ULong = 4294967290
DIM f AS Long = 2147483640
a = a + 10
b = b + 10
c = c + 10
d = d + 10
e = e + 10
f = f + 10
PRINT a; " "; b; " "; c; " "; d
PRINT e; " "; f
DIM g AS UByte = 300
DIM h AS Byte = -129
PRINT g; " "; h
