// expect: 355
// host: yes
#define W 8
#define H 8
unsigned char grid[H][W], next[H][W];

int neighbours(int y, int x)
{
    int dy, dx, n = 0;
    for (dy = -1; dy <= 1; dy++)
        for (dx = -1; dx <= 1; dx++) {
            int yy = (y + dy + H) % H, xx = (x + dx + W) % W;
            if ((dy || dx) && grid[yy][xx]) n++;
        }
    return n;
}

int main(void)
{
    int gen, y, x, alive = 0;
    grid[1][2] = grid[2][3] = grid[3][1] = grid[3][2] = grid[3][3] = 1;   /* glider */
    grid[6][5] = grid[6][6] = grid[6][4] = 1;                             /* blinker */
    for (gen = 0; gen < 4; gen++) {
        for (y = 0; y < H; y++)
            for (x = 0; x < W; x++) {
                int n = neighbours(y, x);
                next[y][x] = grid[y][x] ? (n == 2 || n == 3) : n == 3;
            }
        for (y = 0; y < H; y++)
            for (x = 0; x < W; x++) grid[y][x] = next[y][x];
    }
    for (y = 0; y < H; y++)
        for (x = 0; x < W; x++)
            if (grid[y][x]) alive += y * W + x;
    return alive;
}
