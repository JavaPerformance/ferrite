/* Hatch Number Nine. A nine-room pressure board aboard the Oriole. */
#include "../c-kit/display.h"

#define PORT 9
#define STARBOARD 10
/* Each hatch diverts the local jet between two ducts. Its pressure also
   acts on the adjacent cabin (see destination); the little arrows are the
   actual live route predictions used by the crew. */
static const uint8_t normal[9] = {3, 0, 5, PORT, 3, STARBOARD, 3, 6, 5};
static const uint8_t diverted[9] = {1, 2, 1, 4, 5, 4, 7, 8, 7};
static const uint8_t intake[9] = {1, 6, 8, 0, 7, 2, 3, 4, 5};
static const uint8_t starting[6] = {0, 6, 1, 2, 8, 7};
static const uint8_t px[9] = {6, 15, 24, 6, 15, 24, 6, 15, 24};
static const uint8_t py[9] = {6, 6, 6, 11, 11, 11, 16, 16, 16};
uint8_t doors[9], room[6], arrive[6], rescued, casualties, ended, focus, operation;
uint16_t ticks;
static uint8_t prior, dirty, crew_dirty;

uint8_t destination(uint8_t r) {
    uint8_t jet = doors[r] ^ doors[intake[r]];
    /* The centre has a second feed into the north cabin. Every outer
       valve also supplies one other cabin. */
    if (r == 1)
        jet ^= doors[4];
    return jet ? diverted[r] : normal[r];
}

void hatch_reset(uint8_t op) {
    uint8_t i;
    for (i = 0; i < 9; ++i)
        doors[i] = 0;
    for (i = 0; i < 6; ++i) {
        room[i] = starting[i];
        arrive[i] = 23 + i * 9;
    }
    operation = op;
    doors[(4 + op) % 9] = 1;
    focus = 4;
    ticks = 0;
    rescued = 0;
    casualties = 0;
    ended = 0;
    dirty = 1;
    crew_dirty = 1;
}

void hatch_step(uint8_t p) {
    uint8_t i, d, x = focus % 3;
    if ((p & UP) && focus >= 3)
        focus -= 3;
    if ((p & DOWN) && focus < 6)
        focus += 3;
    if ((p & LEFT) && x)
        --focus;
    if ((p & RIGHT) && x < 2)
        ++focus;
    if (p & FIRE) {
        doors[focus] ^= 1;
        press_ping(10);
        dirty = 1;
    }
    if (p)
        dirty = 1;
    ++ticks;
    for (i = 0; i < 6; ++i)
        if (room[i] < 9) {
            if (--arrive[i] == 0) {
                d = destination(room[i]);
                room[i] = d;
                if (d >= PORT) {
                    if (d == (i < 3 ? PORT : STARBOARD))
                        ++rescued;
                    else
                        ++casualties;
                }
                arrive[i] = 38 - operation * 5 + i * 2;
                crew_dirty = 1;
            }
        }
    if (casualties || rescued == 6 || ticks >= 750)
        ended = 1;
}

static uint8_t pointing(uint8_t r) {
    uint8_t d = destination(r);
    if (d == PORT)
        return 157;
    if (d == STARBOARD)
        return 158;
    if (d == r + 3)
        return 150;
    if (d + 3 == r)
        return 149;
    return d < r ? 157 : 158;
}

static void diagram(void) {
    uint8_t i;
    kit_cls(0);
    TEXT("HATCH NUMBER NINE", 1, 0, WHITE);
    TEXT("ORIOLE", 23, 0, CYAN);
    TEXT("AMBER < PORT", 1, 2, GOLD);
    TEXT("STBD > CYAN", 19, 2, CYAN);
    for (i = 0; i < 9; ++i) {
        if (i % 3 != 2)
            rule(px[i] + 1, py[i], 8, BLUE);
        if (i < 6) {
            TILE(131, px[i], py[i] + 1, BLUE);
            TILE(131, px[i], py[i] + 2, BLUE);
            TILE(131, px[i], py[i] + 3, BLUE);
        }
    }
    TILE(157, 1, 11, GOLD);
    TILE(158, 30, 11, CYAN);
    TEXT("O/P Q/A SELECT   SPACE DIVERT", 1, 20, WHITE);
    TEXT("SAFE     SHIFT", 1, 22, GREEN);
    MARK(operation + 1, 16, 22, GOLD);
}

static void gates(void) {
    uint8_t i;
    for (i = 0; i < 9; ++i) {
        TILE(doors[i] ? 146 : 147, px[i] - 1, py[i], focus == i ? 112 : CYAN);
        TILE(pointing(i), px[i], py[i], focus == i ? GOLD : WHITE);
    }
    dirty = 0;
}

static void people(void) {
    uint8_t i, j, amber, blue;
    for (i = 0; i < 9; ++i) {
        amber = 0;
        blue = 0;
        for (j = 0; j < 6; ++j)
            if (room[j] == i) {
                if (j < 3)
                    ++amber;
                else
                    ++blue;
            }
        TILE(amber ? 155 : ' ', px[i] - 2, py[i] - 1, GOLD);
        TILE(amber ? '0' + amber : ' ', px[i] - 1, py[i] - 1, GOLD);
        TILE(blue ? 155 : ' ', px[i], py[i] - 1, CYAN);
        TILE(blue ? '0' + blue : ' ', px[i] + 1, py[i] - 1, CYAN);
    }
    MARK(rescued, 6, 22, GREEN);
    TEXT("/6", 7, 22, GREEN);
    crew_dirty = 0;
}

int main(void) {
    uint8_t k, p, title = 1;
    desk();
    kit_cls(0);
    press_heading();
    TEXT("H A T C H   N U M B E R   9", 2, 4, CYAN);
    rule(2, 6, 28, WHITE);
    TEXT("Six crew drift around nine rooms", 0, 8, WHITE);
    TEXT("Send amber left, cyan right.", 1, 10, GOLD);
    TEXT("Each arrow predicts the exit.", 1, 12, WHITE);
    TEXT("Every valve turns nearby jets.", 1, 14, CYAN);
    TEXT("O/P Q/A select   SPACE divert", 1, 17, WHITE);
    TEXT("SPACE to board the Oriole", 2, 21, GREEN);
    for (;;) {
        kit_wait_frames(2);
        k = kit_read_input();
        p = k & ~prior;
        prior = k;
        if (title || ended) {
            if (p & FIRE) {
                if (!title && rescued == 6)
                    operation = (operation + 1) % 3;
                title = 0;
                hatch_reset(operation);
                diagram();
                gates();
                people();
            }
        } else {
            hatch_step(p);
            if (dirty)
                gates();
            if (crew_dirty)
                people();
            if (ended) {
                if (rescued == 6)
                    TEXT("ALL CREW HOME. SPACE: NEXT WATCH", 0, 20, GREEN);
                else
                    TEXT("RESCUE LOST. SPACE TO TRY AGAIN ", 0, 20, RED);
            }
        }
    }
}
