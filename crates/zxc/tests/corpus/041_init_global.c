// expect: 1430
// host: yes
struct pt { int x, y; };
struct shape { char kind; struct pt pts[3]; int n; };

int a[8] = { 1, 2, 3 };
int b[] = { 5, 6, 7, 8, 9 };
int m[3][3] = { { 1 }, { 2, 3 }, 4, 5, 6 };
struct shape s1 = { 't', { { 0, 0 }, { 4, 0 }, { 0, 3 } }, 3 };
struct shape s2 = { 'l', 1, 2, 3, 4 };      /* brace elision */
struct pt pts[] = { { 1, 2 }, { 3, 4 }, [4] = { 9, 9 } };
int d[6] = { [1] = 10, [4] = 40, 50 };
struct pt dp = { .y = 7 };
char str[8] = "hi";
long big = 100000L;
unsigned char bytes[] = { 255, 256, -1 };

int main(void)
{
    int r = 0, i;
    for (i = 0; i < 8; i++) r += a[i];                 /* 6 */
    r += sizeof b / sizeof b[0];                        /* 11 */
    r += m[0][0] + m[0][2] + m[1][1] + m[2][0] + m[2][2] * 10;  /* 1+0+3+4+60 = 68 -> 79 */
    r += s1.pts[1].x * s1.pts[2].y + s1.n;             /* 15 -> 94 */
    r += s2.pts[0].x + s2.pts[1].y + s2.n;              /* 1 + 4 + 0 = 5 -> 99 */
    r += (int)(sizeof pts / sizeof pts[0]) * 100 + pts[4].x + pts[3].y; /* 500 + 9 -> 608 */
    r += d[1] + d[4] + d[5] + d[0];                     /* 100 -> 708 */
    r += dp.x + dp.y;                                   /* 715 */
    r += str[1] + str[2] + str[7];                      /* 'i' = 105 -> 820 */
    r += (int)(big / 1000);                             /* 920 */
    r += bytes[0] + bytes[1] + bytes[2];                /* 255 + 0 + 255 -> 1430 */
    return r;
}
