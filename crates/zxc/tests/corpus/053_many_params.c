// expect: 14356
// host: yes
#include <stdint.h>
int16_t f4(int8_t a, int16_t b, int32_t c, uint8_t d) { return (int16_t)(a + b + (int16_t)(c >> 8) + d); }
int32_t f5(int32_t a, int8_t b, int16_t *c, uint16_t d, int8_t e) { *c += e; return a * b + d - e; }
uint16_t f6(uint8_t a, uint8_t b, uint16_t c, int32_t d, const char *s, int16_t e)
{
    return (uint16_t)(a * b + c + (uint16_t)d + s[e] + e);
}

int main(void)
{
    int16_t k = 5;
    int32_t r5 = f5(100000, -3, &k, 7, 2);
    uint16_t h = 0;
    h = (uint16_t)(h * 31u + (uint16_t)f4(-5, 1000, 70000, 200));
    h = (uint16_t)(h * 31u + (uint16_t)r5 + (uint16_t)(r5 >> 16));
    h = (uint16_t)(h * 31u + (uint16_t)k);
    h = (uint16_t)(h * 31u + f6(10, 20, 300, -1, "params", 3));
    return h;
}
