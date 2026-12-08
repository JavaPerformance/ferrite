// expect: 365
// host: yes
int days(int m)
{
    switch (m) {
    case 1: case 3: case 5: case 7: case 8: case 10: case 12: return 31;
    case 4: case 6: case 9: case 11: return 30;
    case 2: return 28;
    }
    return 0;
}

int main(void)
{
    int m, s = 0;
    for (m = 0; m <= 13; m++) s += days(m);
    return s;
}
