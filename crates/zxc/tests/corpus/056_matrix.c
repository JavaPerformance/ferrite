// expect: 1628
// host: yes
#define N 4
void mul(int a[N][N], int b[N][N], int c[N][N])
{
    int i, j, k;
    for (i = 0; i < N; i++)
        for (j = 0; j < N; j++) {
            c[i][j] = 0;
            for (k = 0; k < N; k++) c[i][j] += a[i][k] * b[k][j];
        }
}

int main(void)
{
    int a[N][N], b[N][N], c[N][N], i, j, t = 0;
    for (i = 0; i < N; i++)
        for (j = 0; j < N; j++) {
            a[i][j] = i + j;
            b[i][j] = i == j ? 2 : (i < j ? 1 : 0);
        }
    mul(a, b, c);
    for (i = 0; i < N; i++)
        for (j = 0; j < N; j++) t += c[i][j] * (i * N + j + 1);
    return t;
}
