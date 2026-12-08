// expect: 609
// host: yes
#include <stdint.h>
uint8_t x = 200, y = 100;
int8_t s = -100, t = 50;

int main(void)
{
    int r = 0;
    uint8_t sum = (uint8_t)(x + y);   /* 300 -> 44 */
    int wide = x + y;                 /* promoted: 300 */
    int8_t neg = (int8_t)(s - t);     /* -150 -> 106 */
    uint8_t prod = (uint8_t)(x * 3);  /* 600 -> 88 */
    r += sum;                         /* 44 */
    r += wide;                        /* 344 */
    r += neg;                         /* 450 */
    r += prod;                        /* 538 */
    r += x / 7 + x % 7;               /* 28 + 4 */
    r += s / 7 + s % 7;               /* -14 + -2 */
    r += (uint8_t)~x;                 /* 55 */
    return r;
}
