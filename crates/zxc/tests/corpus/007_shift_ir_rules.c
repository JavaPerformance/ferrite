// expect: 63
// host: no
/* Shift counts >= the width follow the IR rules (0, or the sign for >>). */
int sh(int x, int n) { return x << n; }
int sr(int x, int n) { return x >> n; }
unsigned ur(unsigned x, int n) { return x >> n; }
long lsh(long x, int n) { return x << n; }

int main(void)
{
    int r = 0;
    if (sh(1, 16) == 0) r += 1;
    if (sr(-5, 20) == -1) r += 2;
    if (sr(5, 20) == 0) r += 4;
    if (ur(0x8000u, 16) == 0) r += 8;
    if (lsh(1L, 32) == 0) r += 16;
    if (sh(1, 15) == -32768) r += 32;
    return r;
}
