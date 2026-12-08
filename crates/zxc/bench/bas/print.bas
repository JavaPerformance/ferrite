' PRINT throughput: text and numbers with AT, 60 times.
' expect: 65476
DIM i AS UInteger
POKE 23728, 1
FOR i = 0 TO 59
    PRINT AT i MOD 22, 0; "SCORE "; i * 37; " HI "; 65535 - i; "   "
NEXT i
POKE 23728, 2
PRINT AT 23, 0; 65535 - 59
