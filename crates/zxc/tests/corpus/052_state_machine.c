// expect: 121
// host: yes
/* Sum the integers in a string with a small state machine. */
enum state { SKIP, NUM, NEG };

int sum_numbers(const char *s)
{
    enum state st = SKIP;
    int total = 0, cur = 0, sign = 1;
    for (;; s++) {
        char c = *s;
        int digit = c >= '0' && c <= '9';
        switch (st) {
        case SKIP:
            if (digit) { cur = c - '0'; sign = 1; st = NUM; }
            else if (c == '-') st = NEG;
            break;
        case NEG:
            if (digit) { cur = c - '0'; sign = -1; st = NUM; }
            else if (c != '-') st = SKIP;
            break;
        case NUM:
            if (digit) cur = cur * 10 + (c - '0');
            else { total += sign * cur; st = c == '-' ? NEG : SKIP; }
            break;
        }
        if (!c) break;
    }
    return total;
}

int main(void)
{
    return sum_numbers("a12b-3--4 100x7-0 9");
}
