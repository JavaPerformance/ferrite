// expect: 1346
// host: yes
int sum(int *a, int n) { int s = 0; while (n--) s += *a++; return s; }

int main(void)
{
    int a[16], i;
    char c[5];
    for (i = 0; i < 16; i++) a[i] = i * i;
    for (i = 0; i < 5; i++) c[i] = 'a' + i;
    return sum(a, 16) + c[4] + sizeof c;
}
