/* Saltglass: a first-person vector tank game on the Ferrite Game Kit's
   wireframe module (wire.asm, w3_) for the 48K. The Saltglass is a dry
   sea bed fused to glass; feral mining machines roam it. You drive the
   last survey tank: hunt them (crawlers, darts, mantas), use the glass
   shards and the old pylons as cover, watch the radar.

   The view (rows 8-103) is drawn into the Kit's 4 KB shadow buffer
   (W3_ERASE 3) and copied to the screen each update; the panel below
   (radar, gauges, messages) is drawn on the screen itself, only where it
   changes. Every machine and cover piece is a convex model drawn with
   exact hidden lines (make_model's faces; wire.asm culls the back
   faces). The horizon's landmarks are a panorama of lines in their own
   directions, which turns with the tank.

   Controls: O / P turn, Q forward, A back, SPACE fires (Kit input:
   keyboard, Kempston and Sinclair joysticks, redefinable). Kit 5's
   front end runs it all (sg_game in data.asm: start, frame, pilot,
   title). Design: README.md. */
#include <stdint.h>
#include "kit.h"
#include "asm.h"

#define RATE 6                  /* frames an update: 8.3 fps */
#define CAP 8                   /* the most frames one update moves */
#define EYE 96                  /* the gunner's eye above the ground */
#define WMASK 8191              /* the flat wraps round every 8192 units */
#define HALF 4096
#define VIEW_Y0 8
#define VIEW_Y1 103
#define HZ 56                   /* the horizon's row: the view's middle */
#define CX 128
#define FAR 3600                /* nothing is drawn farther away (per axis) */

#define NE 3                    /* machines at once */
#define NO 10                   /* cover pieces */
#define NB 3                    /* enemy shells */
#define ND 5                    /* debris */
#define MAXDRAW 3               /* objects drawn an update at most */

/* Things on the flat. */
typedef struct {
    uint16_t x, z;
    uint8_t yaw;
    uint8_t alive;              /* 0: waiting (timer), 1: active */
    uint8_t hp;
    uint8_t reload;             /* frames to its next shot */
    uint8_t timer;
    uint8_t kind;
    uint8_t shown_yaw;          /* the yaw its axes were made for */
} thing;

typedef struct {
    uint16_t x, z;              /* world */
    int8_t dx, dz;              /* per frame */
    uint8_t life;               /* frames left; 0: free */
} shell;

typedef struct {
    int16_t x, y, z;            /* relative to the burst */
    int8_t vx, vy, vz;
    uint8_t life;
} chip;

static kit_w3_inst cam;
static kit_w3_inst e_inst[NE];
static kit_w3_inst o_inst[NO];

static thing en[NE];
static uint16_t ox[NO], oz[NO];
static uint8_t okind[NO];       /* 0 shard, 1 pylon */

static shell my_shot;
static shell bombs[NB];
static chip chips[ND];
static uint16_t burst_x, burst_z;
uint8_t saltglass_chips;
#define chips_on saltglass_chips

#define px sg_px                 /* the tank (view.asm's variables) */
#define pz sg_pz
static uint16_t yaw16;          /* heading, 8.8 (256ths of a turn) */
static uint8_t yaw;
static uint8_t reload;          /* frames until the gun is ready */
static uint8_t lives;
static uint8_t wave;
static uint8_t left_in_wave;    /* machines still to come this wave */
static uint8_t flash;           /* updates of the hit flash left */
uint8_t saltglass_dead;         /* frames of the death left; 255: game over */
#define dead saltglass_dead
uint8_t score[3];               /* BCD, 6 digits */
uint8_t game_over;
uint8_t autoplay;               /* 1: the attract mode's pilot game */
uint8_t soak;                   /* tests: the pilot drives a player's game, game after game */
uint16_t kills;                 /* (the tests read these) */
uint16_t total_kills;           /* all games since the start */
uint16_t total_hits;
uint16_t games;
uint16_t hits_taken;
uint16_t ticks;
uint8_t drawn;                  /* objects drawn this update */
uint8_t most_drawn;
uint16_t skipped;               /* cover left out for want of time */
static uint8_t frame0;          /* kit_frames when this update began */
static uint8_t blocked;         /* updates since the tank ran into cover */

static uint8_t hud_dirty;
static uint8_t gun_shown = 0xFF;
static uint8_t hint_shown = 0xFF;
static int16_t line[4];
static int16_t pt[3];

/* Sounds: frames, period, sweep, volume and flags. */
static const kit_sfx_step sfx_fire[] = { { 6, 60, 20, 15 * KIT_SFX_VOL | KIT_SFX_NOISE }, { KIT_SFX_END } };
static const kit_sfx_step sfx_boom[] = { { 16, 180, -6, 15 * KIT_SFX_VOL | KIT_SFX_NOISE }, { KIT_SFX_END } };
static const kit_sfx_step sfx_clang[] = { { 4, 30, 2, 12 * KIT_SFX_VOL }, { KIT_SFX_END } };
static const kit_sfx_step sfx_hit[] = { { 30, 240, -4, 15 * KIT_SFX_VOL | KIT_SFX_NOISE }, { KIT_SFX_END } };
static const kit_sfx_step sfx_ready[] = { { 2, 24, 0, 8 * KIT_SFX_VOL }, { KIT_SFX_END } };
static const kit_sfx_step sfx_enemy[] = { { 5, 120, 10, 10 * KIT_SFX_VOL }, { KIT_SFX_END } };

/* A world distance along one axis, -4096..4095 (the flat wraps). */
static int16_t wrapd(uint16_t d)
{
    return (int16_t)((d + HALF) & WMASK) - HALF;
}

static uint16_t absd(int16_t v)
{
    return v < 0 ? (uint16_t)-v : (uint16_t)v;
}

/* An estimate of the length of (dx, dz): max + min / 2. */
static uint16_t dist(int16_t dx, int16_t dz)
{
    uint16_t a = absd(dx), b = absd(dz);
    return a > b ? a + (b >> 1) : b + (a >> 1);
}

/* The heading from one point to another (256ths of a turn, 0 = +z). */
static uint8_t heading(int16_t dx, int16_t dz)
{
    return 64 - kit_mx_atan2_16(dx, dz);
}

/* A step of `n` units along heading `a` (n <= 127). */
static int16_t step_x(uint8_t a, int8_t n)
{
    return kit_mx_mul8s(kit_mx_sin(a), n) >> 7;
}

static int16_t step_z(uint8_t a, int8_t n)
{
    return kit_mx_mul8s(kit_mx_cos(a), n) >> 7;
}

static void axes_yaw(kit_w3_inst *i, uint8_t a)
{
    kit_w3_matrix(a, 0, 0, i->side);
}

/* The cover's footprints (with a margin for the size of a tank) on a
   64 x 64 map of 128-unit cells: 512 bytes, one bit a cell. */
static uint8_t covmap[512];
static const uint8_t bitmask[8] = { 1, 2, 4, 8, 16, 32, 64, 128 };

static uint8_t in_cover(uint16_t x, uint16_t z)
{
    return covmap[((z >> 4) & 0x1F8) | ((x >> 10) & 7)] & bitmask[(x >> 7) & 7];
}

static void mark_cover(uint16_t x, uint16_t z, uint8_t cells)
{
    uint16_t cx = (x >> 7) - cells, cz = (z >> 7) - cells;
    for (uint8_t j = 0; j <= cells * 2; j++) {
        for (uint8_t i = 0; i <= cells * 2; i++) {
            uint16_t gx = (cx + i) & 63, gz = (cz + j) & 63;
            uint16_t idx = gz * 64 + gx;
            covmap[idx >> 3] |= bitmask[idx & 7];
        }
    }
}

/* |wrapd(a - b)| < r for both axes. */
static uint8_t near2(uint16_t x, uint16_t z, uint16_t x2, uint16_t z2, uint16_t r)
{
    return ((x - x2 + r) & WMASK) < r + r && ((z - z2 + r) & WMASK) < r + r;
}

static void add_score(uint8_t hundreds)
{
    uint8_t v[3] = { 0, 0, 0 };
    v[1] = hundreds;            /* BCD hundreds (1-9) */
    kit_bcd_add(score + 2, v + 2, 3);
    hud_dirty |= 1;
}

/* ------------------------------------------------------------- the panel */

#define INK_SKY (KIT_BRIGHT | KIT_INK_YELLOW)
#define INK_GROUND (KIT_BRIGHT | KIT_INK_CYAN)
#define INK_PANEL KIT_INK_GREEN
#define INK_LABEL (KIT_BRIGHT | KIT_INK_GREEN)
#define RADAR_X 216
#define RADAR_Y 148

static void view_colours(uint8_t hurt)
{
    if (hurt) {
        kit_fill_attr(0, 1, 32, 12, KIT_BRIGHT | KIT_INK_WHITE | (KIT_INK_RED << 3));
    } else {
        kit_fill_attr(0, 1, 32, 6, INK_SKY);
        kit_fill_attr(0, 7, 32, 6, INK_GROUND);
    }
}

static void draw_panel(void)
{
    kit_cls(0);
    kit_fill_attr(0, 0, 32, 1, KIT_BRIGHT | KIT_INK_WHITE | (KIT_INK_BLUE << 3));
    view_colours(0);
    kit_fill_attr(0, 13, 32, 11, INK_PANEL);
    kit_print_str("SALTGLASS", 1, 0, KIT_BRIGHT | KIT_INK_YELLOW | (KIT_INK_BLUE << 3), 0, 0, 0);
    kit_print_str("SCORE", 18, 0, KIT_BRIGHT | KIT_INK_WHITE | (KIT_INK_BLUE << 3), 0, 0, 0);
    kit_print_str("TANKS", 1, 15, INK_LABEL, 0, 0, 0);
    kit_print_str("WAVE", 1, 17, INK_LABEL, 0, 0, 0);
    kit_print_str("GUN", 1, 19, INK_LABEL, 0, 0, 0);
    /* the panel's edge and the radar's scope */
    kit_gx_hline(0, 255, 106);
    kit_gx_circle((RADAR_X << 8) | RADAR_Y, 38);
    kit_gx_vline(RADAR_X, RADAR_Y - 42, RADAR_Y - 39);
    kit_gx_plot(RADAR_X, RADAR_Y);
    kit_fill_attr(22, 13, 10, 11, KIT_BRIGHT | KIT_INK_GREEN);
    hud_dirty = 7;
    gun_shown = 0xFF;
    hint_shown = 0xFF;
    sg_bl[0] = 0;               /* no blips drawn on the new screen */
}

static char cells[9];

static void draw_hud(void)
{
    if (hud_dirty & 1)
        kit_print_bcd(score, 3, 24, 0, KIT_BRIGHT | KIT_INK_WHITE | (KIT_INK_BLUE << 3));
    if (hud_dirty & 2) {
        for (uint8_t i = 0; i < 4; i++)
            cells[i] = i < lives ? 128 : 32;
        cells[4] = 0;
        kit_print_str(cells, 7, 15, KIT_BRIGHT | KIT_INK_YELLOW, 0, 0, 0);
    }
    if (hud_dirty & 4)
        kit_print_u8(wave, 7, 17, KIT_BRIGHT | KIT_INK_WHITE);
    hud_dirty = 0;
    /* the gun's gauge: 8 cells, full when ready */
    uint8_t g = reload ? 8 - (reload >> 3) : 9;
    if (g != gun_shown) {
        /* (a row of cells as one string: print_glyph in a loop here
           stops zxc, "parallel copy deadlock": PROGRESS.md M7.1) */
        for (uint8_t i = 0; i < 8; i++)
            cells[i] = i < g ? 128 : 130;
        cells[8] = 0;
        kit_print_str(cells, 7, 19, g == 9 ? KIT_BRIGHT | KIT_INK_GREEN : KIT_INK_RED, 0, 0, 0);
        gun_shown = g;
    }
}

/* The message line: where the nearest machine is when none is in view. */
static const char *const hints[] = {
    "                    ",
    "SIGNAL  TO PORT     ",
    "SIGNAL  TO STARBOARD",
    "SIGNAL  ASTERN      ",
    "  TANK LOST         ",
    " GAME OVER          ",
    "  FIRE TO DRIVE ON  ",
    " WAVE CLEARED       ",
};

static void show_hint(uint8_t h)
{
    if (h == hint_shown)
        return;
    hint_shown = h;
    kit_print_str(hints[h], 1, 22, h >= 4 ? KIT_BRIGHT | KIT_INK_WHITE : KIT_BRIGHT | KIT_INK_RED, 0, 0, 0);
}

/* Each object's place in the tank's frame for the radar and the view's
   culling (view.asm: sg_locate, 128 units a step: right sg_r, forward
   sg_f; sg_on within radar range, sg_cone in the view cone). The
   machines first (SG_NE), then the cover. The radar (sg_radar): forward
   up, 128 units a pixel, machines 2 x 2 blips, cover dots, XORed. */
#define obj_r sg_r
#define obj_f sg_f
#define obj_on sg_on
#define obj_cone sg_cone
#if NE != SG_NE || NE + NO != SG_N
#error NE and NO must match view.asm (SG_NE, SG_N)
#endif

static void locate(void)
{
    for (uint8_t i = 0; i < NE; i++) {
        sg_x[i] = en[i].x;
        sg_z[i] = en[i].z;
        sg_live[i] = en[i].alive;
    }
    sg_locate(yaw);
}

/* ------------------------------------------------------------- the world */

/* The cover: the same flat every game, shards and pylons spread over it
   (world units; the flat wraps at 8192). */
static const uint16_t cover_x[NO] = { 420, 7300, 2100, 5000, 3300, 6400, 1200, 4300, 7600, 2600 };
static const uint16_t cover_z[NO] = { 1650, 900, 3900, 2500, 7000, 5200, 6100, 450, 3400, 1900 };
static const uint8_t cover_k[NO] = { 0, 1, 0, 0, 1, 0, 0, 1, 0, 1 };

static void place_cover(void)
{
    kit_memset(covmap, sizeof(covmap), 0);
    for (uint8_t n = 0; n < NO; n++) {
        ox[n] = cover_x[n];
        oz[n] = cover_z[n];
        okind[n] = cover_k[n];
        kit_w3_inst *o = &o_inst[n];
        o->obj = okind[n] ? (void *)m_pylon : (void *)m_shard;
        axes_yaw(o, n * 37);
        o->flags = 0;
        mark_cover(ox[n], oz[n], okind[n] ? 2 : 3);
        sg_x[NE + n] = ox[n];
        sg_z[NE + n] = oz[n];
        sg_live[NE + n] = 1;
    }
}

/* The kinds (crawler, dart, manta): hits to kill, speed, the range it
   stands off at (the crawlers' each their own), the reload. */
static const uint8_t k_hp[3] = { 1, 1, 3 };
static const uint8_t k_speed[3] = { 3, 6, 2 };
static const uint16_t k_range[3] = { 0, 380, 950 };
static const uint8_t k_reload[3] = { 0, 120, 240 };

static void spawn(uint8_t i)
{
    thing *t = &en[i];
    uint8_t a = yaw + 64 + kit_rand_below(128);   /* somewhere behind or aside */
    uint16_t x, z;
    do {
        x = px + (int16_t)kit_mx_sin(a) * 26;
        z = pz + (int16_t)kit_mx_cos(a) * 26;
        a += 16;
    } while (in_cover(x, z));
    t->x = x & WMASK;
    t->z = z & WMASK;
    t->yaw = a + 128;
    t->alive = 1;
    /* the kinds: a crawler (0); from wave 2 a dart (1: a low skimmer,
       fast, one hit, quick to fire); from wave 3 a manta (2: it hovers,
       slow, three hits, stands off) */
    uint8_t k = 0;
    if (wave >= 2 && i == 2)
        k = 1;
    if (wave >= 3 && i == 1)
        k = 2;
    t->kind = k;
    t->hp = k_hp[k];
    if (!k && wave > 3)
        t->hp = 2;
    t->reload = 100;
    e_inst[i].obj = k == 1 ? (void *)m_dart : k == 2 ? (void *)m_manta : (void *)m_crawler;
    e_inst[i].flags = 0;
    axes_yaw(&e_inst[i], t->yaw);
    t->shown_yaw = t->yaw;
    left_in_wave--;
}

static void next_wave(void)
{
    wave++;
    left_in_wave = 3 + wave;
    hud_dirty |= 4;
    for (uint8_t i = 0; i < NE; i++) {
        en[i].alive = 0;
        en[i].timer = 20 + i * 30;
    }
}

static void set_view(uint8_t y0, uint8_t y1)
{
    kit_gx_view[0] = 0;
    kit_gx_view[1] = y0;
    kit_gx_view[2] = 255;
    kit_gx_view[3] = y1;
}

static void new_game(void)
{
    games++;
    px = 0;
    pz = 0;
    yaw16 = 0;
    yaw = 0;
    reload = 0;
    lives = 3;
    wave = 0;
    flash = 0;
    dead = 0;
    game_over = 0;
    kills = 0;
    hits_taken = 0;
    ticks = 0;
    score[0] = score[1] = score[2] = 0;
    /* all of the shells' state (a replay starts from the same) */
    uint8_t *p = (uint8_t *)&my_shot;
    for (uint8_t b = 0; b < sizeof my_shot; b++)
        p[b] = 0;
    p = (uint8_t *)bombs;
    for (uint8_t b = 0; b < sizeof bombs; b++)
        p[b] = 0;
    chips_on = 0;
    blocked = 0;
    place_cover();
    next_wave();
    draw_panel();
    cam.x = 0;
    cam.y = EYE;
    cam.z = 0;
    axes_yaw(&cam, 0);
}

static void burst(uint16_t x, uint16_t z)
{
    burst_x = x;
    burst_z = z;
    chips_on = 1;
    for (uint8_t i = 0; i < ND; i++) {
        chip *c = &chips[i];
        uint8_t a = i * 43 + kit_rand_below(32);
        c->x = 0;
        c->y = 40;
        c->z = 0;
        c->vx = kit_mx_sin(a) >> 3;
        c->vz = kit_mx_cos(a) >> 3;
        c->vy = 10 + kit_rand_below(10);
        c->life = 28;
    }
}

static void tank_hit(void)
{
    hits_taken++;
    total_hits++;
    flash = 3;
    kit_sfx_play(sfx_hit, 3);
    if (lives)
        lives--;
    hud_dirty |= 2;
    dead = 30;
    for (uint8_t b = 0; b < NB; b++)
        bombs[b].life = 0;
    if (!lives) {
        game_over = 1;
        dead = 255;
    }
}

static void move_tank(uint8_t k, uint8_t el)
{
    if (k & KIT_IN_LEFT)
        yaw16 -= 320 * el;
    if (k & KIT_IN_RIGHT)
        yaw16 += 320 * el;
    uint8_t y = yaw16 >> 8;
    if (y != yaw) {
        yaw = y;
        axes_yaw(&cam, yaw);
    }
    int8_t sp = 0;
    if (k & KIT_IN_UP)
        sp = 9 * el;
    else if (k & KIT_IN_DOWN)
        sp = -5 * el;
    if (sp) {
        uint16_t nx = (px + step_x(yaw, sp)) & WMASK;
        uint16_t nz = (pz + step_z(yaw, sp)) & WMASK;
        if (!in_cover(nx, nz)) {
            px = nx;
            pz = nz;
        } else {
            blocked = 24;
        }
    }
    if (reload) {
        reload = reload > el ? reload - el : 0;
        if (!reload)
            kit_sfx_play(sfx_ready, 0);
    } else if ((k & KIT_IN_FIRE) && !my_shot.life) {
        my_shot.x = (px + step_x(yaw, 100)) & WMASK;
        my_shot.z = (pz + step_z(yaw, 100)) & WMASK;
        my_shot.dx = step_x(yaw, 120) >> 1;
        my_shot.dz = step_z(yaw, 120) >> 1;
        my_shot.life = 60;
        reload = 64;
        kit_sfx_play(sfx_fire, 2);
    }
}

static void move_shot(uint8_t el)
{
    shell *s = &my_shot;
    if (!s->life)
        return;
    for (uint8_t f = 0; f < el && s->life; f += 2) {
        s->x = (s->x + 2 * s->dx) & WMASK;
        s->z = (s->z + 2 * s->dz) & WMASK;
        s->life = s->life > 2 ? s->life - 2 : 0;
        if (in_cover(s->x, s->z)) {
            s->life = 0;
            kit_sfx_play(sfx_clang, 1);
            return;
        }
        for (uint8_t i = 0; i < NE; i++) {
            thing *t = &en[i];
            if (t->alive && near2(s->x, s->z, t->x, t->z, 170)) {
                s->life = 0;
                if (--t->hp == 0) {
                    t->alive = 0;
                    t->timer = 50;
                    kills++;
                    total_kills++;
                    add_score(3);
                    burst(t->x, t->z);
                    kit_sfx_play(sfx_boom, 2);
                } else {
                    kit_sfx_play(sfx_clang, 1);
                }
                return;
            }
        }
    }
}

static void move_bombs(uint8_t el)
{
    for (uint8_t b = 0; b < NB; b++) {
        shell *s = &bombs[b];
        if (!s->life)
            continue;
        s->x = (s->x + el * s->dx) & WMASK;
        s->z = (s->z + el * s->dz) & WMASK;
        s->life = s->life > el ? s->life - el : 0;
        if (in_cover(s->x, s->z)) {
            s->life = 0;
            continue;
        }
        if (!dead && near2(s->x, s->z, px, pz, 110)) {
            s->life = 0;
            tank_hit();
        }
    }
}

static void fire_bomb(thing *t)
{
    for (uint8_t b = 0; b < NB; b++) {
        shell *s = &bombs[b];
        if (s->life)
            continue;
        s->x = (t->x + step_x(t->yaw, 120)) & WMASK;
        s->z = (t->z + step_z(t->yaw, 120)) & WMASK;
        s->dx = step_x(t->yaw, 100) >> 3;      /* 12 units a frame */
        s->dz = step_z(t->yaw, 100) >> 3;
        s->life = 250;
        kit_sfx_play(sfx_enemy, 1);
        return;
    }
}

/* The machines: a crawler turns to face the tank, closes in to about
   1,100 units, and fires when it faces it; it steers round cover. */
static void move_enemies(uint8_t el)
{
    uint8_t active = 0;
    for (uint8_t i = 0; i < NE; i++) {
        thing *t = &en[i];
        if (!t->alive) {
            if (t->timer > el) {
                t->timer -= el;
            } else if (left_in_wave && !dead) {
                spawn(i);
            }
            continue;
        }
        active++;
        int16_t dx = wrapd(px - t->x), dz = wrapd(pz - t->z);
        uint8_t want = heading(dx, dz);
        int8_t diff = (int8_t)(want - t->yaw);
        uint8_t turn = el;
        if (diff > 0)
            t->yaw += diff > turn ? turn : diff;
        else if (diff < 0)
            t->yaw -= -diff > turn ? turn : -diff;
        uint16_t d = dist(dx, dz);
        /* each machine its own range: the first comes right in */
        uint8_t k = t->kind;
        if (d > (k ? k_range[k] : 560 + 220 * i)) {
            int8_t sp = (k_speed[k] + (wave > 4 ? 2 : wave >> 1)) * el;
            uint16_t nx = (t->x + step_x(t->yaw, sp)) & WMASK;
            uint16_t nz = (t->z + step_z(t->yaw, sp)) & WMASK;
            if (in_cover(nx, nz)) {
                t->yaw += 24;   /* round the cover */
            } else {
                t->x = nx;
                t->z = nz;
            }
        }
        if (t->yaw != t->shown_yaw) {
            t->shown_yaw = t->yaw;
            axes_yaw(&e_inst[i], t->yaw);
        }
        if (t->reload > el) {
            t->reload -= el;
        } else if (!dead && d < 2400 && diff > -5 && diff < 5) {
            fire_bomb(t);
            t->reload = k ? k_reload[k] : (wave < 6 ? 200 - wave * 16 : 104);
        }
    }
    if (!active && !left_in_wave && !dead) {
        uint8_t all_done = 1;
        for (uint8_t i = 0; i < NE; i++)
            if (en[i].alive)
                all_done = 0;
        if (all_done) {
            add_score(5);
            next_wave();
            show_hint(7);
        }
    }
}

static void move_chips(uint8_t el)
{
    if (!chips_on)
        return;
    uint8_t any = 0;
    for (uint8_t i = 0; i < ND; i++) {
        chip *c = &chips[i];
        if (!c->life)
            continue;
        any = 1;
        c->x += c->vx * el;
        c->z += c->vz * el;
        c->y += c->vy * el;
        c->vy -= el;
        if (c->y < 0) {
            c->y = 0;
            c->vy = 0;
        }
        c->life = c->life > el ? c->life - el : 0;
    }
    chips_on = any;
}

/* -------------------------------------------------------------- drawing */

/* A shell: a small diamond (enemy) or cross (ours) where it is. */
static void draw_point(uint16_t x, int16_t y, uint16_t z, uint8_t big)
{
    pt[0] = wrapd(x - px);
    pt[1] = y;
    pt[2] = wrapd(z - pz);
    if (absd(pt[0]) > FAR || absd(pt[2]) > FAR)
        return;
    uint8_t sy;
    bool vis;
    uint8_t sx = kit_w3_project(pt, &sy, &vis);
    if (!vis || sx < 2 || sx > 253 || sy < VIEW_Y0 + 2 || sy > VIEW_Y1 - 2)
        return;
    kit_gx_plot(sx, sy);
    kit_gx_plot(sx - 1, sy);
    kit_gx_plot(sx + 1, sy);
    kit_gx_plot(sx, sy - 1);
    kit_gx_plot(sx, sy + 1);
    if (big) {
        kit_gx_plot(sx - 2, sy);
        kit_gx_plot(sx + 2, sy);
    }
}

static void draw_inst(kit_w3_inst *i, uint16_t x, int16_t y, uint16_t z)
{
    int16_t dx = wrapd(x - px), dz = wrapd(z - pz);
    if (absd(dx) > FAR || absd(dz) > FAR)
        return;
    i->x = dx;
    i->y = y;
    i->z = dz;
    if (kit_w3_draw(i))
        drawn++;
}

#define SY (HZ + 5)              /* the reticle: a machine's middle at range */
static void draw_sight(void)
{
    /* an open reticle: a split bar with a centre dot and side posts; a
       tick under it when the gun is ready */
    kit_gx_hline(CX - 14, CX - 5, SY);
    kit_gx_hline(CX + 5, CX + 14, SY);
    kit_gx_plot(CX, SY);
    kit_gx_vline(CX - 14, SY - 3, SY + 3);
    kit_gx_vline(CX + 14, SY - 3, SY + 3);
    if (!reload)
        kit_gx_vline(CX, SY + 5, SY + 9);
}

static void draw_view(void)
{
    kit_w3_begin();
    kit_w3_camera(&cam);
    sg_ground(yaw);
    sg_pano(yaw);
    kit_gx_hline(0, 255, HZ);
    drawn = 0;
    /* What the update has time for: fr_update returns as a frame
       starts, so the frames counted since then are whole frames used.
       The machines in the cone, nearest first, each started only with
       three whole frames left (its lines, the copy and the panel fit in
       them; under the heaviest load the farthest one waits an update);
       then the nearest cover, with four left, up to MAXDRAW in all. */
    uint8_t budget = MAXDRAW;
    uint8_t *mcone = obj_cone;
    while (budget && (uint8_t)(kit_frames - frame0) < RATE - 3) {
        int8_t best_f = 127;
        uint8_t best = 0xFF;
        for (uint8_t i = 0; i < NE; i++) {
            if (mcone[i] && obj_f[i] < best_f) {
                best_f = obj_f[i];
                best = i;
            }
        }
        if (best == 0xFF)
            break;
        mcone[best] = 0;
        draw_inst(&e_inst[best], en[best].x, en[best].kind == 2 ? 64 : 0, en[best].z);
        budget--;
    }
    uint8_t *cone = obj_cone + NE;
    while (budget && (uint8_t)(kit_frames - frame0) < RATE - 4) {
        int8_t best_f = 127;
        uint8_t best = 0xFF;
        for (uint8_t n = 0; n < NO; n++) {
            if (cone[n] && obj_f[NE + n] < best_f) {
                best_f = obj_f[NE + n];
                best = n;
            }
        }
        if (best == 0xFF)
            break;
        cone[best] = 0;
        draw_inst(&o_inst[best], ox[best], 0, oz[best]);
        budget--;
    }
    if (drawn > most_drawn)
        most_drawn = drawn;
    if (my_shot.life)
        draw_point(my_shot.x, 60, my_shot.z, 0);
    for (uint8_t b = 0; b < NB; b++)
        if (bombs[b].life)
            draw_point(bombs[b].x, 60, bombs[b].z, 1);
    if (chips_on) {
        for (uint8_t i = 0; i < ND; i++)
            if (chips[i].life)
                draw_point(burst_x + chips[i].x, chips[i].y, burst_z + chips[i].z, 0);
    }
    if (!game_over)
        draw_sight();
    kit_w3_end();
}

/* Where the nearest machine is, for the message line. */
static uint8_t nearest_hint(void)
{
    uint16_t best = 0xFFFF;
    uint8_t h = 0;
    for (uint8_t i = 0; i < NE; i++) {
        if (!en[i].alive)
            continue;
        int16_t dx = wrapd(en[i].x - px), dz = wrapd(en[i].z - pz);
        uint16_t d = dist(dx, dz);
        if (d >= best)
            continue;
        best = d;
        int8_t rel = (int8_t)(heading(dx, dz) - yaw);
        if (rel > -24 && rel < 24)
            h = 0;
        else if (rel <= -96 || rel >= 96)
            h = 3;
        else
            h = rel < 0 ? 1 : 2;
    }
    return h;
}

/* The autopilot (attract mode, tests): face the nearest machine, close
   in, fire when it is in the sight; weave now and then. */
uint8_t pilot(void)
{
    uint8_t k = 0;
    uint16_t best = 0xFFFF;
    int8_t rel = 0;
    for (uint8_t i = 0; i < NE; i++) {
        if (!en[i].alive)
            continue;
        int16_t dx = wrapd(en[i].x - px), dz = wrapd(en[i].z - pz);
        uint16_t d = dist(dx, dz);
        if (d < best) {
            best = d;
            rel = (int8_t)(heading(dx, dz) - yaw);
        }
    }
    if (game_over)
        return (ticks & 32) ? KIT_IN_FIRE : 0;
    if (best == 0xFFFF)
        return (ticks & 64) ? KIT_IN_UP : KIT_IN_RIGHT;
    if (rel > 2)
        k |= KIT_IN_RIGHT;
    else if (rel < -2)
        k |= KIT_IN_LEFT;
    /* in close, as a player would: fire from 1400 in, drive to 500 */
    if (rel > -8 && rel < 8 && best < 1400)
        k |= KIT_IN_FIRE;
    if (best > 500 && rel > -20 && rel < 20)
        k |= KIT_IN_UP;
    if (blocked) {
        /* backed into cover: reverse and swing away */
        blocked--;
        return (blocked > 12 ? KIT_IN_DOWN : KIT_IN_UP) | KIT_IN_LEFT | (k & KIT_IN_FIRE);
    }
    if ((ticks & 127) > 110)
        k = (k & ~(KIT_IN_LEFT | KIT_IN_RIGHT)) | KIT_IN_LEFT | KIT_IN_UP;
    return k;
}

/* One update (the front end calls it: sg_game in data.asm): el frames
   have passed. The controls: kit_in_now (the player's, the replay's or
   the attract pilot's). */
/* (called through pointers: zxc compiles each on its own then; inlined
   into frame, which the front end calls, its register allocation fails,
   "parallel copy deadlock": PROGRESS.md M7.1) */
static void (*const tank_fn)(uint8_t, uint8_t) = move_tank;
static void (*const shot_fn)(uint8_t) = move_shot;
static void (*const bombs_fn)(uint8_t) = move_bombs;
static void (*const enemies_fn)(uint8_t) = move_enemies;
static void (*const chips_fn)(uint8_t) = move_chips;
static void (*const hud_fn)(void) = draw_hud;
static void (*const view_fn)(void) = draw_view;
static uint8_t (*const hint_fn)(void) = nearest_hint;

static void update(uint8_t el, uint8_t k)
{
    ticks++;
    if (dead) {
        if (dead == 255) {
            /* over: the front end ends it after a few updates (the
               world goes on meanwhile); a soak plays on */
            show_hint(5);
            if (soak) {
                new_game();
                kit_fr_init(RATE);      /* (the new screen's drawing: no overrun) */
                return;
            }
            k = 0;
        } else {
            dead = dead > el ? dead - el : 0;
            show_hint(4);
            k = 0;
            if (!dead) {
                /* a new tank: the machines pull back */
                for (uint8_t i = 0; i < NE; i++)
                    if (en[i].alive)
                        spawn(i), left_in_wave++;
            }
        }
    }
    tank_fn(k, el);
    shot_fn(el);
    bombs_fn(el);
    enemies_fn(el);
    chips_fn(el);
    locate();
    if (flash == 3)
        view_colours(1);
    view_fn();
    if (flash) {
        if (--flash == 0)
            view_colours(0);
    }
    if (ticks & 1)
        sg_radar();
    hud_fn();
    if (!dead)
        if ((ticks & 3) == 0)
            show_hint(hint_fn());
}

/* The front end calls these (sg_game in data.asm). A game: mode 0 the
   player's, 1 the attract mode's pilot (the same start each time). */
void start(uint8_t mode)
{
    autoplay = mode;
    if (mode)
        kit_srand(0x5A17);
    set_view(VIEW_Y0, VIEW_Y1);
    new_game();
}

/* The title page's top (rows 0-9): the name, and a crawler on the salt
   under the Brine Mesas, drawn by the game's own view. */
void title(void)
{
    kit_print_str("S A L T G L A S S", 7, 1, KIT_BRIGHT | KIT_INK_YELLOW, 0, 0, 0);
    for (uint8_t c = 0; c < 32; c++) {
        for (uint8_t r = 4; r < 7; r++)
            *(uint8_t *)(0x5800 + r * 32 + c) = INK_SKY;
        for (uint8_t r = 7; r < 10; r++)
            *(uint8_t *)(0x5800 + r * 32 + c) = INK_GROUND;
    }
    set_view(32, 79);
    px = 4000;
    pz = 4000;
    axes_yaw(&cam, 200);
    cam.x = 0;
    cam.y = EYE;
    cam.z = 0;
    kit_w3_begin();
    kit_w3_camera(&cam);
    sg_ground(200);
    sg_pano(200);
    kit_gx_hline(0, 255, HZ);
    e_inst[0].obj = (void *)m_crawler;
    e_inst[0].flags = 0;
    axes_yaw(&e_inst[0], 92);
    draw_inst(&e_inst[0], px - 914, 0, pz + 411);
    kit_w3_end();
}

void frame(uint8_t el)
{
    frame0 = kit_frames;
    update(el, soak ? pilot() : kit_in_now);
}

int main(void)
{
    kit_init();
    kit_sav_init();
    kit_mx_init();
    kit_gx_init();
    kit_input_init();
    kit_snd_init();
    kit_srand(0x5A17);
    set_view(VIEW_Y0, VIEW_Y1);
    kit_w3_init();
    kit_fr_init(RATE);
    kit_hs_init(sg_best);
    kit_fe_run(&sg_game);
}
