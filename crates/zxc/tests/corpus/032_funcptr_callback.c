// expect: 1991
// host: yes
typedef int (*cmp_fn)(const int *, const int *);

int asc(const int *a, const int *b) { return *a - *b; }
int desc(const int *a, const int *b) { return *b - *a; }

void sort(int *a, int n, cmp_fn cmp)
{
    int i, j;
    for (i = 1; i < n; i++)
        for (j = i; j > 0 && cmp(&a[j - 1], &a[j]) > 0; j--) {
            int t = a[j]; a[j] = a[j - 1]; a[j - 1] = t;
        }
}

int main(void)
{
    int a[6] = { 5, 3, 9, 1, 7, 2 };
    int r;
    sort(a, 6, asc);
    r = a[0] * 10 + a[5];
    sort(a, 6, desc);
    return r * 100 + a[0] * 10 + a[5];
}
