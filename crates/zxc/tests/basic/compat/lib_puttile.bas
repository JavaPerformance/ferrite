' A library include: puttile.bas (2 x 2 character tiles with attributes).
#include <puttile.bas>
DIM i AS UInteger
CLS
FOR i = 0 TO 35: POKE 50000 + i, (i * 91 + 3) bAND 255: NEXT i
FOR i = 0 TO 31: POKE 50100 + i, PEEK(15616 + 264 + i): NEXT i
FOR i = 0 TO 3: POKE 50132 + i, 40 + i: NEXT i
putTile(2, 3, 50000)
putTile(0, 0, 50100)
putTile(30, 21, 50000)
putTile(0, 7, 50100)
FOR i = 0 TO 7
    putTile(4 + i * 3, 12, 50000 + i)
NEXT i
PRINT AT 18, 0; "tiles"
