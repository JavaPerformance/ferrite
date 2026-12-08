// Shell sort of 300 16-bit values: 16-bit compares, swaps, indexing.
// Returns a checksum of the sorted array.
// expect: 1372
#define MARK(n) (*(volatile unsigned char *)23728 = (n))
#define N 300

unsigned v[N];

void shellsort(unsigned *a, int n)
{
    int gap, i, j;
    unsigned t;
    for (gap = n / 2; gap > 0; gap /= 2)
        for (i = gap; i < n; i++) {
            t = a[i];
            for (j = i; j >= gap && a[j - gap] > t; j -= gap)
                a[j] = a[j - gap];
            a[j] = t;
        }
}

int main(void)
{
    unsigned s = 12345, sum = 0;
    int i;
    for (i = 0; i < N; i++) {
        s = s * 25173 + 13849;
        v[i] = s;
    }
    MARK(1);
    shellsort(v, N);
    MARK(2);
    for (i = 1; i < N; i++)
        sum += (v[i] >= v[i - 1]) + (v[i] >> 13);
    return sum;
}
