// expect: 5218
// host: yes
int len(const char *s) { const char *p = s; while (*p) p++; return (int)(p - s); }

char buf[] = "Hello, world";
const char *msg = "ferrite";

int main(void)
{
    int r = len(buf) * 100 + len(msg);
    r += sizeof("abc") * 1000;      /* 4 */
    r += "xyz"[1] - 'x';            /* 1 */
    r += (buf[5] == ',') * 10;
    return r;
}
