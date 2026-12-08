// expect: 198
// host: yes
int main(void)
{
    int a = 5, b, r = 0;
    int arr[4] = { 10, 20, 30, 40 };
    int *p = arr;
    char c = 255;
    b = a++;            /* b=5 a=6 */
    r += b + a;         /* 11 */
    b = ++a;            /* 7 7 */
    r += b + a;         /* 25 */
    b = a--;            /* 7 6 */
    r += b * a;         /* 67 */
    b = --a;            /* 5 5 */
    r += b + a;         /* 77 */
    r += *p++;          /* 87 */
    r += *++p;          /* 117 */
    r += (*p)++;        /* 147, arr[2]=31 */
    r += arr[2];        /* 178 */
    p--;
    r += *p;            /* 198 */
    c++;                /* wraps to 0 */
    r += c;
    return r;
}
