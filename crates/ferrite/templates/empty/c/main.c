/* A new game on the Ferrite Game Kit: a starry sky and a ship you move
   with the keys (O P Q A, SPACE beeps) or a joystick, at 50 frames a
   second; double buffered on the 128K, racing the beam on the 48K.
   Change it and save: live reload puts the change into the running game.
   Every kit_ routine is the Kit's (kit/*.asm; kit.h is made from their
   ;@ lines), gfx_ship is gfx/sprites.art. */
#include <stdint.h>
#include "kit.h"
#include "asm.h"

#define SHIP 0                  /* the ship's sprite slot */

uint8_t ship_x = 120;           /* where the ship is (pixels) */
uint8_t ship_y = 100;
uint16_t ticks;                 /* frames of the main loop */

/* SPACE: a short beep (frames, period, sweep, volume and flags). */
static const kit_sfx_step sfx_beep[] = {
    {6, 60, 4, 12 * KIT_SFX_VOL},
    {KIT_SFX_END},
};

static const char title[] = "MY NEW GAME" KIT_TXT_NL_S "O P Q A MOVE  SPACE BEEPS";

/* The background: a few stars (tile 128) on black. */
static void draw_sky(void)
{
    uint8_t *map = &kit_bg_map[0][0];
    uint8_t *attr = &kit_bg_attr[0][0];
    for (uint16_t i = 0; i < 768; i++) {
        uint8_t r = kit_rand();
        map[i] = (i >= 64 && r < 12) ? 128 : 0;
        attr[i] = (r & 1) ? KIT_INK_CYAN : KIT_BRIGHT | KIT_INK_WHITE;
    }
}

/* One frame of the game: move the ship with what is held (k). */
void move_ship(uint8_t k)
{
    if ((k & KIT_IN_RIGHT) && ship_x < 238)
        ship_x += 2;
    if ((k & KIT_IN_LEFT) && ship_x >= 2)
        ship_x -= 2;
    if ((k & KIT_IN_DOWN) && ship_y < 175)
        ship_y += 2;
    if ((k & KIT_IN_UP) && ship_y >= 18)
        ship_y -= 2;
    if (kit_in_new & KIT_IN_FIRE)
        kit_sfx_play(sfx_beep, 1);
    kit_spr[SHIP].x = ship_x;
    kit_spr[SHIP].y = ship_y;
}

int main(void)
{
    kit_setup();                /* the Kit: machine, input, sound, background, sprites */
    kit_srand(0x2026);
    draw_sky();
    kit_cls(0);
    kit_bg_draw_rows(0, 24);
    kit_print_str(title, 0, 0, KIT_BRIGHT | KIT_INK_YELLOW);
    kit_start();                /* double buffering on the 128K */
    kit_spr_set(SHIP, ship_x, ship_y, gfx_ship, KIT_SPR_OWN_INK, KIT_BRIGHT | KIT_INK_WHITE);
    for (;;) {
        kit_frame_begin();      /* wait for the frame, draw the sprites */
        uint8_t k = kit_frame_end();   /* finish the screen, read the keys */
        move_ship(k);
        ticks++;
    }
}
