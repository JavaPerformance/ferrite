// expect: 0
// host: yes
/* M6: bit-fields: reads, writes (truncating), signed and unsigned
   fields, _Bool fields, compound assignment, ++/--, the value of an
   assignment, initialisers (positional and designated), copies. */
struct S { unsigned a:3; unsigned b:5; int c:4; unsigned d:12; _Bool e:1; signed int f:7; };
struct S g = { 5, 17, -3, 0xABC, 1, -60 };
struct S h = { .f = 9, .c = -1, .a = 2 };

static int bump(struct S *p) { return ++p->b + p->a--; }

int main(void) {
    struct S s;
    struct S *q = &s;
    int r;
    if (g.a != 5 || g.b != 17 || g.c != -3 || g.d != 0xABC || g.e != 1 || g.f != -60) return 2;
    if (h.a != 2 || h.b || h.c != -1 || h.d || h.e || h.f != 9) return 3;
    s = g;
    s.a = 9;              /* truncated to 1 */
    if (s.a != 1) return 4;
    s.c = 7; s.c++;       /* wraps to -8 */
    if (s.c != -8) return 5;
    s.b += 20;            /* 37 -> 5 */
    if (s.b != 5) return 6;
    s.d -= 0xABD;         /* -1 -> 0xFFF */
    if (s.d != 0xFFF) return 7;
    if (s.a != 1 || s.e != 1 || s.f != -60) return 8;
    s.e = 5;
    if (s.e != 1) return 9;
    r = s.f--;
    if (r != -60 || s.f != -61) return 10;
    r = ++s.f;
    if (r != -60) return 11;
    s.f = 63; s.f++;
    if (s.f != -64) return 12;
    s.e = 0; s.e++; s.e++;
    if (s.e != 1) return 13;
    s.e--;
    if (s.e != 0) return 14;
    r = (s.a = 6) + 1;
    if (r != 7) return 15;
    r = (s.c = 9);        /* -7 */
    if (r != -7) return 16;
    s.d = 0; s.d |= 0x1F0; s.d &= 0x0F0; s.d ^= 0xFF;
    if (s.d != 0x00F) return 17;
    s.d <<= 4;
    if (s.d != 0x0F0) return 18;
    s.c = -8; s.c >>= 1;
    if (s.c != -4) return 19;
    s.c *= 3;
    if (s.c != 4) return 20;   /* -12 -> 4 */
    s.b = 30;
    r = bump(q);               /* b: 31, a: 6 -> 5 */
    if (r != 37 || q->b != 31 || q->a != 5) return 21;
    r = bump(q);               /* b wraps to 0 */
    if (r != 5 || s.b != 0 || s.a != 4) return 22;
    /* Neighbours are untouched by writes. */
    s = g;
    s.b = 0; s.d = 0;
    if (s.a != 5 || s.c != -3 || s.e != 1 || s.f != -60) return 23;
    {
        int k = 3;
        struct S l = { k, k * 2, -k, k << 8, k > 2, -k * 10 };
        if (l.a != 3 || l.b != 6 || l.c != -3 || l.d != 0x300 || !l.e || l.f != -30) return 24;
        r = l.a * l.b + l.c * l.f + l.d / 0x100;  /* 18 + 90 + 3 */
        if (r != 111) return 25;
    }
    return 0;
}
