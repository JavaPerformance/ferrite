// expect: 1927
// host: yes
int find(int *a, int n, int v)
{
    int i = 0;
again:
    if (i >= n) goto missing;
    if (a[i] == v) goto found;
    i++;
    goto again;
found:
    return i;
missing:
    return -1;
}

int main(void)
{
    int a[5] = { 4, 8, 15, 16, 23 };
    int r = find(a, 5, 15) * 10 + find(a, 5, 42);
    int i, j, k = 0;
    for (i = 0; i < 10; i++)
        for (j = 0; j < 10; j++) {
            k++;
            if (i * j == 12) goto out;
        }
out:
    return r * 100 + k;
}
