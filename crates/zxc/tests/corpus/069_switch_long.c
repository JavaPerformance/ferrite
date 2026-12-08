// expect: 54321
// host: yes
#include <stdint.h>
int classify(int32_t v)
{
    switch (v) {
    case 0: return 1;
    case 65536: return 2;
    case -65536: return 3;
    case 2147483647: return 4;
    case 1: case 2: case 3: return 5;
    default: return 6;
    }
}

int main(void)
{
    return classify(0) + classify(65536) * 10 + classify(-65536) * 100 + classify(2147483647) * 1000
        + classify(2) * 10000 + classify(65537) - classify(-1);
}
