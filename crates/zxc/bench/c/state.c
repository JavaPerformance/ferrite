// A switch-driven state machine: a tokenizer counting numbers, words
// and their lengths over a text, run 20 times.
// expect: 4486
#define MARK(n) (*(volatile unsigned char *)23728 = (n))

static const char text[] = "LET score = score + 10 : IF lives > 0 THEN GO TO 200 ' 3 bonus items, 25 points each; "
                           "PRINT AT 21,0; \"HI\"; 9999 : BEEP 1, 12 : REM end of frame 42";

unsigned words, numbers, longest, other;

void scan(const char *s)
{
    unsigned char state = 0, len = 0;
    for (;;) {
        char c = *s++;
        unsigned char cls = c == 0 ? 3 : (c >= '0' && c <= '9') ? 1 : ((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z')) ? 2 : 0;
        switch (state) {
        case 0:
            if (cls == 1) { state = 1; len = 1; }
            else if (cls == 2) { state = 2; len = 1; }
            else if (cls == 0) other++;
            break;
        case 1:
            if (cls == 1) len++;
            else { numbers++; state = 0; if (cls == 2) { state = 2; len = 1; } else if (cls == 0) other++; }
            break;
        case 2:
            if (cls == 2 || cls == 1) len++;
            else { words++; if (len > longest) longest = len; state = 0; if (cls == 0) other++; }
            break;
        }
        if (cls == 3)
            break;
    }
}

int main(void)
{
    unsigned char i;
    MARK(1);
    for (i = 0; i < 20; i++)
        scan(text);
    MARK(2);
    return words * 7 + numbers * 3 + longest + other;
}
