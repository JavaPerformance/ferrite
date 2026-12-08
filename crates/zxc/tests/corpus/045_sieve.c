// expect: 3039
// host: yes
#define N 2000
char composite[N];

int main(void)
{
    int i, j, count = 0, last = 0;
    for (i = 2; i < N; i++) {
        if (composite[i]) continue;
        count++;
        last = i;
        for (j = i + i; j < N; j += i)
            composite[j] = 1;
    }
    return count * 10 + last % 10;
}
