' A library include: winscroll.bas (a window of cells scrolled by a cell,
' pixels and attributes).
#include <winscroll.bas>
DIM r, c AS UByte
CLS
FOR r = 0 TO 11
    FOR c = 0 TO 15
        PRINT AT r, c; PAPER (r + c) MOD 8; INK 9; CHR$(65 + (r * 16 + c) MOD 58);
    NEXT c
NEXT r
WinScrollRight(2, 3, 4, 2)
WinScrollLeft(4, 3, 4, 2)
WinScrollUp(6, 3, 4, 3)
WinScrollDown(8, 8, 5, 3)
WinScrollLeft(0, 12, 1, 2)
WinScrollUp(0, 14, 2, 1)
FOR r = 1 TO 3
    WinScrollRight(0, 0, 16, 1)
    WinScrollDown(13, 0, 32, 10)
NEXT r
PRINT AT 20, 0; "done"
