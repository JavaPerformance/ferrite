// expect: 477
// host: yes
char cube[3][4][5];

int main(void)
{
    int i, j, k, s = 0;
    for (i = 0; i < 3; i++)
        for (j = 0; j < 4; j++)
            for (k = 0; k < 5; k++)
                cube[i][j][k] = i + j * 2 + k * 3;
    for (i = 0; i < 3; i++)
        for (j = 0; j < 4; j++)
            s += cube[i][j][4] * (i + 1);
    return s + (int)sizeof cube + (int)sizeof cube[1] + (int)sizeof cube[1][2];
}
