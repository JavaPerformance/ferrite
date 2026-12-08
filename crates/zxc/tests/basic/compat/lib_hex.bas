' A library include: hex.bas (hex, hex16, hex8).
#include <hex.bas>
DIM a AS Long = -2
DIM i AS UByte
DIM s AS String
CLS
PRINT hex(255); " "; hex(65535)
PRINT hex(305419896); " "; hex(a)
PRINT hex16(4660); " "; hex16(65537); " "; hex16(-1)
PRINT hex8(171); " "; hex8(257); " "; hex8(0)
PRINT hex(3.7); " "; LEN(hex8(9))
FOR i = 0 TO 15
    s = s + hex8(i * 17)
NEXT i
PRINT s
