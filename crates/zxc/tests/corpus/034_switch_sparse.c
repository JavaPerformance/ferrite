// expect: 54329
// host: yes
int f(int x)
{
    int r = 0;
    switch (x) {
    case -1000: r = 1; break;
    default: r = 2; break;
    case 7: r = 3; break;
    case 1000: r = 4; break;
    case 30000: r = 5; break;
    case -5: r = 6;
    }
    return r;
}

int main(void)
{
    return f(-1000) + f(0) * 10 + f(7) * 100 + f(1000) * 1000 + f(30000) * 10000 + f(-5) + f(8);
}
