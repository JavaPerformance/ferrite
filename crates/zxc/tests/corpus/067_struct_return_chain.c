// expect: 10858
// host: yes
struct pair { int a, b; };
struct big { int v[6]; char tag; };

struct pair mk(int a, int b) { struct pair p; p.a = a; p.b = b; return p; }
struct pair swp(struct pair p) { return mk(p.b, p.a); }
struct big fill(int k) { struct big b; int i; for (i = 0; i < 6; i++) b.v[i] = k * i; b.tag = 'B'; return b; }
int first(struct big b) { return b.v[1]; }

int main(void)
{
    struct pair p = swp(swp(mk(3, 4)));
    struct big b = fill(5);
    int r = p.a * 10 + p.b;                 /* 34 */
    r += mk(7, 8).b * 100;                  /* 834 */
    r += fill(2).v[5] * 1000;               /* 10834 */
    r += first(fill(3)) + b.v[4] + (b.tag == 'B');   /* 3 + 20 + 1 */
    return r;
}
