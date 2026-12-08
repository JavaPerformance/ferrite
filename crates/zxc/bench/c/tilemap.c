// A 32x22 tile map redrawn through 8x8 glyphs (character cells of the
// bitmap): nested loops, table lookups, the screen's character rows.
// expect: 12826
#define MARK(n) (*(volatile unsigned char *)23728 = (n))

unsigned char map[22][32];
unsigned char glyphs[16 * 8];

void redraw(void)
{
    unsigned char row, col, k;
    for (row = 0; row < 22; row++) {
        unsigned char *line = (unsigned char *)(0x4000 | ((unsigned)(row & 0x18) << 8) | ((unsigned)(row & 7) << 5));
        for (col = 0; col < 32; col++) {
            const unsigned char *g = glyphs + map[row][col] * 8;
            unsigned char *p = line + col;
            for (k = 0; k < 8; k++) {
                *p = *g++;
                p += 256;
            }
        }
    }
}

int main(void)
{
    unsigned i, sum = 0;
    unsigned char r, c;
    for (i = 0; i < 16 * 8; i++)
        glyphs[i] = (unsigned char)(i * 37 + 11);
    for (r = 0; r < 22; r++)
        for (c = 0; c < 32; c++)
            map[r][c] = (r * 3 + c) & 15;
    MARK(1);
    for (i = 0; i < 3; i++)
        redraw();
    MARK(2);
    for (i = 0x4000; i < 0x5800; i += 5)
        sum += *(unsigned char *)i;
    return sum;
}
