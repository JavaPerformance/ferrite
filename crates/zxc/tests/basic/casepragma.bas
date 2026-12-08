#pragma case_insensitive = true
' Identifiers in any case are the same (zxbc still wants NEXT to
' repeat the FOR variable's spelling).
DIM Total AS UInteger
DIM i AS UByte
FOR I = 1 TO 4
    TOTAL = total + i
NEXT I
PRINT Total
