/* Gauges and a status display on the Ferrite Game Kit, built the way
   Gauges (games/gauges) is: each instrument is a task of the frame
   scheduler with its own rate, so no frame draws everything at once.
     the dial's needle   every frame (only when it moved)
     the bar gauge       every 2nd frame
     the readout         every 5th frame
     the clock           every 25th frame
   What they show, `speed`, rises and falls by itself; change how in
   update() and save: live reload puts it into the running program. */
#include <stdint.h>
#include "kit.h"

#define DIAL_X 72       /* the dial's centre and radius (pixels) */
#define DIAL_Y 100
#define DIAL_R 44
#define BAR_COL 16      /* the bar gauge: 16 cells from column 16, row 9 */
#define BAR_ROW 9

uint8_t speed;          /* what the gauges show, 0-255 */
uint16_t seconds;       /* the clock */
uint16_t ticks;         /* main loop iterations (the tests read it) */
static uint8_t phase;   /* where speed is in its swing */
static uint8_t needle_x = DIAL_X, needle_y = DIAL_Y;   /* the needle's end as drawn */
static uint8_t bar_drawn = 255;     /* the bar's cells as drawn */
static uint8_t frames;  /* frames into this second */

/* What the gauges show: here a swing up and down (the Kit's sine). */
static void update(uint8_t el)
{
    phase += el;
    speed = 128 + kit_mx_sin(phase);
}

/* The needle's end for a value: from the lower left (0) round to the
   lower right (255), three quarters of a turn (256 is a whole turn). */
static void needle_end(uint8_t v, uint8_t *x, uint8_t *y)
{
    uint8_t angle = 160 - (uint8_t)((uint16_t)v * 3 / 4);
    *x = DIAL_X + (int8_t)(kit_mx_mul8s(kit_mx_cos(angle), DIAL_R - 6) >> 7);
    *y = DIAL_Y - (int8_t)(kit_mx_mul8s(kit_mx_sin(angle), DIAL_R - 6) >> 7);
}

/* Every frame: the needle, XORed off and on again when it moved. */
static void dial_task(uint8_t el)
{
    update(el);
    uint8_t x, y;
    needle_end(speed, &x, &y);
    if (x == needle_x && y == needle_y)
        return;
    uint16_t centre = (DIAL_X << 8) | DIAL_Y;
    kit_gx_line(centre, (needle_x << 8) | needle_y);   /* off */
    kit_gx_line(centre, (x << 8) | y);                 /* on */
    needle_x = x;
    needle_y = y;
}

/* Every 2nd frame: the bar, one cell for each 16, green, yellow, red. */
static void bar_task(uint8_t el)
{
    uint8_t cells = speed >> 4;
    if (cells == bar_drawn)
        return;
    bar_drawn = cells;
    uint8_t colour = cells < 10 ? KIT_PAPER_GREEN : cells < 13 ? KIT_PAPER_YELLOW : KIT_PAPER_RED;
    if (cells)
        kit_fill_attr(BAR_COL, BAR_ROW, cells, 2, colour | KIT_BRIGHT);
    if (cells < 16)
        kit_fill_attr(BAR_COL + cells, BAR_ROW, 16 - cells, 2, KIT_PAPER_BLUE);
}

/* Every 5th frame: the number. */
static void readout_task(uint8_t el)
{
    kit_print_u8(speed, BAR_COL + 6, BAR_ROW + 3, KIT_BRIGHT | KIT_INK_WHITE);
}

/* Every 25th frame: the clock, minutes and seconds. */
static void clock_task(uint8_t el)
{
    frames += el * 25;
    while (frames >= 50) {
        frames -= 50;
        seconds++;
    }
    kit_print_u8(seconds / 60, BAR_COL + 5, BAR_ROW + 8, KIT_INK_CYAN);
    kit_print_u8(seconds % 60, BAR_COL + 9, BAR_ROW + 8, KIT_INK_CYAN);
}

int main(void)
{
    kit_init();                 /* the machine, interrupts, the frame counter */
    kit_mx_init();              /* the maths tables (sines) */
    kit_gx_init();              /* the pixel tables */
    kit_cls(KIT_INK_WHITE);
    kit_print_str("GAUGES AND HUD", 9, 0, KIT_BRIGHT | KIT_INK_YELLOW);
    kit_print_str("SPEED", BAR_COL, BAR_ROW - 2, KIT_INK_WHITE);
    kit_print_str("NOW", BAR_COL, BAR_ROW + 3, KIT_INK_WHITE);
    kit_print_str("TIME    :", BAR_COL, BAR_ROW + 8, KIT_INK_WHITE);
    kit_gx_set_mode(0);         /* OR: the dial's rim and centre */
    kit_gx_circle((DIAL_X << 8) | DIAL_Y, DIAL_R);
    kit_gx_circle((DIAL_X << 8) | DIAL_Y, 3);
    kit_gx_set_mode(1);         /* XOR: the needle comes off by drawing it again */
    kit_fr_init(1);             /* 50 updates a second */
    kit_fr_tasks_init();
    kit_fr_task_add(dial_task, 1, 0);
    kit_fr_task_add(bar_task, 2, 1);
    kit_fr_task_add(readout_task, 5, 3);
    kit_fr_task_add(clock_task, 25, 2);
    for (;;) {
        kit_fr_tasks(kit_fr_update(4));     /* wait for the frame, run what is due */
        ticks++;
    }
}
