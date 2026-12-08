// expect: 13512
// host: yes
#include <stdbool.h>
bool is_odd(int x) { return x & 1; }
_Bool g = 42;

int main(void)
{
    bool b = 256;
    _Bool c = 0;
    int r = 0, i;
    r += b;                 /* 1 */
    r += g * 10;            /* 11 */
    c = 7 == 7 ? 1 : 0;
    for (i = 0; i < 10; i++)
        r += is_odd(i) * 100;   /* 511 */
    b = 0;
    b--;                    /* -1 -> true */
    r += b * 1000;          /* 1511 */
    b++;                    /* 2 -> true */
    r += b * 2000;          /* 3511 */
    r += (bool)(r & 0x100) * 10000;
    return r + c;
}
