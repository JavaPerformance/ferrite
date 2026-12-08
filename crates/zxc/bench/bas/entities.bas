' Eight entities moved, bounced off the walls and tested pairwise for
' overlap for 100 frames: arrays of fields, signed bytes, SUBs.
' expect: 3164
DIM x(7) AS UByte
DIM y(7) AS UByte
DIM w(7) AS UByte
DIM h(7) AS UByte
DIM hits(7) AS UByte
DIM dx(7) AS Byte
DIM dy(7) AS Byte
DIM i, j AS UByte
DIM f, sum AS UInteger

SUB move(ByVal n AS UByte)
    DIM nx, ny AS Integer
    nx = CAST(Integer, x(n)) + dx(n)
    ny = CAST(Integer, y(n)) + dy(n)
    IF nx < 0 OR nx + w(n) > 255 THEN
        dx(n) = -dx(n)
        nx = CAST(Integer, x(n)) + dx(n)
    END IF
    IF ny < 0 OR ny + h(n) > 191 THEN
        dy(n) = -dy(n)
        ny = CAST(Integer, y(n)) + dy(n)
    END IF
    x(n) = nx
    y(n) = ny
END SUB

FUNCTION overlap(ByVal a AS UByte, ByVal b AS UByte) AS UByte
    IF CAST(UInteger, x(a)) >= CAST(UInteger, x(b)) + w(b) THEN RETURN 0
    IF CAST(UInteger, x(b)) >= CAST(UInteger, x(a)) + w(a) THEN RETURN 0
    IF CAST(UInteger, y(a)) >= CAST(UInteger, y(b)) + h(b) THEN RETURN 0
    IF CAST(UInteger, y(b)) >= CAST(UInteger, y(a)) + h(a) THEN RETURN 0
    RETURN 1
END FUNCTION

FOR i = 0 TO 7
    x(i) = i * 29 + 3
    y(i) = i * 21 + 5
    IF i bAND 1 THEN dx(i) = 3 ELSE dx(i) = -2
    IF i bAND 2 THEN dy(i) = 2 ELSE dy(i) = -3
    w(i) = 8 + (i bAND 3) * 4
    h(i) = 8 + (i bAND 1) * 8
NEXT i
POKE 23728, 1
FOR f = 1 TO 100
    FOR i = 0 TO 7
        move(i)
    NEXT i
    FOR i = 0 TO 6
        FOR j = i + 1 TO 7
            IF overlap(i, j) THEN
                hits(i) = hits(i) + 1
                hits(j) = hits(j) + 1
            END IF
        NEXT j
    NEXT i
NEXT f
POKE 23728, 2
sum = 0
FOR i = 0 TO 7
    sum = sum + x(i) + CAST(UInteger, y(i)) * 3 + CAST(UInteger, hits(i)) * 7
NEXT i
PRINT sum
