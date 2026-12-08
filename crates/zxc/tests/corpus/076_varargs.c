// expect: 0
// host: yes
/* M6: functions with variable arguments: <stdarg.h> (va_start, va_arg
   of int, unsigned, long, pointers and structs, va_end, va_copy), a
   va_list passed on, calls through a pointer, no variable arguments. */
#include <stdarg.h>
struct P { int x, y; };
static long total(int n, ...) {
    va_list ap;
    long s = 0;
    va_start(ap, n);
    while (n--) s += va_arg(ap, int);
    va_end(ap);
    return s;
}
static long mixed(const char *fmt, ...) {
    va_list ap, cp;
    long s = 0;
    va_start(ap, fmt);
    va_copy(cp, ap);
    for (; *fmt; fmt++) {
        switch (*fmt) {
        case 'i': s = s * 7 + va_arg(ap, int); break;
        case 'c': s = s * 7 + (char)va_arg(ap, int); break;
        case 'l': s = s * 7 + va_arg(ap, long); break;
        case 'u': s = s * 7 + va_arg(ap, unsigned); break;
        case 's': { const char *p = va_arg(ap, const char *); while (*p) s = s * 3 + *p++; } break;
        case 'p': { struct P q = va_arg(ap, struct P); s = s * 7 + q.x * 10 + q.y; } break;
        }
    }
    /* the copy walks the same arguments again */
    if (*--fmt == 'i' && fmt[-1] == 'i') { (void)va_arg(cp, int); s += va_arg(cp, int); }
    va_end(cp);
    va_end(ap);
    return s;
}
static int vsum(int n, va_list ap) { int s = 0; while (n--) s += va_arg(ap, int); return s; }
static int outer(int n, ...) { va_list ap; int r; va_start(ap, n); r = vsum(n, ap); va_end(ap); return r; }
static int none(int n, ...) { return n; }
int (*fp)(int, ...) = outer;
int main(void) {
    unsigned char c = 200;
    struct P pt = { 3, 4 };
    if (total(0) != 0) return 1;
    if (total(4, 1, 2, 3, 30000) != 30006L) return 2;
    if (mixed("ii", 5, 6) != 5 * 7 + 6 + 6) return 3;
    if (mixed("lc", 100000L, c) != 100000L * 7 + 200) return 4;
    if (mixed("su", "ab", 40000u) != ((long)'a' * 3 + 'b') * 7 + 40000L) return 5;
    if (mixed("pi", pt, -2) != (34L) * 7 - 2) return 6;
    if (outer(3, 10, 20, 30) != 60) return 7;
    if (fp(2, -1, -2) != -3) return 8;
    if (none(9) != 9 || none(9, 1, 2L, "x") != 9) return 9;
    return 0;
}
