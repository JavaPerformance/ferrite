' RANDOMIZE and RND scaled to integers (the numbers differ between
' compilers: only their range is checked).
SUB check
    DIM i AS UByte
    DIM r AS UByte
    DIM ok AS UByte = 1
    FOR i = 1 TO 50
        r = INT(RND * 10)
        IF r > 9 THEN ok = 0
    NEXT i
    PRINT ok
END SUB
RANDOMIZE 1
check
