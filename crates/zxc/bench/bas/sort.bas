' Insertion sort of 200 bytes and shell sort of 300 words: compares,
' swaps, indexing.
' expect: 48118
DIM a(199) AS UByte
DIM w(299) AS UInteger
DIM i, j, gap, s, t, sum AS UInteger
DIM x AS UByte
s = 7
FOR i = 0 TO 199
    s = s * 75 + 74
    a(i) = s SHR 8
NEXT i
s = 12345
FOR i = 0 TO 299
    s = s * 25173 + 13849
    w(i) = s
NEXT i
POKE 23728, 1
FOR i = 1 TO 199
    x = a(i)
    j = i
    WHILE j > 0
        IF a(j - 1) <= x THEN EXIT WHILE
        a(j) = a(j - 1)
        j = j - 1
    WEND
    a(j) = x
NEXT i
gap = 150
WHILE gap > 0
    FOR i = gap TO 299
        t = w(i)
        j = i
        WHILE j >= gap
            IF w(j - gap) <= t THEN EXIT WHILE
            w(j) = w(j - gap)
            j = j - gap
        WEND
        w(j) = t
    NEXT i
    gap = gap / 2
WEND
POKE 23728, 2
sum = 0
FOR i = 0 TO 199
    sum = sum + a(i) * (i + 1)
NEXT i
FOR i = 1 TO 299
    IF w(i) >= w(i - 1) THEN sum = sum + 1
NEXT i
PRINT sum
