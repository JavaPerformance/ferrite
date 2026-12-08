' A 32x22 tile map redrawn three times through 8x8 glyphs: nested
' loops, table lookups, the screen's character rows.
' expect: 12826
DIM map(21, 31) AS UByte
DIM glyphs(127) AS UByte
DIM r, c, k AS UByte
DIM i, g, rowad, p, sum AS UInteger
FOR i = 0 TO 127
    glyphs(i) = i * 37 + 11
NEXT i
FOR r = 0 TO 21
    FOR c = 0 TO 31
        map(r, c) = (r * 3 + c) bAND 15
    NEXT c
NEXT r
POKE 23728, 1
FOR i = 1 TO 3
    FOR r = 0 TO 21
        rowad = 16384 bOR (CAST(UInteger, r bAND 24) SHL 8) bOR (CAST(UInteger, r bAND 7) SHL 5)
        FOR c = 0 TO 31
            g = CAST(UInteger, map(r, c)) * 8
            p = rowad + c
            FOR k = 0 TO 7
                POKE p, glyphs(g + k)
                p = p + 256
            NEXT k
        NEXT c
    NEXT r
NEXT i
POKE 23728, 2
sum = 0
FOR i = 16384 TO 22527 STEP 5
    sum = sum + PEEK(i)
NEXT i
PRINT AT 23, 0; sum
