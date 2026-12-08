// expect: 1142
// host: yes
struct p { int a; char b; int c[3]; };

int f(int k)
{
    int arr[5] = { k, k * 2 };
    struct p s = { k + 1, 'x', { 7 } };
    char msg[] = "local";
    int z[4] = { 0 };
    struct p t = s;
    int big[10] = { 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 };
    t.c[2] = 9;
    return arr[0] + arr[1] + arr[4] + s.a + s.b + s.c[0] + s.c[1] + sizeof msg + msg[4] + z[3] + t.c[2] + s.c[2] + big[9] * big[k];
}

int main(void)
{
    return f(1) + f(2) * 3;
}
