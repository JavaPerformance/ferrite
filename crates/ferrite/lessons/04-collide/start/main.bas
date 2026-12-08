' Lesson 4: collisions. Pixel positions: x across (0-255), y down (0-191).
DIM px AS UByte = 120                     ' the player
DIM py AS UByte = 160
DIM rx AS UByte = 124                     ' the rock
DIM ry AS UByte = 0

' 1 when the 8x8 boxes at (ax, ay) and (bx, by) overlap, 0 when not.
FUNCTION hit(ax AS UByte, ay AS UByte, bx AS UByte, by AS UByte) AS UByte
    DIM dx, dy AS UByte
    ' Your lines here: dx, dy, and RETURN 1 when both are less than 8.
    RETURN 0
END FUNCTION

CLS
PRINT AT py / 8, px / 8; "A"
DO
    ASM
        halt
    END ASM
    PRINT AT ry / 8, rx / 8; " "
    ry = ry + 2
    IF ry > 184 THEN ry = 0
    PRINT AT ry / 8, rx / 8; "*"
    IF hit(px, py, rx, ry) THEN BORDER 2 ELSE BORDER 7
LOOP
