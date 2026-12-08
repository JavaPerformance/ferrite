// blit.c's twin with the hand-written reference's algorithm (bench/asm/
// blit.asm): the screen address is worked out once and stepped a pixel
// row at a time (the high byte up one; at a character row's end the low
// byte up 32 and, within a third, the high byte back 8), instead of
// being rebuilt from y on every row. The same sprite, screen and result
// as blit.c: c/blit against c/blit_step is the algorithm's share of the
// gap to the asm, c/blit_step against asm/blit the compiler's.
// expect: 7400
// twin: blit
#define MARK(n) (*(volatile unsigned char *)23728 = (n))

unsigned char sprite[16 * 6];

void blit(const unsigned char *s, unsigned char col, unsigned char y)
{
    unsigned char r, k, hi, lo;
    hi = 0x40 | (y & 7) | ((y >> 3) & 0x18);
    lo = ((y << 2) & 0xE0) | col;
    for (r = 0; r < 16; r++) {
        unsigned char *p = (unsigned char *)(((unsigned)hi << 8) | lo);
        for (k = 0; k < 3; k++) {
            *p = (*p & s[0]) | s[1];
            p++;
            s += 2;
        }
        if ((++hi & 7) == 0) {
            lo += 32;
            if (lo >= 32) // no carry: the same third
                hi -= 8;
        }
    }
}

int main(void)
{
    unsigned i, sum = 0;
    unsigned char c, y;
    for (i = 0; i < 16 * 6; i += 2) {
        sprite[i] = 0xF0 ^ (unsigned char)i;
        sprite[i + 1] = (unsigned char)(i * 7) & ~sprite[i];
    }
    for (i = 0x4000; i < 0x5800; i++)
        *(unsigned char *)i = (unsigned char)i;
    MARK(1);
    for (y = 0; y < 176; y += 24)
        for (c = 0; c < 29; c += 2)
            blit(sprite, c, y);
    MARK(2);
    for (i = 0x4000; i < 0x5800; i += 3)
        sum += *(unsigned char *)i;
    return sum;
}
