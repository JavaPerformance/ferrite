' A library include: alloc.bas (allocate, callocate, reallocate,
' deallocate, memavail, maxavail; the addresses and sizes are each
' heap's own, so they stay in locals and only what they mean is printed:
' once everything is given back, at least as much is free as at first).
#include <alloc.bas>
SUB test
    DIM a, b, c, d AS UInteger
    DIM m0, m1 AS UInteger
    DIM i AS UInteger
    DIM ok AS UByte = 1
    m0 = memavail()
    PRINT m0 > 4000; " "; maxavail() = m0
    a = allocate(100)
    m1 = memavail()
    PRINT a <> 0; " "; m1 < m0 - 99; " "; m1 > m0 - 120
    b = allocate(1)
    c = callocate(10)
    FOR i = 0 TO 9: IF PEEK(c + i) <> 0 THEN ok = 0
    NEXT i
    FOR i = 0 TO 99: POKE a + i, i: NEXT i
    POKE b, 77
    PRINT ok; " "; b <> a; " "; c <> b; " "; PEEK b
    deallocate(b)
    a = reallocate(a, 200)
    FOR i = 0 TO 99: IF PEEK(a + i) <> i THEN ok = 0
    NEXT i
    PRINT ok; " "; a <> 0
    d = allocate(60000)
    PRINT d; " "; PEEK(a + 50)
    deallocate(a)
    deallocate(c)
    PRINT memavail() >= m0; " "; maxavail() >= m0
    a = reallocate(0, 10)
    PRINT a <> 0
    deallocate(a)
    PRINT memavail() >= m0
    ' A block that cannot grow is given back (as zxbc's is).
    a = allocate(100)
    PRINT reallocate(a, 60000); " "; memavail() >= m0
END SUB
CLS
test()
