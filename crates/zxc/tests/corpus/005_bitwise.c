// expect: 38459
// host: yes
#include <stdint.h>
uint8_t b8 = 0xA5;
uint16_t b16 = 0x1234;
uint32_t b32 = 0xDEADBEEFu;

int main(void)
{
    uint16_t h = 0;
    h ^= (uint8_t)(b8 & 0x0F);
    h ^= (uint8_t)(b8 | 0x5A) << 1;
    h ^= (uint8_t)(b8 ^ 0xFF) << 2;
    h ^= (uint8_t)~b8;
    h ^= (uint16_t)(b16 & 0xFF00);
    h ^= (uint16_t)(b16 | 0x8001);
    h = (uint16_t)(h + (uint16_t)(b16 ^ 0xFFFF));
    h = (uint16_t)(h + (uint16_t)~b16);
    h = (uint16_t)(h + (uint16_t)((b32 & 0xFFFF0000u) >> 16));
    h = (uint16_t)(h + (uint16_t)(b32 | 0x11));
    h = (uint16_t)(h + (uint16_t)((b32 ^ 0x12345678u) >> 8));
    h = (uint16_t)(h + (uint16_t)(~b32 >> 20));
    return h;
}
