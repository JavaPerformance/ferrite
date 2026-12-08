' Byte arithmetic: division, MOD, shifts and comparisons at 8 bits.
DIM a AS Byte = -100
DIM b AS Byte = 7
DIM u AS UByte = 250
DIM v AS UByte = 9
PRINT a / b; " "; a MOD b; " "; a * b; " "; a - b; " "; a + b
PRINT u / v; " "; u MOD v; " "; u * v; " "; u - v; " "; u + v
PRINT a SHR 1; " "; a SHL 1; " "; u SHR 3; " "; u SHL 2
PRINT a < b; a > b; u < v; u > v; a = -100
DIM c AS Byte
c = a / 3
PRINT c; " "; -a; " "; -u
