// expect: 5902
// host: yes
int add(int a, int b) { return a + b; }
int sub(int a, int b) { return a - b; }
int mul(int a, int b) { return a * b; }
int dvd(int a, int b) { return b ? a / b : 0; }

int (*const ops[4])(int, int) = { add, sub, mul, dvd };
const char opch[] = "+-*/";

int eval(char op, int a, int b)
{
    int i;
    for (i = 0; i < 4; i++)
        if (opch[i] == op) return ops[i](a, b);
    return -1;
}

int main(void)
{
    return eval('+', 2, 3) * 1000 + eval('*', 4, 5) * 10 + eval('/', 9, 4) + (*ops[1])(10, 3) * 100;
}
