/* The ROM has an eight-byte glyph for each printable character.
   Custom tiles and text use the same byte-wide display writer. */
#include <stdint.h>
#include "asm.h"
#define RIGHT 1
#define LEFT 2
#define DOWN 4
#define UP 8
#define FIRE 16
#define RESTART 32
#define MUTE 64
#define WHITE 71
#define YELLOW 70
#define CYAN 69
#define GREEN 68
#define PINK 67
#define RED 66
static const uint8_t blank_tile[8] = {0};
static uint8_t muted;
static void letter(uint8_t x,uint8_t y,char ch,uint8_t ink) {
    paint_tile((uint8_t *)(0x3c00 + (uint16_t)(uint8_t)ch * 8),x,y,ink);
}
static void words(uint8_t x,uint8_t y,const char *s,uint8_t ink) {
    while (*s) letter(x++,y,*s++,ink);
}
static void cue(uint8_t pitch) { if (!muted) click_tone(pitch); }
