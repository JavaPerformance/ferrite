// expect: 63
// host: yes
/* Plain char is unsigned (like gcc -funsigned-char). */
int main(void)
{
    char c = (char)0xF0;
    signed char sc = (signed char)0xF0;
    unsigned char uc = 0xF0;
    int r = 0;
    if (c > 0) r += 1;
    if (sc < 0) r += 2;
    if (c == uc) r += 4;
    if ((int)c == 240) r += 8;
    if ((int)sc == -16) r += 16;
    if ('\xff' == 255) r += 32;
    return r;
}
