// expect: 2316
// host: yes
unsigned gcd(unsigned a, unsigned b) { while (b) { unsigned t = a % b; a = b; b = t; } return a; }
long lgcd(long a, long b) { while (b) { long t = a % b; a = b; b = t; } return a; }
long lcm(long a, long b) { return a / lgcd(a, b) * b; }

int main(void)
{
    long l = 1;
    int i;
    for (i = 1; i <= 16; i++) l = lcm(l, i);
    return (int)(l % 10007) + (int)gcd(1071, 462) * 100;
}
