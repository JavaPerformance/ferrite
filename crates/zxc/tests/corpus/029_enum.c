// expect: 1280
// host: yes
enum color { RED, GREEN = 10, BLUE, ALPHA = -2, LAST };
enum { K1 = 1 << 3, K2 = K1 * 2 };

const char *names[] = { "red", "green", "blue" };

int code(enum color c)
{
    switch (c) {
    case RED: return 1;
    case GREEN: return 2;
    case BLUE: return 3;
    default: return 0;
    }
}

int main(void)
{
    enum color c = BLUE;
    int r = c * 100 + LAST + 10 * K2;
    r += code(RED) + code(GREEN) * 10 + code(ALPHA) * 1000;
    return r;
}
