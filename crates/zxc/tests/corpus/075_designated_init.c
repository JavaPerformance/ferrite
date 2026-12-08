// expect: 0
// host: yes
/* M6: designated initialisers: .member and [index], nested designator
   lists (.a.b[2]), positional items continuing after a designator,
   mixed with positional ones, overriding earlier items, unions, arrays
   sized by the largest index; globals (constant) and locals. */
struct P { int x, y; };
struct R { struct P a, b; int tag; char name[4]; };
union V { int i; unsigned char c[2]; long l; };
struct W { int k; union V v; int arr[3][2]; };
int ga[10] = { [2] = 5, 6, [8] = 9, [0] = 1 };
struct R gr = { .b.y = 7, .tag = 3, .a = { 1, 2 }, .name = "ab", .b.x = 4 };
struct R gr2 = { .a.x = 1, 2, 3, 4, 5, { 'x', 'y' } };
struct W gw = { .v.c[1] = 0x12, .arr[1] = { 5, 6 }, .arr[2][1] = 7 };
int gx[] = { [4] = 1, [1] = 2 };
struct P gp[] = { [2].y = 3, [0] = { .y = 1 }, { 4 } };
union V gu = { .c = { 1, 2 } };
union V gu2 = { .l = 0x11223344, .c[0] = 0x55 };
struct R gr3 = { .a = { 1, 2 }, .a.y = 9 };
struct R gr4 = { .a.y = 9, .a = { 1 } };
int sum(const int *p, int n) { int s = 0, i; for (i = 0; i < n; i++) s = s * 3 + p[i]; return s; }
int check(struct R *r, struct W *w, int *a, struct P *p, union V *u, union V *u2, struct R *r3, struct R *r4) {
    { static const int want[10] = {1,0,5,6,0,0,0,0,9,0}; if (sum(a, 10) != sum(want, 10)) return 1; }
    if (r[0].a.x != 1 || r[0].a.y != 2 || r[0].b.x != 4 || r[0].b.y != 7 || r[0].tag != 3 || r[0].name[0] != 'a' || r[0].name[1] != 'b' || r[0].name[2]) return 2;
    if (r[1].a.x != 1 || r[1].a.y != 2 || r[1].b.x != 3 || r[1].b.y != 4 || r[1].tag != 5 || r[1].name[0] != 'x' || r[1].name[1] != 'y') return 3;
    if (w->k || w->v.c[1] != 0x12 || w->v.c[0] || w->arr[0][0] || w->arr[0][1] || w->arr[1][0] != 5 || w->arr[1][1] != 6 || w->arr[2][0] || w->arr[2][1] != 7) return 4;
    if (p[0].x || p[0].y != 1 || p[1].x != 4 || p[1].y || p[2].x || p[2].y != 3) return 5;
    if (u->c[0] != 1 || u->c[1] != 2) return 6;
    if (u2->c[0] != 0x55) return 7;
    if (r3->a.x != 1 || r3->a.y != 9) return 8;
    if (r4->a.x != 1 || r4->a.y != 0) return 9;
    return 0;
}
int main(void) {
    struct R r[2];
    int i, n = 3;
    int la[10] = { [2] = 5, 6, [8] = 9, [0] = 1 };
    struct R lr = { .b.y = 7, .tag = n, .a = { 1, 2 }, .name = "ab", .b.x = 4 };
    struct R lr2 = { .a.x = 1, 2, n, 4, 5, { 'x', 'y' } };
    struct W lw = { .v.c[1] = 0x12, .arr[1] = { 5, 6 }, .arr[2][1] = 7 };
    struct P lp[] = { [2].y = n, [0] = { .y = 1 }, { 4 } };
    union V lu = { .c = { 1, 2 } };
    union V lu2 = { .l = 0x11223344, .c[0] = 0x55 };
    struct R lr3 = { .a = { 1, 2 }, .a.y = 9 };
    struct R lr4 = { .a.y = 9, .a = { 1 } };
    int e;
    if (sizeof gx != 5 * sizeof(int) || gx[1] != 2 || gx[4] != 1 || gx[0]) return 20;
    if (sizeof gp != 3 * sizeof(struct P)) return 21;
    r[0] = gr; r[1] = gr2;
    e = check(r, &gw, ga, gp, &gu, &gu2, &gr3, &gr4);
    if (e) return e;
    r[0] = lr; r[1] = lr2;
    e = check(r, &lw, la, lp, &lu, &lu2, &lr3, &lr4);
    if (e) return 10 + e;
    return 0;
}
