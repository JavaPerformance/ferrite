// expect: 2312
// host: yes
int calls;
int t(int v) { calls++; return v; }

int main(void)
{
    int r = 0;
    if (t(0) && t(1)) r += 1;
    if (t(1) && t(1)) r += 2;
    if (t(1) || t(0)) r += 4;
    if (t(0) || t(0)) r += 8;
    r += !t(5) * 16 + !t(0) * 32;
    r += (t(3) && t(4)) * 64;
    r += (t(0) || t(7)) * 128;
    return r * 10 + calls;
}
