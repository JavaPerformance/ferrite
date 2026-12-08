// expect: 29845
// host: yes
#include <stdint.h>
int8_t a8[4] = { -128, -1, 0, 127 };
uint8_t u8[4] = { 0, 1, 128, 255 };
int16_t a16[4] = { -32768, -1, 0, 32767 };
uint16_t u16[4] = { 0, 1, 32768u, 65535u };
int32_t a32[4] = { -2147483647 - 1, -1, 0, 2147483647 };
uint32_t u32[4] = { 0, 1, 2147483648u, 4294967295u };

int main(void)
{
    uint16_t h = 0;
    int i, j;
    for (i = 0; i < 4; i++)
        for (j = 0; j < 4; j++) {
            h = (uint16_t)(h * 2u + (a8[i] < a8[j]) + (u8[i] <= u8[j]) * 2);
            h = (uint16_t)(h * 2u + (a16[i] > a16[j]) + (u16[i] >= u16[j]) * 2);
            h = (uint16_t)(h * 2u + (a32[i] < a32[j]) + (u32[i] > u32[j]) * 2);
            h = (uint16_t)(h + (a16[i] == a16[j]) + (u32[i] != u32[j]));
        }
    return h;
}
