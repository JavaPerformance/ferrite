// expect: 7310
// host: yes
long fact(int n) { return n <= 1 ? 1 : n * fact(n - 1); }
int ack(int m, int n)
{
    if (m == 0) return n + 1;
    if (n == 0) return ack(m - 1, 1);
    return ack(m - 1, ack(m, n - 1));
}
int fib(int n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }

int main(void)
{
    return (int)(fact(10) % 10007) + ack(2, 3) * 100 + fib(12);
}
