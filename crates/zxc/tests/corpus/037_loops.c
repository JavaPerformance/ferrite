// expect: 9175
// host: yes
int main(void)
{
    int i, j, s = 0, n = 0;
    for (i = 0; i < 20; i++) {
        if (i % 3 == 0) continue;
        if (i == 17) break;
        s += i;
    }
    i = 0;
    while (1) {
        if (++i > 10) break;
        n += i;
    }
    j = 100;
    do j -= 7; while (j > 0);
    for (i = 0; i < 5; i++)
        for (j = 0; j < 5; j++) {
            if (j > i) break;
            n++;
        }
    return s * 100 + n + j;
}
