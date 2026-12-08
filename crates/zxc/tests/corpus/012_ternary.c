// expect: 2926
// host: yes
int mx(int a, int b) { return a > b ? a : b; }
int sgn(int x) { return x < 0 ? -1 : x > 0 ? 1 : 0; }

int main(void)
{
    int a = 5, b = 9, i, s = 0;
    char *p = 0;
    for (i = -3; i <= 3; i++)
        s += sgn(i) * i;
    s += mx(a, b) * 100;
    s += (p ? 1 : 2) * 1000;
    s += (a > b ? a : b) + (a < b ? a : b);
    return s;
}
