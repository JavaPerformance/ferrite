// expect: 1023
// host: no
#include <stdint.h>
#include <stddef.h>
struct s { char c; int i; long l; char *p; };
union u { long l; char c[3]; };

int main(void)
{
    int r = 0;
    r += sizeof(char) == 1;
    r += (sizeof(short) == 2) * 2;
    r += (sizeof(int) == 2) * 4;
    r += (sizeof(long) == 4) * 8;
    r += (sizeof(void *) == 2) * 16;
    r += (sizeof(struct s) == 9) * 32;      /* packed: no padding */
    r += (sizeof(union u) == 4) * 64;
    r += (offsetof(struct s, l) == 3) * 128;
    r += (sizeof(size_t) == 2) * 256;
    r += (sizeof(int (*)(void)) == 2) * 512;
    return r;
}
