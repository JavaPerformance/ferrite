// expect: 511
// host: no
/* Division by zero follows the IR rules: udiv -> all ones, urem -> x,
   sdiv -> -1 or 1 by the sign of x, srem -> x; INT_MIN / -1 wraps. */
#include <limits.h>
int zero;

int main(void)
{
    int r = 0;
    unsigned u = 1234;
    int s = 77, n = -77, m = INT_MIN, mo = -1;
    long l = 5;
    if (u / (unsigned)zero == 0xFFFFu) r += 1;
    if (u % (unsigned)zero == 1234) r += 2;
    if (s / zero == -1) r += 4;
    if (n / zero == 1) r += 8;
    if (n % zero == -77) r += 16;
    if (m / mo == INT_MIN) r += 32;
    if (m % mo == 0) r += 64;
    if (l / zero == -1L) r += 128;
    if ((unsigned char)200 / (unsigned char)zero == -1) r += 256; /* promoted to int: sdiv 200/0 = -1 */
    return r;
}
