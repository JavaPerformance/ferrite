' A library include: sinclair.bas (attr, point, screen, alloc, input with
' pos and csrlin; no option changes).
#include <sinclair.bas>
#include <attr.bas>
DIM s AS String = "abcd"
DIM abc AS UByte = 1
DIM ABC AS UByte = 2
CLS
PRINT s(1 TO 2); " "; abc; ABC
DIM a(3) AS UByte => {1, 2, 3, 4}
PRINT a(1); a(2); a(3)
PRINT POINT(0, 0); ATTR(0, 0); SCREEN$(0, 0); "|"
PRINT AT 5, 3; "x";
PRINT pos(); csrlin()
SUB heap
    DIM p AS UInteger
    p = allocate(10)
    PRINT p > 0; memavail() > 100; maxavail() <= memavail()
    deallocate(p)
END SUB
heap()
