// expect: 1369
// host: yes
#define SQUARE(x) ((x) * (x))
#define CAT(a, b) a##b
#define STR(x) #x
#define XSTR(x) STR(x)
#define VERSION 3
#define DEBUG
#define LEN(a) (sizeof(a) / sizeof((a)[0]))
#define SUM3(...) sum3(__VA_ARGS__)

#if VERSION >= 3 && defined(DEBUG)
#define MODE 1
#elif VERSION == 2
#define MODE 2
#else
#define MODE 3
#endif

#ifndef MISSING
#define MISSING 40
#endif

#undef DEBUG
#ifdef DEBUG
#error DEBUG should be undefined
#endif

int sum3(int a, int b, int c) { return a + b + c; }

int main(void)
{
    int CAT(var, 1) = SQUARE(3 + 1);    /* 16 */
    const char *s = XSTR(VERSION);       /* "3" */
    int arr[7];
    return var1 + (s[0] - '0') * 100 + MODE * 1000 + MISSING + (int)LEN(arr) + SUM3(1, 2, 3) + __LINE__ - __LINE__;
}
