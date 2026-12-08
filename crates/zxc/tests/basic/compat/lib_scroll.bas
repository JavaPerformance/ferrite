' A library include: scroll.bas (pixel scrolls of a window, also on
' whole bytes across).
#include <scroll.bas>
DIM i AS UInteger
CLS
FOR i = 0 TO 6143: POKE 16384 + i, (i * 37 + (i SHR 8) * 11) bAND 255: NEXT i
ScrollRight(0, 0, 255, 191)
ScrollLeft(3, 10, 77, 50)
ScrollRight(100, 60, 103, 90)
ScrollRight(101, 60, 102, 90)
ScrollLeft(50, 100, 50, 120)
ScrollUp(13, 20, 250, 70)
ScrollDown(17, 80, 140, 150)
ScrollUp(0, 0, 255, 191)
ScrollDown(0, 0, 255, 191)
ScrollUp(30, 150, 33, 150)
ScrollDown(40, 160, 40, 170)
ScrollLeftAligned(101, 90, 110, 110)
ScrollRightAligned(97, 30, 104, 60)
ScrollUpAligned(5, 100, 200, 140)
ScrollDownAligned(60, 2, 70, 40)
ScrollRight(110, 90, 90, 110)
ScrollUp(90, 110, 110, 90)
ScrollRightAligned(255, 100, 0, 100)
FOR i = 1 TO 20
    ScrollLeft(200, 0, 255, 191)
NEXT i
PRINT AT 0, 0; "scrolled"
FOR i = 1 TO 4
    ScrollDown(0, 168, 63, 191)
NEXT i
