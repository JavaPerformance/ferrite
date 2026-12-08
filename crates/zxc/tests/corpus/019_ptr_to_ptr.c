// expect: 155
// host: yes
void swap(int **a, int **b) { int *t = *a; *a = *b; *b = t; }
void set(int *p, int v) { *p = v; }

int main(void)
{
    int x = 1, y = 2;
    int *px = &x, *py = &y;
    int **pp = &px;
    swap(&px, &py);
    set(*pp, 50);           /* px now points at y */
    **pp += 5;
    return x * 100 + y;
}
