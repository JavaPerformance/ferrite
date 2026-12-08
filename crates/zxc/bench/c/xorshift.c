// 16-bit xorshift (7, 9, 8) feeding a histogram of the top four bits:
// 16-bit shifts, array increments.
// expect: 55361
#define MARK(n) (*(volatile unsigned char *)23728 = (n))

unsigned hist[16];
unsigned seed = 1;

static unsigned next(void)
{
    seed ^= seed << 7;
    seed ^= seed >> 9;
    seed ^= seed << 8;
    return seed;
}

int main(void)
{
    unsigned i, sum = 0;
    MARK(1);
    for (i = 0; i < 3000; i++)
        hist[next() >> 12]++;
    MARK(2);
    for (i = 0; i < 16; i++)
        sum += hist[i] * (i + 1);
    return sum ^ seed;
}
