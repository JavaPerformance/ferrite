' CAST between the integer types, and USR of a routine's address.
DIM b AS Byte = -5
DIM u AS UByte
DIM w AS UInteger
DIM l AS Long
DIM r AS UInteger
u = CAST(UByte, b)
w = CAST(UInteger, b)
l = CAST(Long, b) * 1000
PRINT u; " "; w; " "; l
PRINT CAST(Byte, u + 100); " "; CAST(Integer, w); " "; CAST(UByte, w)
r = USR @seven
PRINT r
END

seven:
ASM
    ld bc,700
    ret
END ASM
