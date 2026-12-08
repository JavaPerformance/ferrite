// expect: 5104
// host: yes
#include <stdint.h>
int main(void)
{
    int32_t big = 0x12345678;
    int16_t s = -2;
    uint16_t h = 0;
    h += (uint8_t)big;              /* 0x78 */
    h += (uint16_t)(int8_t)0x80;    /* -128 -> 0xFF80 */
    h += (uint16_t)(uint32_t)s;     /* 0xFFFE */
    h += (uint16_t)((uint32_t)(uint16_t)s >> 8);  /* 0xFF */
    h += (uint16_t)((int32_t)s >> 8);             /* sign: 0xFFFF */
    h += (uint16_t)(int16_t)(uint8_t)200;         /* 200 */
    h += (uint16_t)(big >> 16);                   /* 0x1234 */
    return h;
}
