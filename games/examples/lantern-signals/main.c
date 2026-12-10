/* The build packs gfx/harbour.zxa into the game. assets.h declares
 * harbour_pier, the address of its three consecutive 8-byte tiles. */
#include "assets.h"
#include "../../anthology/bare48/play.h"

static const uint8_t call_order[] = {0, 2, 1, 1, 0};
static const char *stations[] = {"WEST", "MID", "EAST"};
uint8_t station, answered, length = 3;

static uint8_t column(uint8_t n) { return 5 + 10 * n; }

static void lantern(uint8_t n, uint8_t lit) {
    paint_tile(harbour_pier, column(n), 9, lit ? YELLOW : CYAN);
}

static void boat(uint8_t ink) {
    paint_tile(harbour_pier + 8, column(station), 13, ink);
}

static void hold(uint8_t beats) {
    while (beats--) next_beat();
}

static void show_call(void) {
    answered = 0;
    letter(8, 6, '0' + answered, WHITE);
    letter(10, 6, '0' + length, WHITE);
    words(2, 4, "WATCH THE LIGHTS        ", YELLOW);
    for (uint8_t i = 0; i < length; ++i) {
        uint8_t n = call_order[i];
        lantern(n, 1);
        words(21, 4, stations[n], YELLOW);
        hold(11);
        lantern(n, 0);
        words(21, 4, "    ", WHITE);
        hold(4);
    }
    words(2, 4, "YOUR TURN               ", GREEN);
}

int main(void) {
    uint8_t previous = 0;
    wipe(7);
    words(2, 1, "LANTERN SIGNALS", YELLOW);
    words(2, 4, "SPACE TO WATCH THE FIRST CALL", GREEN);
    words(2, 6, "ECHO  0/3", WHITE);
    for (uint8_t n = 0; n < 3; ++n) {
        lantern(n, 0);
        words(column(n) - 1, 11, stations[n], WHITE);
    }
    for (uint8_t x = 0; x < 32; ++x)
        paint_tile(harbour_pier + 16, x, 14, CYAN);
    words(2, 18, "O/P SAIL    SPACE SIGNAL", WHITE);
    words(2, 20, "R REPLAYS THE CALL", CYAN);
    boat(WHITE);
    while (!(read_keys() & FIRE)) next_beat();
    while (read_keys() & FIRE) next_beat();
    words(2, 4, "                             ", WHITE);
    show_call();
    for (;;) {
        next_beat();
        uint8_t keys = read_keys();
        /* Act once per press so holding SPACE cannot answer the next signal. */
        uint8_t press = keys & ~previous;
        previous = keys;
        if (press & RESTART) {
            show_call();
        } else if (press & (LEFT | RIGHT)) {
            boat(0);
            if ((press & LEFT) && station > 0) --station;
            if ((press & RIGHT) && station < 2) ++station;
            boat(WHITE);
        } else if (press & FIRE) {
            if (answered == length) {
                length = 3;
                show_call();
            } else if (station != call_order[answered]) {
                words(2, 4, "MISSED - WATCH AGAIN    ", PINK);
                hold(14);
                show_call();
            } else {
                lantern(station, 1);
                hold(4);
                lantern(station, 0);
                ++answered;
                letter(8, 6, '0' + answered, WHITE);
                if (answered == length) {
                    if (length < sizeof(call_order)) {
                        ++length;
                        show_call();
                    } else {
                        words(2, 4, "HOME SAFE!  SPACE AGAIN ", GREEN);
                    }
                }
            }
        }
    }
}
