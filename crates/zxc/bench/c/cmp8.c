// 8-bit compares (M7.1, Saltglass): int8_t against constants and each
// other (a bearing in the window), uint8_t ranges.
// expect: 7659
#include <stdint.h>
#define MARK(n) (*(volatile unsigned char *)23728 = (n))

volatile uint8_t seed = 77;

int main(void)
{
    uint16_t hits = 0, wide = 0, low = 0, rng = 0;
    uint8_t h = seed;
    int8_t yaw = 3;
    MARK(1);
    for (uint16_t n = 0; n < 1000; n++) {
        int8_t rel = (int8_t)(h - yaw);
        if (rel > -24 && rel < 24)
            hits++;
        else if (rel <= -96 || rel >= 96)
            wide++;
        if (rel < yaw)
            low++;
        uint8_t k = h & 0x7F;
        if (k > 20 && k < 100)
            rng++;
        h = h * 5 + 1;
        yaw += 7;
    }
    MARK(2);
    return hits + wide * 3 + low * 5 + rng * 7;
}
