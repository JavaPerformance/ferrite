' A library include: memcopy.bas (MemCopy, MemMove, MemSet).
#include <memcopy.bas>
DIM i AS UInteger
DIM k AS UByte
DIM src AS UInteger = 50000
SUB show
    DIM j AS UInteger
    FOR j = 0 TO 9: PRINT PEEK(src + j); " ";: NEXT j
    PRINT
END SUB
SUB fill
    DIM j AS UInteger
    FOR j = 0 TO 9: POKE src + j, j + 1: NEXT j
END SUB
CLS
fill()
MemCopy(src, src + 2, 5): show()
fill()
MemMove(src, src + 2, 5): show()
fill()
MemMove(src + 2, src, 5): show()
fill()
MemSet(src + 1, 77, 3): show()
fill()
MemSet(src + 1, 300, 1): MemMove(src + 5, src + 5, 3): MemCopy(src + 5, src + 5, 3): show()
FOR k = 0 TO 9
    MemSet(src + k, k * 3, 1)
    MemCopy(src + k, src + 20 + k, 1)
NEXT k
FOR i = 20 TO 29: PRINT PEEK(src + i); " ";: NEXT i
PRINT
MemCopy(15616 + 33 * 8, 16384 + 4096 + 32 * 7, 8)
