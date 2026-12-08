// Shifts by constants (M7.1, Saltglass): 16-bit signed and unsigned
// right shifts by 1-9, left shifts, 8-bit shifts, as in fixed-point
// projection and the radar.
// expect: 26661
#include <stdint.h>
#define MARK(n) (*(volatile unsigned char *)23728 = (n))

volatile int16_t vs = -12345;
volatile uint16_t vu = 54321;
volatile uint8_t vb = 201;
volatile int8_t vc = -77;

int main(void)
{
    uint16_t s = 0;
    int16_t a = vs;
    uint16_t u = vu;
    uint8_t b = vb;
    int8_t c = vc;
    MARK(1);
    for (uint16_t n = 0; n < 300; n++) {
        s += (uint16_t)(a >> 1) + (uint16_t)(a >> 2) + (uint16_t)(a >> 3) + (uint16_t)(a >> 4) + (uint16_t)(a >> 6) + (uint16_t)(a >> 9);
        s += (u >> 3) + (u >> 5) + (u >> 7) + (u << 3) + (u << 5);
        s += (uint8_t)(b >> 3) + (uint8_t)(b << 2) + (uint8_t)(c >> 2);
        a += 37;
        u -= 91;
        b += 3;
        c += 5;
    }
    MARK(2);
    return s;
}
