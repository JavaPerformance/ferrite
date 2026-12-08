// Text output: characters drawn from the ROM font into the bitmap,
// a line at a time, with a cursor and wrapping (print throughput).
// expect: 12026
#define MARK(n) (*(volatile unsigned char *)23728 = (n))

unsigned char cx, cy;

static void putc8(unsigned char c)
{
    const unsigned char *g = (const unsigned char *)0x3C00 + c * 8;
    unsigned char *p = (unsigned char *)(0x4000 | ((unsigned)(cy & 0x18) << 8) | ((unsigned)(cy & 7) << 5) | cx);
    unsigned char k;
    for (k = 0; k < 8; k++) {
        *p = *g++;
        p += 256;
    }
    if (++cx == 32) {
        cx = 0;
        if (++cy == 24)
            cy = 0;
    }
}

static void puts8(const char *s)
{
    while (*s)
        putc8(*s++);
}

static void putu(unsigned v)
{
    char buf[6];
    char *p = buf + 5;
    *p = 0;
    do {
        *--p = '0' + v % 10;
        v /= 10;
    } while (v);
    puts8(p);
}

int main(void)
{
    unsigned i, sum = 0;
    MARK(1);
    for (i = 0; i < 60; i++) {
        puts8("SCORE ");
        putu(i * 37);
        puts8(" HI ");
        putu(65535u - i);
    }
    MARK(2);
    for (i = 0x4000; i < 0x5800; i += 3)
        sum += *(unsigned char *)i;
    return sum + cx + cy;
}
