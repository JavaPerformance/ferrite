// expect: 8623
// host: yes
void qs(int *a, int lo, int hi)
{
    int i = lo, j = hi, p = a[(lo + hi) / 2];
    if (lo >= hi) return;
    while (i <= j) {
        while (a[i] < p) i++;
        while (a[j] > p) j--;
        if (i <= j) { int t = a[i]; a[i] = a[j]; a[j] = t; i++; j--; }
    }
    qs(a, lo, j);
    qs(a, i, hi);
}

int v[100];

int main(void)
{
    int i, h = 0;
    unsigned x = 1;
    for (i = 0; i < 100; i++) {
        x = x * 61u % 1021u;
        v[i] = (int)x - 500;
    }
    qs(v, 0, 99);
    for (i = 1; i < 100; i++)
        if (v[i - 1] > v[i]) return 1;
    for (i = 0; i < 100; i += 9) h = (h * 3 + v[i] + 1000) % 10007;
    return h;
}
