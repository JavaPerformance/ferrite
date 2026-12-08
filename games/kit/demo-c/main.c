/* Ferrite Game Kit demo in C: ../demo/main.asm ported. A tile map, text,
   five bouncing sprites over it and one you move (keys O P Q A, SPACE: a
   sound), all at 50 fps; double buffered on the 128K, racing the beam on
   the 48K. Every call goes straight to the Kit routine in the registers
   its contract names (kit.h is generated from the Kit's ;@ lines). */
#include <stdint.h>
#include "kit.h"
#include "asm.h"

#define NBALLS 5
#define SHIP   NBALLS           /* the ship's sprite slot */

static int8_t balls[NBALLS][2]; /* dx, dy */
uint16_t ticks;                 /* main loop iterations (read by the tests) */

static const kit_sfx_step sfx_zap[] = {
    {12, 40, 6, 15 * KIT_SFX_VOL},                    /* rising tone */
    {6, 120, -10, 10 * KIT_SFX_VOL | KIT_SFX_NOISE},  /* noisy tail */
    {KIT_SFX_END},
};

static const char title[] = "FERRITE GAME KIT DEMO" KIT_TXT_NL_S
                            "48K: BEAM RACE  128K: DOUBLE BUF";

static void draw_map(void)
{
    uint8_t *map = &kit_bg_map[0][0];
    uint8_t *attr = &kit_bg_attr[0][0];
    for (uint8_t row = 0; row < 24; row++) {
        for (uint8_t col = 0; col < 32; col++) {
            if (row < 2) {
                /* the HUD: blank */
                *map++ = 0;
                *attr++ = KIT_BRIGHT | KIT_INK_WHITE;
            } else {
                *map++ = ((col ^ row) & 3) + 128; /* tiles 128-131 */
                uint8_t ink = row & 7;
                *attr++ = ink ? ink : KIT_INK_BLUE;
            }
        }
    }
}

static int8_t random_dir(void)
{
    return (kit_rand() & 1) ? 1 : -1;
}

static void move_balls(void)
{
    for (uint8_t i = 0; i < NBALLS; i++) {
        kit_sprite *s = &kit_spr[i];
        int8_t *d = balls[i];
        uint8_t x = s->x + d[0];
        if (x >= 238) {
            d[0] = -d[0];
            x = s->x + d[0];
        }
        s->x = x;
        uint8_t y = s->y + d[1];
        if (y < 16 || y >= 176) {
            d[1] = -d[1];
            y = s->y + d[1];
        }
        s->y = y;
    }
}

static void move_ship(uint8_t k)
{
    kit_sprite *s = &kit_spr[SHIP];
    if ((k & KIT_IN_RIGHT) && s->x < 238)
        s->x += 2;
    if ((k & KIT_IN_LEFT) && s->x >= 2)
        s->x -= 2;
    if ((k & KIT_IN_DOWN) && s->y < 175)
        s->y += 2;
    if ((k & KIT_IN_UP) && s->y >= 18)
        s->y -= 2;
    if (kit_in_new & KIT_IN_FIRE)
        kit_sfx_play(sfx_zap, 1);
}

int main(void)
{
    kit_setup();                    /* init, mirror, input, sound, bg, sprites */
    kit_srand(0x1234);
    draw_map();
    kit_cls(0);
    kit_bg_draw_rows(0, 24);
    kit_print_str(title, 0, 0, KIT_BRIGHT | KIT_INK_YELLOW);
    kit_start();                    /* copy the screen, double buffering on */
    for (uint8_t b = NBALLS; b > 0; b--) {
        uint8_t slot = b - 1;
        uint8_t x = (kit_rand() & 127) + 40;  /* separate statements: C leaves */
        uint8_t y = (kit_rand() & 127) + 20;  /* argument order unspecified */
        kit_spr_set(slot, x, y, gfx_ball, KIT_SPR_OWN_INK, KIT_BRIGHT | KIT_INK_RED);
        balls[slot][0] = random_dir();
        balls[slot][1] = random_dir();
    }
    kit_spr_set(SHIP, 120, 100, gfx_ship, KIT_SPR_OWN_INK, KIT_BRIGHT | KIT_INK_WHITE);
    for (;;) {
        kit_frame_begin();          /* wait, flip, restore, draw the sprites */
        uint8_t k = kit_frame_end();   /* finish the screen, read the keys */
        move_balls();
        move_ship(k);
        ticks++;
    }
}
