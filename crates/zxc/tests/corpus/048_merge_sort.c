// expect: 30895
// host: yes
#include <stdint.h>
int16_t tmp[64];

void msort(int16_t *a, int n)
{
    int m = n / 2, i = 0, j, k = 0;
    if (n < 2) return;
    msort(a, m);
    msort(a + m, n - m);
    j = m;
    while (i < m && j < n) tmp[k++] = a[i] <= a[j] ? a[i++] : a[j++];
    while (i < m) tmp[k++] = a[i++];
    while (j < n) tmp[k++] = a[j++];
    for (i = 0; i < n; i++) a[i] = tmp[i];
}

int main(void)
{
    int16_t a[64];
    uint16_t x = 0xACE1u, h = 0;
    int i;
    for (i = 0; i < 64; i++) {
        x = (uint16_t)((x >> 1) ^ (uint16_t)(-(int16_t)(x & 1u) & 0xB400u));
        a[i] = (int16_t)x;
    }
    msort(a, 64);
    for (i = 1; i < 64; i++)
        if (a[i - 1] > a[i]) return 1;
    for (i = 0; i < 64; i++) h = (uint16_t)(h * 7u + (uint16_t)a[i]);
    return h;
}
