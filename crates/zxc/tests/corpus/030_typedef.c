// expect: 164
// host: yes
typedef unsigned char byte;
typedef int (*binop)(int, int);
typedef struct node { int v; struct node *next; } node_t;
typedef node_t *list;
typedef byte buf4[4];

int mul(int a, int b) { return a * b; }

int main(void)
{
    buf4 b = { 1, 2, 3, 4 };
    binop f = mul;
    node_t n2 = { 20, 0 }, n1 = { 10, &n2 };
    list l = &n1;
    int s = 0;
    for (; l; l = l->next) s += l->v;
    return f(s, b[3]) + (byte)300;
}
