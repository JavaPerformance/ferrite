// expect: 21309
// host: yes
#include <stdint.h>
int16_t a = 1234, b = -567;
uint16_t ua = 50000u, ub = 1234;

int main(void)
{
    uint16_t h = 0;
    h = (uint16_t)(h * 31u + (uint16_t)(a + b));
    h = (uint16_t)(h * 31u + (uint16_t)(a - b));
    h = (uint16_t)(h * 31u + (uint16_t)(a * b));
    h = (uint16_t)(h * 31u + (uint16_t)(a / b));
    h = (uint16_t)(h * 31u + (uint16_t)(a % b));
    h = (uint16_t)(h * 31u + (uint16_t)(b / 7));
    h = (uint16_t)(h * 31u + (uint16_t)(b % 7));
    h = (uint16_t)(h * 31u + (uint16_t)(ua + ub));
    h = (uint16_t)(h * 31u + (uint16_t)(ua - ub));
    h = (uint16_t)(h * 31u + (uint16_t)(ua * ub));
    h = (uint16_t)(h * 31u + (uint16_t)(ua / ub));
    h = (uint16_t)(h * 31u + (uint16_t)(ua % ub));
    h = (uint16_t)(h * 31u + (uint16_t)-a);
    return h;
}
