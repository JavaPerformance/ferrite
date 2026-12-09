#ifndef ANTHOLOGY_DISPLAY_H
#define ANTHOLOGY_DISPLAY_H
#include <stdint.h>
#include "kit.h"
#include "asm.h"

#define BLUE 65
#define RED 66
#define PINK 67
#define GREEN 68
#define CYAN 69
#define GOLD 70
#define WHITE 71
#define FIRE KIT_IN_FIRE
#define LEFT KIT_IN_LEFT
#define RIGHT KIT_IN_RIGHT
#define UP KIT_IN_UP
#define DOWN KIT_IN_DOWN
#define TILE(ch, x, y, c) kit_print_glyph(ch, x, y, c)
#define TEXT(s, x, y, c) kit_print_str(s, x, y, c)
#define MARK(n, x, y, c) kit_print_glyph('0' + (n), x, y, c)

static void rule(uint8_t x, uint8_t y, uint8_t length, uint8_t ink) {
    while (length) {
        TILE(151, x, y, ink);
        ++x;
        --length;
    }
}

static void desk(void) {
    kit_setup();
    press_font();
}
#endif
