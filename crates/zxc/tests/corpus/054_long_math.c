// expect: 14988
// host: yes
#include <stdint.h>
int32_t isqrt(int32_t n)
{
    int32_t x = n, y = (x + 1) / 2;
    while (y < x) { x = y; y = (x + n / x) / 2; }
    return x;
}

uint32_t powmod(uint32_t b, uint32_t e, uint32_t m)
{
    uint32_t r = 1;
    b %= m;
    while (e) {
        if (e & 1) r = r * b % m;
        b = b * b % m;
        e >>= 1;
    }
    return r;
}

int main(void)
{
    int32_t s = isqrt(2000000000) + isqrt(65536) + isqrt(99);
    uint32_t p = powmod(7, 560, 561) + powmod(3, 200, 50000);
    return (int)(s % 30000) + (int)(p % 1000);
}
