// expect: 4200
// host: yes
void copy(char *to, const char *from, int count)
{
    int n = (count + 7) / 8;
    switch (count % 8) {
    case 0: do { *to++ = *from++;
    case 7:      *to++ = *from++;
    case 6:      *to++ = *from++;
    case 5:      *to++ = *from++;
    case 4:      *to++ = *from++;
    case 3:      *to++ = *from++;
    case 2:      *to++ = *from++;
    case 1:      *to++ = *from++;
            } while (--n > 0);
    }
}

int main(void)
{
    char src[20], dst[20];
    int i, s = 0, n;
    for (n = 1; n <= 20; n++) {
        for (i = 0; i < 20; i++) { src[i] = (char)(i + n); dst[i] = 0; }
        copy(dst, src, n);
        for (i = 0; i < 20; i++) s += dst[i];
    }
    return s;
}
