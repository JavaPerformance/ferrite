// expect: 25608
// host: yes
#include <stdint.h>
int main(void)
{
    int16_t xs[4] = { 17, -17, 17, -17 }, ys[4] = { 5, 5, -5, -5 };
    int32_t lx[2] = { -100000, 100000 }, ly = -7;
    uint16_t h = 0;
    int i;
    for (i = 0; i < 4; i++) {
        h = (uint16_t)(h * 31u + (uint16_t)(xs[i] / ys[i]));
        h = (uint16_t)(h * 31u + (uint16_t)(xs[i] % ys[i]));
        h = (uint16_t)(h * 31u + (uint16_t)((int8_t)xs[i] / (int8_t)ys[i]));
    }
    for (i = 0; i < 2; i++) {
        h = (uint16_t)(h * 31u + (uint16_t)(lx[i] / ly));
        h = (uint16_t)(h * 31u + (uint16_t)(lx[i] % ly));
    }
    return h;
}
