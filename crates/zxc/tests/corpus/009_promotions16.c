// expect: 2047
// host: no
/* Integer promotions with a 16-bit int. */
int main(void)
{
    int r = 0;
    unsigned short us = 65535;
    unsigned char uc = 200;
    signed char sc = -1;
    if (us + 1 == 0) r += 1;            /* unsigned short -> unsigned int */
    if (uc + uc == 400) r += 2;         /* unsigned char -> int */
    if (-1 < 0u) ; else r += 4;         /* int -> unsigned int */
    if (-1L < 0u) r += 8;               /* unsigned int -> long */
    if (sc < uc) r += 16;
    if ((unsigned)sc == 65535u) r += 32;
    if (sizeof(uc + uc) == 2) r += 64;
    if (sizeof(us + 0L) == 4) r += 128;
    if (32767 + 1 < 0) r += 256;        /* wraps */
    if (40000 > 0 && sizeof(40000) == 4) r += 512; /* decimal 40000 is long */
    if (sizeof(0x8000) == 2 && 0x8000 > 0) r += 1024; /* hex 0x8000 is unsigned int */
    return r;
}
