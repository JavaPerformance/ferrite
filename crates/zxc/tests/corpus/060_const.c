// expect: 409
// host: yes
const int table[5] = { 2, 3, 5, 7, 11 };
const char *const greeting = "hey";
static const struct { int a, b; } pair = { 4, 6 };

int sum(const int *p, int n) { int s = 0; while (n-- > 0) s += *p++; return s; }

int main(void)
{
    const int k = 10;
    int x = 3;
    const int *p = &x;
    int *const q = &x;
    *q = 4;
    return sum(table, 5) * k + *p + greeting[1] + pair.a * pair.b;
}
