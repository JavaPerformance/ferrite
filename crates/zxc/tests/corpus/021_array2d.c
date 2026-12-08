// expect: 3110
// host: yes
int m[5][7];

int trace(int (*a)[7], int n) { int i, t = 0; for (i = 0; i < n; i++) t += a[i][i]; return t; }

int main(void)
{
    int i, j, s = 0;
    for (i = 0; i < 5; i++)
        for (j = 0; j < 7; j++)
            m[i][j] = i * 10 + j;
    for (i = 0; i < 5; i++)
        s += m[i][6] - m[i][0];
    return s * 100 + trace(m, 5);
}
