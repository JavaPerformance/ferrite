/* Shingle Treaty. Four delegations sail to the island's long quay. */
#include "../c-kit/display.h"

static const uint8_t lanes[4] = {2, 6, 10, 14};
static const uint8_t bars[4] = {6, 17, 7, 18};
static const char *const tides[4] = {"NORTH", "EAST ", "SOUTH", "WEST "};
uint8_t stones[384], chart[384];
uint8_t tide, days, stock, agreed, signatures, won, finished, cx, cy;
static uint8_t last;

static uint16_t cell(uint8_t x, uint8_t y) { return (uint16_t)y * 24 + x; }

/* A boat draws a straight fairway through its bay, then follows the island
   quay. A wall in the fairway blocks passage. A wall beside its bar shelters
   the approach in every tide. One bay gets a natural lee each tide. */
uint8_t route_open(uint8_t bay) {
    uint8_t x, y = lanes[bay], b = bars[bay];
    uint8_t left = (bay & 1) ? 13 : 1, right = (bay & 1) ? 22 : 11;
    for (x = left; x <= right; ++x)
        if (stones[cell(x, y)])
            return 0;
    return (bay == tide || stones[cell(b, y - 1)] || stones[cell(b, y + 1)]) ? 1 : 0;
}

void treaty_reset(void) {
    uint16_t i;
    uint8_t y, x, lane;
    for (i = 0; i < 384; ++i)
        stones[i] = 0;
    for (y = 0; y < 16; ++y)
        for (x = 0; x < 24; ++x) {
            lane = y >> 2;
            i = cell(x, y);
            if (x == 12)
                chart[i] = 142;
            else if (y == lanes[lane]) {
                if (x == bars[lane])
                    chart[i] = 159;
                else if (x == ((lane & 1) ? 22 : 1))
                    chart[i] = 139;
                else
                    chart[i] = 133;
            } else if (((x + 3 * y) & 7) == 0)
                chart[i] = 140;
            else
                chart[i] = 152;
        }
    tide = 0;
    days = 0;
    stock = 6;
    signatures = 0;
    agreed = 0;
    won = 0;
    finished = 0;
    cx = 6;
    cy = 1;
}

uint8_t treaty_turn(uint8_t wait) {
    uint8_t i;
    uint16_t p = cell(cx, cy);
    if (!wait) {
        if (chart[p] == 142 || chart[p] == 139 || chart[p] == 140)
            return 0;
        if (stones[p]) {
            stones[p] = 0;
            ++stock;
        } else {
            if (!stock)
                return 0;
            stones[p] = 1;
            --stock;
        }
    }
    tide = (tide + 1) & 3;
    ++days;
    agreed = 0;
    for (i = 0; i < 4; ++i)
        agreed += route_open(i);
    if (agreed == 4)
        ++signatures;
    else
        signatures = 0;
    if (signatures >= 2) {
        won = 1;
        finished = 1;
    }
    if (days == 12)
        finished = 1;
    return 1;
}

static void draw(uint8_t x, uint8_t y) {
    uint16_t p = cell(x, y);
    uint8_t g = stones[p] ? 141 : chart[p], ink = BLUE;
    if (g == 159 || g == 141)
        ink = GOLD;
    else if (g == 142 || g == 139)
        ink = WHITE;
    else if (g == 140)
        ink = PINK;
    else if (g == 133)
        ink = CYAN;
    if (x == cx && y == cy)
        ink = (ink & 7) | 88;
    TILE(g, x + 1, y + 3, ink);
}

static void report(void) {
    uint8_t i;
    TEXT(tides[tide], 26, 4, CYAN);
    MARK(stock, 27, 8, GOLD);
    kit_print_u8(12 - days, 26, 12, WHITE);
    for (i = 0; i < 4; ++i)
        TILE(route_open(i) ? 139 : 159, 26 + (i & 1) * 2, 15 + (i >> 1),
             route_open(i) ? GREEN : RED);
    TEXT(signatures >= 2 ? "2/2" : (signatures ? "1/2" : "0/2"), 26, 19, GREEN);
    if (finished)
        TEXT(won ? "ACCORD SIGNED! SPACE TO REPLAY" : "STORM AT SEA. SPACE TO RETRY  ", 1, 21,
             won ? GREEN : RED);
}

static void board(void) {
    uint8_t x, y;
    kit_cls(0);
    TEXT("SHINGLE TREATY", 1, 0, WHITE);
    TEXT("THE FOUR DELEGATIONS", 1, 1, CYAN);
    for (y = 0; y < 16; ++y)
        for (x = 0; x < 24; ++x)
            draw(x, y);
    TEXT("TIDE", 26, 3, WHITE);
    TEXT("STONE", 26, 7, GOLD);
    TEXT("DAYS", 26, 11, WHITE);
    TEXT("SAILS", 26, 14, WHITE);
    TEXT("SEALS", 26, 18, GREEN);
    TEXT("O/P Q/A move   SPACE build/lift", 0, 21, WHITE);
    TEXT("WAIT: ring the island quay", 1, 22, CYAN);
    report();
}

int main(void) {
    uint8_t k, p, ox, oy, title = 1;
    desk();
    kit_cls(0);
    press_heading();
    TEXT("S H I N G L E   T R E A T Y", 2, 4, CYAN);
    rule(2, 6, 28, GOLD);
    TEXT("Four boats need one safe harbour", 0, 8, WHITE);
    TEXT("Build BESIDE each gold shoal,", 1, 10, GOLD);
    TEXT("one cell above or below it.", 1, 11, GOLD);
    TEXT("A wall IN a lane blocks a boat.", 0, 13, WHITE);
    TEXT("All four must sail for 2 tides.", 0, 15, WHITE);
    TEXT("SPACE on the quay waits a tide.", 0, 17, CYAN);
    TEXT("Twelve tides. Six stones. SPACE", 0, 21, GREEN);
    for (;;) {
        kit_wait_frames(1);
        k = kit_read_input();
        p = k & ~last;
        last = k;
        if (!p)
            continue;
        if (title || finished) {
            if (p & FIRE) {
                title = 0;
                treaty_reset();
                board();
            }
            continue;
        }
        ox = cx;
        oy = cy;
        if ((p & RIGHT) && cx < 23)
            ++cx;
        if ((p & LEFT) && cx)
            --cx;
        if ((p & DOWN) && cy < 15)
            ++cy;
        if ((p & UP) && cy)
            --cy;
        if (ox != cx || oy != cy) {
            draw(ox, oy);
            draw(cx, cy);
        }
        if (p & FIRE) {
            if (treaty_turn(cx == 12)) {
                draw(cx, cy);
                report();
                press_ping(24);
            } else
                press_ping(80);
        }
    }
}
