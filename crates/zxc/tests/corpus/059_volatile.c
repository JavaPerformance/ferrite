// expect: 868
// host: yes
volatile int vg;
volatile unsigned char flags[4];

int spin(int n)
{
    volatile int i;
    int s = 0;
    for (i = 0; i < n; i++) s += i;
    return s;
}

int main(void)
{
    vg = 5;
    vg += 3;
    flags[2] = 7;
    flags[2] |= 0x10;
    return vg * 100 + flags[2] + spin(10);
}
