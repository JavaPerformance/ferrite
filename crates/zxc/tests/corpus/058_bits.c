// expect: 19248
// host: yes
#include <stdint.h>
int popcount(uint16_t x) { int n = 0; while (x) { x &= (uint16_t)(x - 1); n++; } return n; }
int parity(uint32_t x) { x ^= x >> 16; x ^= x >> 8; x ^= x >> 4; x ^= x >> 2; x ^= x >> 1; return (int)(x & 1); }
uint8_t rev8(uint8_t b)
{
    b = (uint8_t)((b & 0xF0) >> 4 | (b & 0x0F) << 4);
    b = (uint8_t)((b & 0xCC) >> 2 | (b & 0x33) << 2);
    b = (uint8_t)((b & 0xAA) >> 1 | (b & 0x55) << 1);
    return b;
}
int clz16(uint16_t x) { int n = 0; if (!x) return 16; while (!(x & 0x8000u)) { x = (uint16_t)(x << 1); n++; } return n; }

int main(void)
{
    int r = 0, i;
    for (i = 0; i < 256; i++) r += popcount((uint16_t)(i * 257));
    r += parity(0x12345678u) * 10000;
    r += rev8(0x13) + clz16(0x0100) * 1000;
    return r;
}
