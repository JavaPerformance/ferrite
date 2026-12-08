/* Skerry Post: the island mail by air, on the Ferrite Game Kit (Kit 7).
   The game logic is C; the Kit flies the plane (flight.asm: a fixed
   25 Hz step whatever the frame rate), draws the view in whole cells
   (solid.asm's sd_cells: the banked horizon, sky and sea as attributes,
   pixels only where the horizon crosses a cell; world.asm: the islands,
   strips and threshold bars as ground polygons of cells) and the panel
   (panel.asm), and runs the front end (Kit 5). Design: README.md. */
#include <stdint.h>
#include "kit.h"
#include "asm.h"

#define ISLES 4
#define PANEL (KIT_INK_WHITE)
#define MSG_TIME 50     /* updates a message stays: 4 seconds */
#define HOP 50          /* a touchdown sooner after the lift-off (frames) is a hop */
#define RATE 4          /* frames an update: 12.5 fps where it fits (docs/kit2/PROGRESS.md, K7 second pass) */
#define POSTS 9         /* the landmarks (data.asm's posts) */
#define SEA 0x49        /* the sea's cells (view_colours) */
#define CREST 0x4F      /* a wave crest's: white on the sea's blue */

kit_fl_state plane;
kit_sd_hz hz;
uint8_t game_over;
uint8_t score[3];
uint8_t autoplay;
uint8_t lives;
uint8_t target;         /* the island the post goes to */
uint8_t landed_on;      /* the island last landed on (0xFF: none) */
uint8_t last_score;     /* the last landing's points */
uint16_t ticks;
uint16_t leg;           /* updates since the post was taken on */
static uint8_t dirty;   /* the panel's text: screens still to print it on */
static const char *msg;
static uint8_t msg_t;   /* updates the message has left */
static uint8_t air;     /* frames since the lift-off (at most 255) */
static const char blank[] = "                               ";

static kit_pn_inst p_spd = { 0, 4, 17, 3, PANEL | KIT_BRIGHT, 0, 0xFFFF, 0xFFFF };
static kit_pn_inst p_alt = { 0, 13, 17, 4, PANEL | KIT_BRIGHT, 0, 0xFFFF, 0xFFFF };
static kit_pn_inst p_hdg = { 0, 23, 17, 3, PANEL | KIT_BRIGHT, 0, 0xFFFF, 0xFFFF };
static kit_pn_inst p_tape = { 0, 11, 16, 9, KIT_INK_YELLOW | KIT_BRIGHT, 0, 0xFFFF, 0xFFFF };
static kit_pn_inst p_thr = { 0, 4, 19, 8, KIT_PAPER_GREEN | KIT_BRIGHT, KIT_PAPER_BLUE, 0xFFFF, 0xFFFF };
static kit_pn_inst p_stall = { 0, 26, 19, 5, KIT_PAPER_RED | KIT_INK_WHITE | KIT_BRIGHT, 0, 0xFFFF, 0xFFFF };

static uint16_t metres(uint8_t *v)
{
    return v[1] | (uint16_t)v[2] << 8;
}

/* On Ness's strip at its threshold, facing north, the engine idle. */
static void spawn(void)
{
    kit_fl_init(&plane, (kit_fl_craft *)&tern);
    plane.x[1] = 8000 & 255;
    plane.x[2] = 8000 >> 8;
    plane.y[1] = 7760 & 255;
    plane.y[2] = 7760 >> 8;
    leg = 0;
}

static void say(const char *m)
{
    msg = m;
    msg_t = MSG_TIME;
    dirty = 2;
}

static void add_points(uint8_t p)
{
    uint8_t v[3] = { 0, 0, 0 };
    v[1] = p / 100;
    p = p % 100;
    v[2] = (p / 10) << 4 | (p % 10);
    kit_bcd_add(score + 2, v + 2, 3);
    dirty = 2;
}

static void lose(const char *m)
{
    say(m);
    lives--;
    if (!lives)
        game_over = 1;
    else
        spawn();
}

/* A touchdown: on which strip, and how well; the post delivered if it
   is the right one (its points: the landing's and the time's). */
static void touchdown(void)
{
    uint8_t i, reason, on = 0xFF;
    for (i = 0; i < ISLES; i++)
        if (kit_wd_runway(&plane, (kit_wd_rwy *)&runways[i], 0, 0))
            on = i;
    if (plane.flags & KIT_FL_CRASH) {
        lose(on == 0xFF ? "CRASHED INTO THE SEA        " : "CRASHED: TOO HARD OR BANKED ");
        return;
    }
    if (air < HOP)
        return;
    landed_on = on;
    if (landed_on == 0xFF) {
        lose("DITCHED IN THE SEA          ");
        return;
    }
    last_score = kit_fl_judge(&plane, &reason);
    if (landed_on != target) {
        say(reason ? "LANDED, NOT SMOOTHLY        " : "LANDED                      ");
        return;
    }
    add_points(last_score);
    add_points(leg < 1500 ? 100 - leg / 15 : 0);
    say(reason == 0 ? "POST DELIVERED: SMOOTH       " : reason == 1 ? "POST DELIVERED: HARD         " : "POST DELIVERED: UNTIDY       ");
    target++;
    if (target == ISLES)
        target = 0;
    leg = 0;
}

static void labels(void)
{
    kit_print_str("SPD\x01\x09\x11" "ALT\x01\x13\x11" "HDG", 0, 17, PANEL, 0, 0, 0);
    kit_print_str("THR\x01\x0E\x13" "TO\x01\x1A\x13" "STALL", 0, 19, PANEL, 0, 0, 0);
    kit_print_str("SCORE\x01\x10\x15" "PLANES", 0, 21, PANEL, 0, 0, 0);
}

/* The screen: the panel's labels, both screens (sd_cells paints the
   view's cells every update). */
static void setup(void)
{
    kit_cls(0);
    labels();
    kit_copy_screen();
    kit_pn_reset(&p_spd);
    kit_pn_reset(&p_alt);
    kit_pn_reset(&p_hdg);
    kit_pn_reset(&p_tape);
    kit_pn_reset(&p_thr);
    kit_pn_reset(&p_stall);
}

static void draw_panel(void)
{
    kit_pn_digits(&p_spd, plane.v >> 7);
    kit_pn_digits(&p_alt, metres(plane.h));
    kit_pn_digits(&p_hdg, ((plane.psi >> 8) * 45) >> 5);
    kit_pn_tape(&p_tape, plane.psi >> 8, compass);
    kit_pn_bar(&p_thr, plane.thr);
    kit_pn_light(&p_stall, plane.flags & KIT_FL_STALL);
    if (msg_t && !--msg_t) {
        msg = blank;
        dirty = 2;
    }
    if (dirty) {
        dirty--;
        kit_print_str((const char *)&isle_names[target * 6], 17, 19, KIT_INK_YELLOW | KIT_BRIGHT, 0, 0, 0);
        kit_print_bcd(score, 3, 6, 21, KIT_INK_WHITE | KIT_BRIGHT);
        kit_print_u8(lives, 23, 21, KIT_INK_CYAN | KIT_BRIGHT);
        if (msg)
            kit_print_str(msg, 0, 23, KIT_INK_GREEN | KIT_BRIGHT, 0, 0, 0);
    }
}

/* The attract mode's pilot (the front end's: its bits go in through
   in_force): the throttle open, the take-off at 30 m/s, a climb to
   150 m that keeps the speed above 30 m/s, and a lazy circuit; the
   speed kept near 40 m/s. */
uint8_t auto_keys(void)
{
    uint8_t vh = plane.v >> 8;
    uint16_t alt = metres(plane.h);
    uint8_t k = 0;
    if (plane.flags & KIT_FL_GROUND) {
        if (plane.thr < 248)
            return KIT_IN_FIRE | KIT_IN_UP;
        if (vh >= 30 && plane.gam < 600)
            return KIT_IN_DOWN;
        return 0;
    }
    if (vh < 30) {
        if (plane.gam > -300)
            k = KIT_IN_UP;
    } else if (alt < 120) {
        if (plane.gam < 500)
            k = KIT_IN_DOWN;
    } else if (alt > 180) {
        if (plane.gam > -400)
            k = KIT_IN_UP;
    } else if (plane.gam > 200) {
        k = KIT_IN_UP;
    } else if (plane.gam < -200) {
        k = KIT_IN_DOWN;
    } else if (vh > 44 && plane.thr > 60) {
        k = KIT_IN_FIRE | KIT_IN_DOWN;
    } else if (vh < 36 && plane.thr < 240) {
        k = KIT_IN_FIRE | KIT_IN_UP;
    }
    if (alt > 100 && (ticks & 255) < 80)
        k |= KIT_IN_RIGHT;
    return k;
}

/* Everything before the first page: the Kit, the view's tables and
   view, the hi-scores. */
void skerry_init(void)
{
    kit_init();
    kit_sav_init();
    kit_mirror();
    kit_input_init();
    kit_snd_init();
    kit_mx_init();
    kit_gx_init();
    kit_sd_init();          /* (sd_cpoly's edge masks) */
    kit_sd_view((void *)view_box);
    kit_db_enable(1);
    kit_fr_init(RATE);
    kit_hs_init(skerry_best);
}

/* The front end (games/kit/front.asm; the record is skerry_game in
   cold.asm) calls these. A new game: mode 1 is the attract mode (the
   pilot flies), 0 a player's. */
void start(uint8_t mode)
{
    autoplay = mode;
    setup();
    lives = 3;
    score[0] = score[1] = score[2] = 0;
    game_over = 0;
    target = 1;
    landed_on = 0xFF;
    ticks = 0;
    say("THE POST IS ON BOARD          ");
    air = 0;
    spawn();
}

/* How far island i is (m, the larger of east and north): the detail
   drawn goes by it (the strip within 1500 m, its bar and landmarks
   within 800 m, the island's six sides within 1500 m, else four:
   farther, they would be a few cells, for the cost of their corners). */
static uint16_t far(uint8_t i)
{
    uint16_t x = metres(plane.x), y = metres(plane.y);
    uint16_t cx = isles[i].cx, cy = isles[i].cy;
    uint16_t dx = x > cx ? x - cx : cx - x;
    uint16_t dy = y > cy ? y - cy : cy - y;
    return dx > dy ? dx : dy;
}

/* One update (A: the frames since the last): the picture of the last
   step on the hidden screen, then the controls and the steps. */
void frame(uint8_t el)
{
    uint8_t i, ev, near;
    uint16_t d;
    kit_fr_begin();
    kit_fl_camera(&plane, &hz, (kit_fl_view *)&sea_view);
    kit_sd_cells(&hz, (void *)view_colours);
    near = 0;
    for (i = 0; i < ISLES; i++) {
        d = far(i);
        kit_wd_ground((kit_wd_poly *)(d < 1500 ? &isles[i] : &shapes[i]));
        if (d < 1500)
            kit_wd_ground((kit_wd_poly *)&strips[i]);
        if (d < 800) {
            kit_wd_ground((kit_wd_poly *)&bars[i]);
            near |= 1 << i;
        }
    }
    for (i = 0; i < POSTS; i++)
        if (near & (1 << post_isle[i]))
            kit_wd_post((kit_wd_mark *)&posts[i]);
    if (!(plane.flags & KIT_FL_GROUND))
        kit_wd_waves(SEA, CREST);   /* (on a strip the sea is a line) */
    draw_panel();
    kit_db_end();
    kit_fl_controls(&plane, kit_in_now, kit_in_new);
    ev = kit_fl_run(&plane, el);
    if (ev & KIT_FL_EV_LIFT)
        air = 0;
    if (ev & KIT_FL_EV_TOUCH)
        touchdown();
    if (!(plane.flags & KIT_FL_GROUND))
        air = air < 255 - 16 ? air + el : 255;
    else if (!msg_t && plane.v < 256 && plane.thr < 8 && !(ticks & 63))
        say("FIRE WITH UP: THE THROTTLE   ");     /* (stopped: how to go) */
    ticks++;
    leg++;
}

int main(void)
{
    skerry_init();
    kit_fe_run(&skerry_game);
}
