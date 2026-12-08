// expect: 51321
// host: yes
#include <stdint.h>
uint8_t u8 = 0x81;
int8_t s8 = -64;
uint16_t u16 = 0x8421;
int16_t s16 = -1000;
uint32_t u32 = 0x80000001u;
int32_t s32 = -100000;

int main(void)
{
    uint16_t h = 0;
    int k;
    for (k = 0; k < 8; k++) {
        h = (uint16_t)(h * 3u + (uint8_t)(u8 << k) + (uint8_t)(u8 >> k));
        h = (uint16_t)(h * 3u + (uint8_t)(s8 >> k));
    }
    for (k = 0; k < 16; k++) {
        h = (uint16_t)(h * 3u + (uint16_t)(u16 << k) + (uint16_t)(u16 >> k));
        h = (uint16_t)(h * 3u + (uint16_t)(s16 >> k));
    }
    for (k = 0; k < 32; k += 3) {
        h = (uint16_t)(h * 3u + (uint16_t)(u32 << k) + (uint16_t)(u32 >> k));
        h = (uint16_t)(h * 3u + (uint16_t)(s32 >> k) + (uint16_t)((uint32_t)(s32 >> k) >> 16));
    }
    return h;
}
