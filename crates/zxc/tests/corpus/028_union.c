// expect: 415
// host: yes
#include <stdint.h>
union word { uint16_t w; uint8_t b[2]; };
union any { int32_t l; int16_t i; uint8_t c; };

int main(void)
{
    union word u;
    union any a;
    int r;
    u.w = 0x1234;
    r = u.b[0] == 0x34 && u.b[1] == 0x12;   /* little endian */
    u.b[1] = 0xAB;
    r += (u.w == 0xAB34) * 2;
    a.l = 0x11223344;
    r += (a.c == 0x44) * 4 + (a.i == 0x3344) * 8;
    r += sizeof(union any) * 100;
    return r;
}
