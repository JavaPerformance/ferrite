// Fill and copy loops written in C (the LDIR/LDI idioms): the attribute
// area filled, the top third of the bitmap copied to a buffer and back
// shifted by one byte, a buffer cleared by index.
// expect: 20736
#define MARK(n) (*(volatile unsigned char *)23728 = (n))

unsigned char buf[2048];

void fill(unsigned char *p, unsigned char v, unsigned n)
{
    while (n--)
        *p++ = v;
}

void copy(unsigned char *d, const unsigned char *s, unsigned n)
{
    while (n--)
        *d++ = *s++;
}

void clear(unsigned char *d, unsigned n)
{
    unsigned i;
    for (i = 0; i < n; i++)
        d[i] = 0;
}

int main(void)
{
    unsigned i, sum = 0;
    unsigned char k;
    MARK(1);
    for (k = 0; k < 4; k++) {
        fill((unsigned char *)0x5800, k * 9, 768);
        copy(buf, (const unsigned char *)0x4000, 2048);
        copy((unsigned char *)0x4001, buf, 2047);
        clear(buf, 1024);
    }
    MARK(2);
    for (i = 0; i < 2048; i++)
        sum += buf[i];
    for (i = 0; i < 768; i++)
        sum += *(unsigned char *)(0x5800 + i);
    return sum;
}
