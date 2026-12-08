// expect: 1111
// host: no
int main(void)
{
    unsigned a = 65535u, b = 2;
    unsigned c = a + b;             /* 1 */
    unsigned d = 0u - 1u;           /* 65535 */
    unsigned e = 300u * 300u;       /* 90000 mod 65536 = 24464 */
    unsigned long big = 300ul * 300ul;
    return (int)(c + (d == 65535u) * 10 + (e == 24464u) * 100 + (big == 90000ul) * 1000);
}
