// Masked 16x16 sprite blit (three bytes a row, mask and graphics
// interleaved, pre-shifted) at character columns: pointer walking,
// screen row stepping.
// expect: 7400
#define MARK(n) (*(volatile unsigned char *)23728 = (n))

unsigned char sprite[16 * 6];

void blit(const unsigned char *s, unsigned char col, unsigned char y)
{
    unsigned char r, k;
    for (r = 0; r < 16; r++, y++) {
        unsigned char *p = (unsigned char *)(0x4000 | ((unsigned)(y & 0xC0) << 5) | ((unsigned)(y & 7) << 8)
                                             | ((unsigned)(y & 0x38) << 2) | col);
        for (k = 0; k < 3; k++) {
            *p = (*p & s[0]) | s[1];
            p++;
            s += 2;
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
