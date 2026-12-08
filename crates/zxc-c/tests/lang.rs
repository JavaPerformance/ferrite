//! Language features: C -> IR -> interpreter, before and after the passes.
mod common;
use common::*;

#[test]
fn arithmetic_16_bit_int() {
    assert_eq!(run("int main(void) { int a = 32767; a = a + 1; return a == -32768; }"), 1);
    assert_eq!(run("int main(void) { unsigned u = 65535; u++; return u; }"), 0);
    assert_eq!(run("int main(void) { long l = 70000L; return (int)(l / 7); }"), 10000);
    assert_eq!(run("int main(void) { unsigned short s = 65535; return s + 1 == 0; }"), 1); // unsigned short -> unsigned int
    assert_eq!(run("int main(void) { unsigned char c = 255; return c + 1; }"), 256);
    assert_eq!(run("int main(void) { int x = -7; return x / 2 * 100 + x % 2 + 1000; }"), (-300i32 - 1 + 1000) as u16);
    assert_eq!(run("int main(void) { int x = -1; unsigned y = 1; return x < y; }"), 0);
    assert_eq!(run("int main(void) { long x = -1; unsigned y = 1; return x < y; }"), 1);
    assert_eq!(run("int main(void) { char c = 200; return c; }"), 200);
    assert_eq!(run("int main(void) { signed char c = 200; return c; }"), (-56i16) as u16);
    assert_eq!(run("int main(void) { int s = 1; return (s << 15) >> 15; }"), 0xFFFF);
    assert_eq!(run("int main(void) { unsigned s = 1; return (s << 15) >> 15; }"), 1);
    assert_eq!(run("int main(void) { long v = 0x12345678; return (int)(v >> 16) ^ (int)v; }"), 0x1234 ^ 0x5678);
    assert_eq!(run("int main(void) { int z = 0; return 10 / z; }"), 0xFFFF);
}

#[test]
fn logic_and_conditions() {
    assert_eq!(run("int f(int x) { return x > 3 && x < 10 || x == 42; } int main(void) { return f(5) + f(1) * 2 + f(42) * 4 + f(12) * 8; }"), 5);
    assert_eq!(run("int main(void) { int a = 0, b = 0; if (a++ || b++) return 9; return a * 10 + b; }"), 11);
    assert_eq!(run("int main(void) { int a = 5; return !a + !!a * 2 + (a ? 10 : 20); }"), 12);
    assert_eq!(run("int main(void) { int *p = 0; return p ? 1 : 2; }"), 2);
}

#[test]
fn pointers_arrays_structs() {
    assert_eq!(run("int a[10]; int main(void) { int i; for (i = 0; i < 10; i++) a[i] = i * i; int *p = a + 3; return *p + p[2] + (int)(&a[9] - p); }"), 9 + 25 + 6);
    assert_eq!(run("int m[3][4]; int main(void) { int i, j, s = 0; for (i = 0; i < 3; i++) for (j = 0; j < 4; j++) m[i][j] = i * 4 + j; for (i = 0; i < 3; i++) s += m[i][3]; return s + sizeof m; }"), 3 + 7 + 11 + 24);
    assert_eq!(run("struct P { int x; char c; long l; }; int main(void) { struct P p, q; p.x = 3; p.c = 4; p.l = 100000; q = p; return q.x + q.c + (int)(q.l / 1000) + sizeof(struct P); }"), 3 + 4 + 100 + 7);
    assert_eq!(run("struct P { int x, y; }; struct P mk(int a, int b) { struct P p; p.x = a; p.y = b; return p; } int sum(struct P p) { p.x += 100; return p.x + p.y; } int main(void) { struct P a = mk(3, 4); int s = sum(a); return s * 10 + a.x; }"), 1073);
    assert_eq!(run("union U { long l; unsigned char b[4]; }; int main(void) { union U u; u.l = 0x01020304; return u.b[0] * 1000 + u.b[3]; }"), 4001);
    assert_eq!(run("struct N { int v; struct N *next; }; int main(void) { struct N a, b, c; a.v = 1; b.v = 2; c.v = 3; a.next = &b; b.next = &c; c.next = 0; int s = 0; struct N *p; for (p = &a; p; p = p->next) s += p->v; return s; }"), 6);
    assert_eq!(run("char s[] = \"hello\"; char *t = \"world\"; int main(void) { return sizeof s + s[1] + t[4]; }"), 6 + b'e' as u16 + b'd' as u16);
    assert_eq!(run("int main(void) { char buf[8]; char *p = buf; const char *q = \"abc\"; while ((*p++ = *q++)) ; return (int)(p - buf); }"), 4);
}

#[test]
fn initialisers() {
    assert_eq!(run("int a[5] = {1, 2, 3}; int main(void) { return a[0] + a[2] + a[4] + sizeof a; }"), 14);
    assert_eq!(run("struct S { int a; char b[3]; int c; } s = { 1, { 2, 3 }, 4 }; int main(void) { return s.a + s.b[1] + s.b[2] + s.c; }"), 8);
    assert_eq!(run("struct S { int a; char b[3]; int c; } s = { 1, 2, 3, 4, 5 }; int main(void) { return s.c; }"), 5);
    assert_eq!(run("int x = 5; int *p = &x; int main(void) { return *p; }"), 5);
    assert_eq!(run("int main(void) { int a[4] = {9, 8}; struct { int x, y; } p = { 1 }; return a[1] + a[3] + p.x + p.y; }"), 9);
    assert_eq!(run("int main(void) { int a[] = {1, 2, 3, 4, 5, 6}; char s[] = \"abc\"; return sizeof a + sizeof s; }"), 16);
    assert_eq!(run("int t[3][2] = {{1, 2}, {3, 4}, {5, 6}}; int main(void) { int u[2][3] = {1, 2, 3, 4, 5, 6}; return t[2][1] * 10 + u[1][0]; }"), 64);
    assert_eq!(run("int a[5] = { [2] = 7, [4] = 9 }; struct { int x, y; } p = { .y = 3 }; int main(void) { return a[2] + a[4] + p.y + p.x; }"), 19);
    assert_eq!(run("int f(void) { static int n; return ++n; } int main(void) { f(); f(); return f(); }"), 3);
    assert_eq!(run("int main(void) { static int t[] = {1,2,3}; return t[2]; }"), 3);
}

#[test]
fn statements() {
    assert_eq!(run("int f(int x) { switch (x) { case 1: return 10; case 2: case 3: x += 5; break; default: x = 0; } return x; } int main(void) { return f(1) + f(2) + f(3) + f(9); }"), 10 + 7 + 8);
    assert_eq!(run("int main(void) { int i = 0, s = 0; loop: s += i; if (++i < 5) goto loop; return s; }"), 10);
    assert_eq!(run("int main(void) { int i = 0, s = 0; do { if (i == 3) { i++; continue; } s += i; i++; } while (i < 6); return s; }"), 12);
    assert_eq!(run("int main(void) { int s = 0; for (int i = 0; ; i++) { if (i > 4) break; s += i; } return s; }"), 10);
    assert_eq!(run("int fib(int n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); } int main(void) { return fib(15); }"), 610);
    assert_eq!(run("int main(void) { long x = 5; switch (x) { case 5L: return 1; } return 0; }"), 1);
    assert_eq!(run("int main(void) { switch (3) { default: return 4; case 1: return 1; } }"), 4);
}

#[test]
fn function_pointers_and_enums() {
    assert_eq!(run("int add(int a, int b) { return a + b; } int sub(int a, int b) { return a - b; } int (*ops[2])(int, int) = { add, sub }; int main(void) { int (*f)(int, int) = ops[1]; return ops[0](3, 4) * 10 + f(9, 2) + (*f)(1, 1); }"), 77);
    assert_eq!(run("enum C { R, G = 5, B }; typedef enum C col; int main(void) { col c = B; return c * 10 + R + G; }"), 65);
    assert_eq!(run("typedef struct { int a; } T; typedef T *TP; int main(void) { T t; TP p = &t; p->a = 7; return t.a; }"), 7);
}

#[test]
fn bool_and_casts() {
    assert_eq!(run("_Bool f(int x) { return x; } int main(void) { _Bool b = 256; return b + f(512) + (_Bool)0; }"), 2);
    assert_eq!(run("int main(void) { _Bool b = 0; b++; b++; return b; }"), 1);
    assert_eq!(run("int main(void) { int x = 300; char c = x; return c + (unsigned char)-1; }"), 44 + 255);
    assert_eq!(run("int main(void) { long l = -5; unsigned u = l; return u == 65531u; }"), 1);
}

#[test]
fn builtins_and_misc() {
    assert_eq!(run("int main(void) { char a[6], b[6]; __builtin_memset(a, 7, 6); __builtin_memcpy(b, a, 6); return b[5]; }"), 7);
    assert_eq!(run("int main(void) { int a = 1, b = 2; a += b, b *= 3; return a * 10 + b; }"), 36);
    assert_eq!(run("#define SQ(x) ((x) * (x))\n#define CAT(a, b) a##b\nint main(void) { int CAT(v, 1) = 3; return SQ(v1 + 1); }"), 16);
    assert_eq!(run("#include <stdint.h>\n#include <limits.h>\nint main(void) { int16_t a = INT16_MAX; uint8_t b = UINT8_MAX; return (a == INT_MAX) + b; }"), 256);
    assert_eq!(run("#include <stddef.h>\nstruct S { char a; int b; long c; };\nint main(void) { return offsetof(struct S, c) * 10 + (NULL == 0); }"), 31);
}
#[test]
fn smoke() {
    assert_eq!(run("int main(void) { return 42; }"), 42);
    assert_eq!(run("int f(int a, int b) { return a * b + 1; } int main(void) { int x = 3; return f(x, 7); }"), 22);
    assert_eq!(run("int g; int main(void) { int i, s = 0; for (i = 0; i < 10; i++) s += i; g = s; return g; }"), 45);
}

#[test]
fn assorted_corners() {
    // Indirect calls with struct params and returns.
    assert_eq!(run("struct P { int a, b; }; struct P sw(struct P p) { struct P r; r.a = p.b; r.b = p.a; return r; } struct P (*f)(struct P) = sw; int main(void) { struct P p = { 1, 2 }; p = f(p); return p.a * 10 + p.b; }"), 21);
    // Unprototyped definitions and calls.
    assert_eq!(run("int f(); int main(void) { return f(3, 4); } int f(int a, int b) { return a * b; }"), 12);
    // sizeof does not evaluate its operand.
    assert_eq!(run("int main(void) { int i = 1; int n = sizeof(i++); return i * 10 + n; }"), 12);
    // String literal concatenation and escapes.
    assert_eq!(run("int main(void) { const char *s = \"ab\" \"c\\x41\\101\\n\"; return s[3] + s[4] + s[5] + sizeof(\"ab\" \"cd\"); }"), 65 + 65 + 10 + 5);
    // Block-scope function declarations and externs.
    assert_eq!(run("int main(void) { int g(int); extern int later; return g(2) + later; } int g(int x) { return x * 5; } int later = 7;"), 17);
    // Pointers to arrays and array parameters.
    assert_eq!(run("int m[2][3] = { { 1, 2, 3 }, { 4, 5, 6 } }; int f(int a[][3]) { return a[1][2]; } int main(void) { int (*p)[3] = m; p++; return (*p)[1] * 10 + f(m); }"), 56);
    // switch with nested case labels and declarations.
    assert_eq!(run("int f(int x) { int r = 0; switch (x) { case 1: { int y = 5; r = y; case 2: r += 10; } break; default: r = -1; } return r; } int main(void) { return f(1) * 100 + f(2) + f(3); }"), 1509);
    // Assignment in conditions; void conditional.
    assert_eq!(run("int n; void a(void) { n += 1; } void b(void) { n += 100; } int main(void) { const char *p = \"xyz\"; char c; int k = 0; while ((c = *p++)) k++; k ? a() : b(); return n * 10 + k; }"), 13);
    // Function pointer comparisons, function typedefs.
    assert_eq!(run("typedef int fn(int); int one(int x) { return x; } int two(int x) { return 2 * x; } int main(void) { fn *p = one, *q = two; return (p == one) + (p != q) * 2 + q(4) * 10; }"), 83);
    // Memory-mapped access through an integer cast.
    assert_eq!(run("int main(void) { *(volatile unsigned char *)0x5800 = 7; return *(unsigned char *)0x5800 + (int)sizeof(char *); }"), 9);
    // Struct with an array member initialised from a string; nested designators.
    assert_eq!(run("struct S { char name[6]; int v; }; struct S s = { \"abc\", 9 }; struct T { struct S a[2]; } t = { .a[1].v = 4, .a[0] = { \"x\", 1 } }; int main(void) { return s.name[2] + s.name[5] + s.v + t.a[1].v * 1000 + t.a[0].name[0]; }"), 99 + 9 + 4000 + 120);
    // Static functions declared before use; recursive struct through typedef.
    assert_eq!(run("static int helper(int); int main(void) { return helper(5); } static int helper(int x) { return x ? x + helper(x - 1) : 0; }"), 15);
    // Long switch, unsigned long compare, long shifts.
    assert_eq!(run("int main(void) { unsigned long x = 0xF0000000UL; long y = -1; int r = 0; if (x > 0x7FFFFFFFUL) r += 1; if ((x >> 28) == 15) r += 2; if ((y << 31) < 0) r += 4; if ((unsigned long)y == 0xFFFFFFFFUL) r += 8; return r; }"), 15);
    // Character constants with plain char unsigned.
    assert_eq!(run("int main(void) { char c = '\\xff'; return c == 255 && '\\xff' == 255; }"), 1);
}

/// M6: bit-field value types (unsigned:16 stays unsigned, int:16 is
/// int, long:20 is long), bit-fields in anonymous members and arrays of
/// structs, designated initialisers through them, variadic functions
/// returning structs, with stack parameters, recursive.
#[test]
fn m6_bitfields_designators_varargs() {
    let src = r#"#include <stdarg.h>
struct V { unsigned u : 16; int s : 16; long l : 20; unsigned long ul : 32; };
struct N { char tag; struct { unsigned lo : 4, hi : 4; }; volatile unsigned flag : 1; };
struct Q { int k; struct N n[3]; };
struct Big { long a, b; };
static struct Big mk(int n, ...) {
    va_list ap; struct Big r;
    va_start(ap, n);
    r.a = va_arg(ap, long);
    r.b = n > 1 ? va_arg(ap, long) : 0;
    va_end(ap);
    return r;
}
static long many(int a, int b, int c, int d, ...) {
    va_list ap; long s = a + b + c + d;
    va_start(ap, d);
    while (1) { int x = va_arg(ap, int); if (!x) break; s = s * 10 + x; }
    va_end(ap);
    return s;
}
static int rec(int n, ...) {
    va_list ap; int x;
    va_start(ap, n);
    x = va_arg(ap, int);
    va_end(ap);
    return n ? x + rec(n - 1, x * 2) : x;
}
int main(void) {
    struct V v = { 0, -1, -2, 4000000000UL };
    struct Q q = { .n[1] = { 'x', { 3, 4 }, 1 }, .n[2].hi = 15, .k = 7 };
    struct Q *pq = &q;
    struct Big b;
    int r = 0;
    if (v.u - 1 > 0) r |= 1;          /* unsigned: 65535 > 0 */
    if (v.s - 1 < 0) r |= 2;          /* int: -2 */
    if (v.l * 3 == -6) r |= 4;
    if (v.ul / 2 == 2000000000UL) r |= 8;
    if (pq->n[1].lo == 3 && pq->n[1].hi == 4 && pq->n[1].flag && pq->n[1].tag == 'x') r |= 16;
    if (pq->n[2].hi == 15 && !pq->n[2].lo && pq->k == 7 && !pq->n[0].hi) r |= 32;
    pq->n[0].hi = pq->n[2].hi + 1;    /* 0 */
    pq->n[2].lo += 9;
    pq->n[2].lo += 9;                 /* 18 -> 2 */
    if (!pq->n[0].hi && pq->n[2].lo == 2 && pq->n[2].hi == 15) r |= 64;
    b = mk(2, 100000L, -5L);
    if (b.a == 100000L && b.b == -5L) r |= 128;
    if (many(1, 2, 3, 4, 5, 6, 0) == 1056) r |= 256;
    if (rec(3, 1) == 15) r |= 512;    /* 8 + 4 + 2 + 1 */
    return r;
}
"#;
    assert_eq!(run(src), 1023);
}

/// M6: anonymous struct and union members are one member for
/// initialisers; designators reach their members.
#[test]
fn m6_anonymous_members_in_initialisers() {
    let src = "struct S { int a; union { int u; char c; }; struct { int x, y; }; int z; };
        struct S g = { 1, { 2 }, { 3, 4 }, 5 };
        struct S h = { .x = 6, 7, 8, .u = 9 };
        int main(void) {
            struct S l = { 1, { 2 }, { 3, 4 }, 5 };
            return (g.a == 1 && g.u == 2 && g.x == 3 && g.y == 4 && g.z == 5)
                + 2 * (h.x == 6 && h.y == 7 && h.z == 8 && h.u == 9 && h.a == 0)
                + 4 * (l.a == 1 && l.u == 2 && l.x == 3 && l.y == 4 && l.z == 5);
        }";
    assert_eq!(run(src), 7);
}
