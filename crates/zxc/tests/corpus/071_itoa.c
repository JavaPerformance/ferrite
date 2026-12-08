// expect: 4450
// host: yes
char *utoa(unsigned v, char *buf)
{
    char tmp[6];
    int n = 0, i = 0;
    do { tmp[n++] = (char)('0' + v % 10); v /= 10; } while (v);
    while (n) buf[i++] = tmp[--n];
    buf[i] = 0;
    return buf;
}

char *itoa(int v, char *buf)
{
    if (v < 0) { buf[0] = '-'; utoa((unsigned)-v, buf + 1); }
    else utoa((unsigned)v, buf);
    return buf;
}

int digsum(const char *s) { int t = 0; for (; *s; s++) t = t * 3 + (*s == '-' ? 50 : *s - '0'); return t; }

int main(void)
{
    char b[8];
    return digsum(itoa(-1234, b)) + digsum(utoa(9876, b)) + digsum(itoa(0, b));
}
