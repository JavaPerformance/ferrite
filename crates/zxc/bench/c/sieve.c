// Sieve of Eratosthenes over 8191 byte flags (the BYTE magazine sizing):
// arrays, nested loops, a 16-bit stride. Returns the number of primes.
// expect: 1899
#define MARK(n) (*(volatile unsigned char *)23728 = (n))
#define SIZE 8190

unsigned char flags[SIZE + 1];

unsigned sieve(void)
{
    unsigned i, k, count = 0;
    for (i = 0; i <= SIZE; i++)
        flags[i] = 1;
    for (i = 0; i <= SIZE; i++) {
        if (flags[i]) {
            unsigned prime = i + i + 3;
            for (k = i + prime; k <= SIZE; k += prime)
                flags[k] = 0;
            count++;
        }
    }
    return count;
}

int main(void)
{
    unsigned c;
    MARK(1);
    c = sieve();
    MARK(2);
    return c;
}
