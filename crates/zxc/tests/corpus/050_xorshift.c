// expect: 65252
// host: yes
#include <stdint.h>
/* 16-bit xorshift (7, 9, 8) and a 32-bit xorshift (13, 17, 5). */
uint16_t xs16(uint16_t x) { x ^= (uint16_t)(x << 7); x ^= (uint16_t)(x >> 9); x ^= (uint16_t)(x << 8); return x; }
uint32_t xs32(uint32_t x) { x ^= x << 13; x ^= x >> 17; x ^= x << 5; return x; }

int main(void)
{
    uint16_t a = 1, h = 0;
    uint32_t b = 2463534242u;
    int i;
    for (i = 0; i < 1000; i++) {
        a = xs16(a);
        b = xs32(b);
        h = (uint16_t)(h ^ a ^ (uint16_t)b ^ (uint16_t)(b >> 16));
    }
    return h;
}
