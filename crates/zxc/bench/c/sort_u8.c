// Insertion sort of 200 bytes: 8-bit compares, swaps, indexing.
// Returns a position-weighted checksum of the sorted array.
// expect: 47819
#define MARK(n) (*(volatile unsigned char *)23728 = (n))
#define N 200

unsigned char v[N];

void isort(unsigned char *a, unsigned char n)
{
    unsigned char i, j, x;
    for (i = 1; i < n; i++) {
        x = a[i];
        j = i;
        while (j > 0 && a[j - 1] > x) {
            a[j] = a[j - 1];
            j--;
        }
        a[j] = x;
    }
}

int main(void)
{
    unsigned s = 7, sum = 0;
    unsigned char i;
    for (i = 0; i < N; i++) {
        s = s * 75 + 74;
        v[i] = s >> 8;
    }
    MARK(1);
    isort(v, N);
    MARK(2);
    for (i = 0; i < N; i++)
        sum += v[i] * (i + 1);
    return sum;
}
