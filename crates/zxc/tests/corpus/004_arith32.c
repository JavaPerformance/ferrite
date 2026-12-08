// expect: 56835
// host: yes
#include <stdint.h>
int32_t a = 123456789, b = -98765;
uint32_t ua = 4000000000u, ub = 65537u;

int main(void)
{
    uint16_t h = 0;
    int32_t v[8];
    uint32_t u[5];
    int i;
    v[0] = a + b; v[1] = a - b; v[2] = a * b; v[3] = a / b;
    v[4] = a % b; v[5] = b / 3; v[6] = b % 3; v[7] = -a;
    u[0] = ua + ub; u[1] = ua - ub; u[2] = ua * ub; u[3] = ua / ub; u[4] = ua % ub;
    for (i = 0; i < 8; i++)
        h = (uint16_t)(h * 31u + (uint16_t)v[i] + (uint16_t)((uint32_t)v[i] >> 16));
    for (i = 0; i < 5; i++)
        h = (uint16_t)(h * 31u + (uint16_t)u[i] + (uint16_t)(u[i] >> 16));
    return h;
}
