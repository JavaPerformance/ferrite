// expect: 1215
// host: yes
int data[4] = { 10, 20, 30, 40 };
int *p2 = &data[2];
int *pend = data + 4;
const char *words[] = { "zero", "one", "two" };
int dbl(int x) { return 2 * x; }
int (*fp)(int) = dbl;
struct entry { const char *name; int *ptr; int (*fn)(int); };
struct entry tab[] = { { "a", &data[0], dbl }, { "b", data + 3, 0 } };
char *cp = (char *)data + 1;

int main(void)
{
    int r = *p2 + (int)(pend - data);           /* 34 */
    r += words[2][1] - 'w' + words[1][0];       /* 0 + 'o' = 111 -> 145 */
    r += fp(5);                                  /* 155 */
    r += *tab[1].ptr + tab[0].fn(*tab[0].ptr);  /* 40 + 20 -> 215 */
    r += (tab[1].fn == 0) * 1000;
    r += *cp;                                    /* high byte of 10 = 0 */
    return r;
}
