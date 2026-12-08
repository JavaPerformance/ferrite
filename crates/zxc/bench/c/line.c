// Bresenham lines plotted into the screen bitmap: branches, signed
// arithmetic, screen address arithmetic. Returns a checksum of the
// bitmap's top third.
// expect: 54817
#define MARK(n) (*(volatile unsigned char *)23728 = (n))

static const unsigned char bit[8] = {128, 64, 32, 16, 8, 4, 2, 1};

static void plot(unsigned char x, unsigned char y)
{
    unsigned char *p = (unsigned char *)(0x4000 | ((unsigned)(y & 0xC0) << 5) | ((unsigned)(y & 7) << 8)
                                         | ((unsigned)(y & 0x38) << 2) | (x >> 3));
    *p |= bit[x & 7];
}

static int iabs(int v)
{
    return v < 0 ? -v : v;
}

void line(int x0, int y0, int x1, int y1)
{
    int dx = iabs(x1 - x0), sx = x0 < x1 ? 1 : -1;
    int dy = -iabs(y1 - y0), sy = y0 < y1 ? 1 : -1;
    int err = dx + dy, e2;
    for (;;) {
        plot(x0, y0);
        if (x0 == x1 && y0 == y1)
            break;
        e2 = 2 * err;
        if (e2 >= dy) {
            err += dy;
            x0 += sx;
        }
        if (e2 <= dx) {
            err += dx;
            y0 += sy;
        }
    }
}

int main(void)
{
    int i;
    unsigned sum = 0;
    unsigned char *p;
    for (p = (unsigned char *)0x4000; p < (unsigned char *)0x5800; p++)
        *p = 0;
    MARK(1);
    for (i = 0; i < 256; i += 16) {
        line(128, 96, i, 0);
        line(128, 96, i, 191);
    }
    for (i = 0; i < 192; i += 16) {
        line(128, 96, 0, i);
        line(128, 96, 255, i);
    }
    MARK(2);
    for (p = (unsigned char *)0x4000; p < (unsigned char *)0x4800; p++)
        sum += *p;
    return sum;
}
