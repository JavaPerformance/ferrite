// expect: 3524
// host: yes
int g;
int f(int x) { g = g * 10 + x; return x; }

int main(void)
{
    int a, b, i, j;
    a = (f(1), f(2), f(3));
    for (i = 0, j = 10; i < j; i++, j--)
        ;
    b = (g++, g);
    return a * 1000 + i * 100 + b % 100;
}
