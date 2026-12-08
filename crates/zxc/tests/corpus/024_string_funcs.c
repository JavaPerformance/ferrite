// expect: 11116
// host: yes
int scmp(const char *a, const char *b)
{
    while (*a && *a == *b) { a++; b++; }
    return (unsigned char)*a - (unsigned char)*b;
}
char *scpy(char *d, const char *s) { char *r = d; while ((*d++ = *s++)) ; return r; }
int slen(const char *s) { int n = 0; while (s[n]) n++; return n; }
char *scat(char *d, const char *s) { scpy(d + slen(d), s); return d; }
void rev(char *s) { int i = 0, j = slen(s) - 1; while (i < j) { char t = s[i]; s[i++] = s[j]; s[j--] = t; } }

int main(void)
{
    char b[32];
    int r = 0;
    scpy(b, "abc");
    scat(b, "def");
    r += slen(b);                  /* 6 */
    r += (scmp(b, "abcdef") == 0) * 10;
    r += (scmp("abd", "abc") > 0) * 100;
    r += (scmp("ab", "abc") < 0) * 1000;
    rev(b);
    r += (b[0] == 'f' && b[5] == 'a') * 10000;
    return r;
}
