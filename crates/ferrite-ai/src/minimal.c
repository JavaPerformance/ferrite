/* O and P move a yellow cell across the screen. The ROM reads the keyboard
   on each interrupt and stores the most recent character at LAST_K. */
#include <stdint.h>

static volatile uint8_t *const last_key = (volatile uint8_t *)23560;
static volatile uint8_t *const row = (volatile uint8_t *)(22528 + 12 * 32);

int main(void)
{
    uint8_t x = 16;
    for (;;) {
        row[x] = 0x70;
        uint8_t key = *last_key;
        if (key) {
            *last_key = 0;
            row[x] = 0;
            if ((key == 'o' || key == 'O') && x > 0) --x;
            if ((key == 'p' || key == 'P') && x < 31) ++x;
        }
    }
}
