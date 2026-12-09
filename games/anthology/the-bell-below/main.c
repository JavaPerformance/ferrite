/* The Bell Below. A shift at the South Lock caisson, 48K. */
#include "../c-kit/display.h"

uint8_t bell_dispatch(uint8_t waiting, uint8_t second, uint8_t occupied);

static const uint8_t levels[6] = {1, 2, 3, 3, 4, 4};
static const uint8_t shafts[6] = {0, 1, 0, 1, 0, 1};
static const char *const slips[] = {"SHIFT 1  /  THE FIRST SEEP", "SHIFT 2  /  THE BROKEN MAIN",
                                    "SHIFT 3  /  THE DOUBLE BELL"};
uint8_t floor_at[2], target[2], moving[2], load[2];
uint8_t worker[6], ticket_level[6], water[4], open_valve[4];
uint8_t car, shift, rescued, lost, phase, ended, pumped;
uint16_t elapsed;
static uint8_t previous, need_panel, flash, intro;
static uint8_t previous_y[2], displayed_water[4], displayed_valve[4], displayed_people[10];
static uint8_t car_ink[2], previous_load[2];

void bell_reset(uint8_t difficulty) {
    uint8_t i;
    shift = difficulty;
    for (i = 0; i < 6; ++i) {
        worker[i] = 0;
        ticket_level[i] = levels[i];
    }
    if (shift == 2)
        ticket_level[4] = 3;
    for (i = 0; i < 4; ++i) {
        water[i] = i + 1;
        open_valve[i] = 0;
    }
    for (i = 0; i < 2; ++i) {
        floor_at[i] = 0;
        target[i] = 0;
        moving[i] = 0;
        load[i] = 0;
    }
    for (i = 0; i < 10; ++i)
        displayed_people[i] = 255;
    for (i = 0; i < 4; ++i) {
        displayed_water[i] = 255;
        displayed_valve[i] = 255;
    }
    for (i = 0; i < 2; ++i) {
        previous_y[i] = 255;
        previous_load[i] = 255;
        car_ink[i] = 0;
    }
    flash = 0;
    car = 0;
    rescued = 0;
    lost = 0;
    elapsed = 0;
    phase = 0;
    ended = 0;
    pumped = 0;
    need_panel = 1;
}

static void dock(uint8_t c) {
    uint8_t best = 0, i;
    if (floor_at[c] == 0) {
        if (load[c]) {
            worker[load[c] - 1] = 2;
            if (load[c] == 1)
                pumped = 1;
            load[c] = 0;
            ++rescued;
            press_ping(25);
        }
    } else if (!load[c]) {
        for (i = 6; i;) {
            --i;
            if (!worker[i] && shafts[i] == c && ticket_level[i] == floor_at[c]) {
                best = best ? bell_dispatch(best, i + 1, 0) : i + 1;
            }
        }
        if (best) {
            worker[best - 1] = 1;
            load[c] = best;
            press_ping(15);
        }
    }
    need_panel = 1;
}

/* Every flood beat adds to one chamber. An open sluice sends a unit to the
   chamber above it. At the top it escapes; a rescued engineer pumps below. */
void flood_beat(void) {
    uint8_t level = (phase + shift) & 3, i, dest;
    if (water[level] < 12)
        ++water[level];
    for (i = 0; i < 4; ++i) {
        if (open_valve[i] && water[i]) {
            --water[i];
            if (i) {
                dest = i - 1;
                if (water[dest] < 12)
                    ++water[dest];
            }
        }
    }
    if (pumped && water[3])
        --water[3];
    for (i = 0; i < 6; ++i) {
        if (!worker[i] && water[ticket_level[i] - 1] >= 12) {
            worker[i] = 3;
            ++lost;
        }
    }
    ++phase;
    need_panel = 1;
}

void bell_step(uint8_t k) {
    uint8_t c, f;
    ++elapsed;
    if (k & LEFT)
        car = 0;
    if (k & RIGHT)
        car = 1;
    if (k)
        need_panel = 1;
    if (!moving[car]) {
        f = floor_at[car];
        if ((k & UP) && f) {
            target[car] = f - 1;
            moving[car] = 12;
        } else if ((k & DOWN) && f < 4) {
            target[car] = f + 1;
            moving[car] = 12;
        } else if ((k & FIRE) && f) {
            f--;
            open_valve[f] ^= 1;
            press_ping(10);
        }
    }
    for (c = 0; c < 2; ++c)
        if (moving[c]) {
            --moving[c];
            if ((moving[c] & 3) == 0)
                need_panel = 1;
            if (!moving[c]) {
                floor_at[c] = target[c];
                dock(c);
            }
        }
    if (++flash >= (shift == 0 ? 80 : (shift == 1 ? 55 : 38))) {
        flash = 0;
        flood_beat();
    }
    if (lost || rescued == 6) {
        ended = 1;
        need_panel = 1;
    }
}

static uint8_t row(uint8_t floor) { return 5 + floor * 3; }

static void plan(void) {
    uint8_t f;
    kit_cls(0);
    TEXT("THE BELL BELOW", 1, 0, GOLD);
    TEXT("SOUTH LOCK", 21, 0, CYAN);
    TEXT(slips[shift], 1, 2, WHITE);
    for (f = 0; f < 5; ++f) {
        uint8_t y = row(f);
        TILE(f ? '0' + f : 'S', 1, y, GOLD);
        rule(3, y + 1, 26, BLUE);
        TILE(132, 3, y, CYAN);
        TILE(132, 27, y, CYAN);
        TILE(131, 7, y, BLUE);
        TILE(131, 22, y, BLUE);
    }
    TEXT("O/P CAGE   Q/A UP/DOWN", 1, 21, WHITE);
    TEXT("SPACE SLUICE   CREW", 1, 22, CYAN);
    TEXT("/6", 22, 22, GREEN);
}

static void panel(void) {
    uint8_t f, c, i, y, x, n, idx, progress, ink;
    for (c = 0; c < 2; ++c) {
        x = c ? 22 : 7;
        y = row(floor_at[c]);
        ink = c == car ? GOLD : WHITE;
        if (moving[c]) {
            progress = (12 - moving[c]) >> 2;
            if (target[c] > floor_at[c])
                y += progress;
            else
                y -= progress;
        }
        if (previous_y[c] != y || car_ink[c] != ink || previous_load[c] != load[c]) {
            if (previous_y[c] != 255 && previous_y[c] != y) {
                uint8_t old = previous_y[c];
                TILE((old - 5) % 3 == 1 ? 151 : 131, x, old, BLUE);
                TILE((old - 5) % 3 == 1 ? 151 : ' ', x + 1, old, BLUE);
            }
            TILE(130, x, y, ink);
            TILE(load[c] ? '0' + load[c] : ' ', x + 1, y, GREEN);
            previous_y[c] = y;
            car_ink[c] = ink;
            previous_load[c] = load[c];
        }
    }
    for (f = 1; f < 5; ++f) {
        y = row(f);
        for (c = 0; c < 2; ++c) {
            n = 0;
            x = c ? 22 : 7;
            idx = f * 2 + c;
            for (i = 0; i < 6; ++i)
                if (!worker[i] && shafts[i] == c && ticket_level[i] == f)
                    ++n;
            if (displayed_people[idx] != n) {
                TILE(n ? 128 : ' ', x - 2, y, GOLD);
                TILE(n > 1 ? 129 : ' ', x - 1, y, GOLD);
                displayed_people[idx] = n;
            }
        }
        if (displayed_valve[f - 1] != open_valve[f - 1]) {
            TILE(open_valve[f - 1] ? 136 : 135, 12, y, CYAN);
            displayed_valve[f - 1] = open_valve[f - 1];
        }
        if (displayed_water[f - 1] != water[f - 1]) {
            for (i = 0; i < 4; ++i)
                TILE(water[f - 1] > i * 3 ? 133 : ' ', 14 + i, y, water[f - 1] >= 9 ? RED : CYAN);
            displayed_water[f - 1] = water[f - 1];
        }
    }
    MARK(rescued, 21, 22, GREEN);
    if (pumped)
        TEXT("PUMP", 27, 22, GOLD);
    need_panel = 0;
}

int main(void) {
    uint8_t keys, press;
    desk();
    kit_cls(0);
    press_heading();
    TEXT("T H E   B E L L   B E L O W", 2, 4, GOLD);
    rule(2, 6, 28, CYAN);
    TEXT("Six miners. Two lifts. One leak.", 0, 8, WHITE);
    TEXT("Collect at a landing and bring", 1, 10, WHITE);
    TEXT("each miner back to surface S.", 1, 11, WHITE);
    TEXT("Miner 1 can run the deep pump.", 1, 13, GREEN);
    TEXT("Open valves to drain water up.", 1, 15, CYAN);
    TEXT("O/P cage   Q/A move   SPACE act", 0, 18, GOLD);
    TEXT("Ring SPACE to take first shift", 1, 21, WHITE);
    intro = 1;
    shift = 0;
    for (;;) {
        kit_wait_frames(2);
        keys = kit_read_input();
        press = keys & ~previous;
        previous = keys;
        if (intro || ended) {
            if (press & FIRE) {
                if (!intro && rescued == 6) {
                    if (++shift == 3)
                        shift = 0;
                }
                intro = 0;
                flash = 0;
                bell_reset(shift);
                plan();
                panel();
            }
        } else {
            bell_step(press);
            if (need_panel)
                panel();
            if (ended) {
                if (rescued == 6)
                    TEXT("ALL SIX SAFE! SPACE: NEXT SHIFT", 0, 20, GREEN);
                else
                    TEXT("LANDING FLOODED. SPACE: RETRY  ", 0, 20, RED);
            }
        }
    }
}
