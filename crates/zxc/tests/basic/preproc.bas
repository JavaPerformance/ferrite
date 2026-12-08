#define SIZE 4
#define SQUARE(x) ((x) * (x))
#ifdef SIZE
DIM a AS UByte = SQUARE(SIZE)
#else
DIM a AS UByte = 0
#endif
#if SIZE > 3
PRINT "big "; a
#else
PRINT "small"
#endif
#ifndef NOPE
PRINT "no nope"
#endif
