// expect: 2825
// host: yes
int a[40];

int main(void)
{
    int i, j, swapped, n = 40, h = 0;
    unsigned seed = 123;
    for (i = 0; i < n; i++) {
        seed = (seed * 61u + 89u) % 1000u;   /* stays below 65536 */
        a[i] = (int)seed;
    }
    do {
        swapped = 0;
        for (j = 1; j < n; j++)
            if (a[j - 1] > a[j]) { int t = a[j]; a[j] = a[j - 1]; a[j - 1] = t; swapped = 1; }
        n--;
    } while (swapped);
    for (i = 1; i < 40; i++)
        if (a[i - 1] > a[i]) return -1;
    for (i = 0; i < 40; i += 7) h += a[i];
    return h;
}
