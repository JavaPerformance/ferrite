// Recursion: fib(16) and Ackermann(2, 4) (stack frames, calls).
// expect: 998
#define MARK(n) (*(volatile unsigned char *)23728 = (n))

unsigned fib(unsigned n)
{
    return n < 2 ? n : fib(n - 1) + fib(n - 2);
}

unsigned ack(unsigned m, unsigned n)
{
    if (m == 0)
        return n + 1;
    if (n == 0)
        return ack(m - 1, 1);
    return ack(m - 1, ack(m, n - 1));
}

int main(void)
{
    unsigned r;
    MARK(1);
    r = fib(16) + ack(2, 4);
    MARK(2);
    return r;
}
