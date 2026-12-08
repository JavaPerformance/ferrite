// expect: 1488
// host: yes
int counter(void) { static int n = 10; return n++; }
int fibs(void) { static int a = 0, b = 1; int t = a; a = b; b = t + b; return t; }
int *cell(void) { static int c; return &c; }

int main(void)
{
    int i, r = 0;
    for (i = 0; i < 5; i++) r += counter();     /* 10..14 = 60 */
    for (i = 0; i < 10; i++) r += fibs();       /* 0..34 sum = 88 -> 148 */
    *cell() = 7;
    *cell() += 1;
    return r * 10 + *cell();
}
