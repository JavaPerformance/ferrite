// expect: 63
// host: no
#include <limits.h>
int main(void)
{
    int a = INT_MAX, r = 0;
    a++;
    if (a == INT_MIN) r += 1;
    a = 200 * 200;                   /* 40000 wraps to -25536 */
    if (a == -25536) r += 2;
    if (-INT_MIN == INT_MIN) r += 4;
    if (INT_MIN / -1 == INT_MIN) r += 8;
    if ((short)70000L == 4464) r += 16;
    if ((signed char)200 == -56) r += 32;
    return r;
}
