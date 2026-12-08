// expect: 7158
// host: yes
int is_odd(int n);
int is_even(int n) { return n == 0 ? 1 : is_odd(n - 1); }
int is_odd(int n) { return n == 0 ? 0 : is_even(n - 1); }

int main(void)
{
    int i, r = 0;
    for (i = 0; i < 30; i++)
        r = r * 2 % 10007 + is_even(i);
    return r;
}
