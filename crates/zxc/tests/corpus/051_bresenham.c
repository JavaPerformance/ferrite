// expect: 2797
// host: yes
unsigned char screen[32][32];

void line(int x0, int y0, int x1, int y1)
{
    int dx = x1 > x0 ? x1 - x0 : x0 - x1, sx = x0 < x1 ? 1 : -1;
    int dy = y1 > y0 ? y0 - y1 : y1 - y0, sy = y0 < y1 ? 1 : -1;
    int err = dx + dy, e2;
    for (;;) {
        screen[y0][x0]++;
        if (x0 == x1 && y0 == y1) break;
        e2 = 2 * err;
        if (e2 >= dy) { err += dy; x0 += sx; }
        if (e2 <= dx) { err += dx; y0 += sy; }
    }
}

int main(void)
{
    int i, x, y, h = 0;
    for (i = 0; i < 32; i += 3) {
        line(0, i, 31, 31 - i);
        line(i, 0, 31 - i, 31);
    }
    for (y = 0; y < 32; y++)
        for (x = 0; x < 32; x++)
            h = (h * 3 + screen[y][x] * (x + 1)) % 10007;
    return h;
}
