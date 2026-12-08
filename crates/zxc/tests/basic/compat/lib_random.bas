' A library include: random.bas (randomLimit, randInt, randFixed; the
' numbers differ between compilers: they stay in locals and only their
' ranges are checked).
#include <random.bas>
SUB test
    DIM i AS UInteger
    DIM r AS UByte
    DIM ok AS UByte = 1
    DIM seen AS UInteger
    DIM f AS Fixed
    DIM u, v AS ULong
    RANDOMIZE 7
    FOR i = 1 TO 500
        r = randomLimit(9)
        IF r > 9 THEN ok = 0
        seen = seen bOR (1 SHL r)
        IF randomLimit(0) <> 0 THEN ok = 0
        r = randomLimit(1)
        IF r > 1 THEN ok = 0
    NEXT i
    PRINT ok; " "; seen
    FOR i = 1 TO 50
        f = randFixed()
        IF f < -32768 OR f >= 32768 THEN ok = 0
    NEXT i
    RANDOMIZE 5
    u = randInt()
    RANDOMIZE 5
    v = randInt()
    PRINT ok; " "; u = v
END SUB
CLS
test()
