' Bresenham lines plotted into the screen bitmap with POKE: SUBs,
' signed arithmetic, screen address arithmetic.
' expect: 54817
DIM bits(7) AS UByte => {128, 64, 32, 16, 8, 4, 2, 1}
DIM i AS Integer
DIM sum, p AS UInteger

SUB pset(ByVal x AS UByte, ByVal y AS UByte)
    DIM a AS UInteger
    a = 16384 bOR (CAST(UInteger, y bAND 192) SHL 5) bOR (CAST(UInteger, y bAND 7) SHL 8)
    a = a bOR (CAST(UInteger, y bAND 56) SHL 2) bOR (x SHR 3)
    POKE a, PEEK(a) bOR bits(x bAND 7)
END SUB

SUB drawline(ByVal x0 AS Integer, ByVal y0 AS Integer, ByVal x1 AS Integer, ByVal y1 AS Integer)
    DIM dx, dy, sx, sy, er, e2 AS Integer
    dx = x1 - x0
    sx = 1
    IF dx < 0 THEN dx = -dx: sx = -1
    dy = y1 - y0
    sy = 1
    IF dy < 0 THEN dy = -dy: sy = -1
    dy = -dy
    er = dx + dy
    DO
        pset(x0, y0)
        IF x0 = x1 AND y0 = y1 THEN EXIT DO
        e2 = 2 * er
        IF e2 >= dy THEN er = er + dy: x0 = x0 + sx
        IF e2 <= dx THEN er = er + dx: y0 = y0 + sy
    LOOP
END SUB

FOR p = 16384 TO 22527
    POKE p, 0
NEXT p
POKE 23728, 1
FOR i = 0 TO 255 STEP 16
    drawline(128, 96, i, 0)
    drawline(128, 96, i, 191)
NEXT i
FOR i = 0 TO 191 STEP 16
    drawline(128, 96, 0, i)
    drawline(128, 96, 255, i)
NEXT i
POKE 23728, 2
sum = 0
FOR p = 16384 TO 18431
    sum = sum + PEEK(p)
NEXT p
PRINT AT 23, 0; sum
