// expect: 781
// host: yes
int arr[10];

int main(void)
{
    int *p = arr, *q = &arr[9], i, r = 0;
    for (i = 0; i < 10; i++)
        *(p + i) = i * 3;
    r += (int)(q - p);          /* 9 */
    r += *q + p[4];             /* 27 + 12 */
    r += (p < q) * 100;
    r += (q >= p + 9) * 200;
    r += (&arr[3] == p + 3) * 400;
    q = p + 5;
    q -= 2;
    r += *q;                    /* 9 */
    q += 4;
    r += q[-1];                 /* arr[6] = 18 */
    r += 2[arr];                /* 6 */
    return r;
}
