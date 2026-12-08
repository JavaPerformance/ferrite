' Sieve of Eratosthenes over 8191 byte flags: arrays, nested loops,
' a 16-bit stride.
' expect: 1899
DIM flags(8190) AS UByte
DIM i, k, prime, count AS UInteger
POKE 23728, 1
count = 0
FOR i = 0 TO 8190
    flags(i) = 1
NEXT i
FOR i = 0 TO 8190
    IF flags(i) THEN
        prime = i + i + 3
        k = i + prime
        WHILE k <= 8190
            flags(k) = 0
            k = k + prime
        WEND
        count = count + 1
    END IF
NEXT i
POKE 23728, 2
PRINT count
