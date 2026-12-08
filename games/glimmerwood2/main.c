/* Glimmerwood 2: Glimmerwood (games/showcase, asm) rebuilt in C on Kit 2.
   The rules are the original's, routine for routine (game.asm, enemies.asm,
   light.asm, hud.asm): the same arithmetic on the same bytes, the same
   calls of rand in the same order, so a replay of the same controls gives
   the same game (tests/glimmerwood2.rs plays one into both). The Kit draws
   (Sprites 2: Pip and five creatures, painted as the original paints
   them; the background queue for the light), the K5 front end runs the
   title, menus, hi-scores and the attract mode. Design: README.md. */
#include <stdint.h>
#define KIT_INTERNAL 1
#include "kit.h"
#include "asm.h"
#include "gen/variant.h"
#include "gen/levels.h"

#define ACC 3           /* Pip's acceleration (1/32 pixel per frame per frame) */
#define FRIC 2          /* friction when no direction is held */
#define MAXV 44         /* top speed: 1.4 px/frame */
#define FLARE_COST 24
#define GLOW_MAX 128
#define X_MIN 8
#define X_MAX 232
#define Y_MIN 24
#define Y_MAX 168
#define SLOTS 6         /* Pip and up to five creatures */
#define FLASH_ATTR 0x6F /* the flare: bright white on bright cyan */

#define ST_PLAY 0
#define ST_DYING 1
#define ST_DAWN 2
#define ST_OVER 3
#define ST_QUIT 4
#define ST_INTRO 5      /* the garden's banner and reveal (the original's level_start) */

#define ET_MOTH 1
#define ET_GLOOM 2
#define ET_BAT 3
#define ET_SPIDER 4
#define ET_WRAITH 5
#define ET_PIP 8
#define ET_DEW 9

#define ES_LIVE 0
#define ES_SNUFF 1
#define ES_FLEE 2
#define ES_DYING 3
#define ES_DEAD 4
#define ES_DROP 5
#define ES_WAIT 6
#define ES_CLIMB 7

#define HUD_SCORE 0x01  /* bit << screen */
#define HUD_LIVES 0x04
#define HUD_LAMPS 0x10
#define LIFE_GLYPH 15
#define LANTERN_GLYPH 16
#define LANTERN_LIT_GLYPH 17
#define BAR0 4

/* An entity: the original's sprite-slot fields (E_X ... E_F). x, y are
   the top-left pixel, xf, yf the fractions (8.8: xf:x is one word). */
typedef struct {
    uint8_t xf, x;
    uint8_t yf, y;
    int8_t vx, vy;
    uint8_t type, st, t, a, tg, hx, hy, p, f, pad;
} ent_t;

typedef struct {
    uint8_t col, row, str, tgt, snuff, step, dirty, pad;
} lant_t;

ent_t ent[SLOTS];
lant_t lant[6];

uint8_t g_level, g_night, g_lives, g_glow, g_state, g_timer, g_demo, g_cheat, g_levsel;
uint8_t g_score[3], g_hiscore[3], g_extra;
uint8_t g_inv, g_tick, g_drain, g_nlant, g_flare, g_flcx, g_flcy, g_fltime;
uint8_t g_hud, g_ndew, g_dewon, g_dewx, g_dewy, g_dewg, g_dawntxt;
uint8_t g_pipx0, g_pipy0, g_jobl, g_jobr, g_lit, g_speed, g_warn, g_kills;
uint16_t g_dewt, g_demot;
const uint8_t *g_dews;
uint16_t g_loops;               /* play steps (the original's g_dbg_loops) */
uint8_t g_dbg_level, g_dbg_deaths;
uint8_t g_over;                 /* the front end: the game is over */
uint8_t g_intro;                /* frames into the garden's intro */
uint8_t g_flr[2];               /* the flare ring drawn on screen 0 / 1 */
uint8_t g_glows[2], g_glowlow[2], g_shown[12];
uint8_t g_demolv;
char g_name[24];                /* the garden's name (copied from bank 1) */
uint8_t g_trace;                /* tests: a play step ran (cleared by the test) */

/* ---- sound effects: (frames, period, sweep, flags), the original's data.asm */
static const kit_sfx_step sfx_lamp[] = { { 3, 90, 0, 0xF4 }, { 3, 70, 0, 0xE4 }, { 3, 56, 0, 0xD4 }, { 8, 44, -2, 0xC0 }, { 0 } };
static const kit_sfx_step sfx_flare[] = { { 5, 16, 4, 0xF5 }, { 18, 40, 6, 0xD1 }, { 0 } };
static const kit_sfx_step sfx_pop[] = { { 2, 24, 0, 0xF1 }, { 7, 70, 18, 0xE0 }, { 0 } };
static const kit_sfx_step sfx_chirp[] = { { 3, 36, -5, 0xC4 }, { 3, 28, -3, 0xA0 }, { 0 } };
static const kit_sfx_step sfx_die[] = { { 30, 36, 4, 0xF6 }, { 20, 170, 3, 0xF2 }, { 0 } };
static const kit_sfx_step sfx_dew[] = { { 2, 30, 0, 0xF4 }, { 2, 22, 0, 0xF4 }, { 2, 17, 0, 0xE4 }, { 8, 14, 0, 0xD0 }, { 0 } };
static const kit_sfx_step sfx_warn[] = { { 5, 110, 0, 0xB4 }, { 0 } };
static const kit_sfx_step sfx_tick[] = { { 1, 26, 0, 0x90 }, { 0 } };
static const kit_sfx_step sfx_extra[] = { { 4, 80, 0, 0xF4 }, { 4, 64, 0, 0xF4 }, { 4, 53, 0, 0xF4 }, { 4, 40, 0, 0xF4 }, { 12, 32, 0, 0xF0 }, { 0 } };
static const kit_sfx_step sfx_dim[] = { { 10, 40, 6, 0xC3 }, { 0 } };
static const kit_sfx_step sfx_fizzle[] = { { 6, 120, 12, 0x81 }, { 0 } };
static const kit_sfx_step sfx_drop[] = { { 8, 20, 9, 0xA0 }, { 0 } };

static const char txt_hud[] = "\x01\x00\x00SCORE\x01\x0E\x00HI\x01\x00\x01GLOW\x01\x05\x01\x0D\x01\x16\x01\x0E";
static const char txt_dawn[] = "DAWN BREAKS\x03\x02\x46 ALL LIT!";

/* ---- small helpers ------------------------------------------------- */

/* add_vel: the 8.8 position at p plus v / 32 pixel. */
#define POS(p) (*(uint16_t *)(p))
static uint16_t add_vel(uint16_t pos, int8_t v) __bank(1)
{
    return pos + ((int16_t)v << 3);
}

/* |a - b| of two bytes (a macro: a call costs more than the sum) */
#define U8(v) ((uint8_t)(v))
#define absdiff(a, b) (U8(a) >= U8(b) ? U8(U8(a) - U8(b)) : U8(U8(b) - U8(a)))


/* light_at: the light level of the cell holding pixel x, y. */
#define light_at(x, y) (light[((uint16_t)(U8(y) & 0xF8) << 2) + (U8(x) >> 3)])

/* solid_at: the cell holding pixel x, y is solid. */
static uint8_t solid_at(uint8_t x, uint8_t y) __bank(1)
{
    return glyph_flags[(&kit_bg_map[0][0])[((uint16_t)(y & 0xF8) << 2) + (x >> 3)]] & 1;
}

static void hud_dirty_lamps(void) __bank(1) { g_hud |= HUD_LAMPS * 3; }
static void hud_dirty_lives(void) __bank(1) { g_hud |= HUD_LIVES * 3; }

/* score_add: points as BCD (hi = the hundreds pair, lo = tens and units). */
static void score_add(uint8_t hi, uint8_t lo) __bank(1)
{
    uint8_t v[3];
    if (g_demo)
        return;
    v[0] = 0;
    v[1] = hi;
    v[2] = lo;
    kit_bcd_add(g_score + 2, v + 2, 3);
    g_hud |= HUD_SCORE * 3;         /* the digits, on both screens */
    if (g_score[0] >= g_extra) {    /* an extra life every 20 000 */
        uint8_t e[1];
        e[0] = 2;
        kit_bcd_add(&g_extra, e, 1);
        if (g_lives < 6) {
            g_lives++;
            hud_dirty_lives();
            kit_sfx_play(sfx_extra, 5);
        }
    }
    if (!kit_bcd_cmp(g_score, g_hiscore, 3, 0)) {
        g_hiscore[0] = g_score[0];
        g_hiscore[1] = g_score[1];
        g_hiscore[2] = g_score[2];
    }
}

/* cell_relight_e: cell col, row gets the attribute of its glyph's class
   at light level lv (queued for both screens). */
static void cell_relight_e(uint16_t i, uint8_t lv) __bank(1)
{
    /* bg_set_attr written out (kit_bg_set_attr here: zxc's "internal
       error: register a is in use"): ATTRBG and the queue, if changed */
    uint8_t c = pal_table[glyph_class[(&kit_bg_map[0][0])[i]] + lv];
    uint8_t *a = &(&kit_bg_attr[0][0])[i];
    if (*a != c) {
        *a = c;
        kit_bg_queue(i);
    }
}

static void cell_relight(uint8_t col, uint8_t row) __bank(1)
{
    uint16_t i = ((uint16_t)row << 5) + col;
    cell_relight_e(i, light[i]);
}

/* ---- entities' looks ---------------------------------------------- */

static const void *const look_table[10] = {
    spr_moth_a, spr_moth_b, spr_gloom_a, spr_gloom_b, spr_bat_a, spr_bat_b,
    spr_spider_a, spr_spider_b, spr_wraith_a, spr_wraith_b
};
static const void *const pip_frames[8] = {
    spr_pip_r0, spr_pip_r1, spr_pip_r2, spr_pip_r1,
    spr_pip_l0, spr_pip_l1, spr_pip_l2, spr_pip_l1
};

/* ent_paint: creatures take the colour of the light (AND $FF, OR 0). */
static void ent_paint(uint8_t n) __bank(1)
{
    kit_spr_paint(&kit_spr[n], 0xFF, 0);
}

/* ---- creatures (enemies.asm) -------------------------------------- */

static void enemy_spawn(ent_t *e, uint8_t n) __bank(1)
{
    uint8_t r;
    e->x = e->hx;
    e->y = e->hy;
    e->xf = 0;
    e->yf = 0;
    e->st = ES_LIVE;
    e->vx = 0;
    e->vy = 0;
    e->t = 0;
    e->tg = 0xFF;
    r = kit_rand(0);
    e->p = r;
    e->a = r;
    ent_paint(n);
    if (e->type != ET_BAT)
        return;
    r = (g_speed << 2) + 34;    /* about 1.1 px/frame, faster each night */
    e->vx = r;
    e->vy = r;
    r = kit_rand(0);
    if (r & 1) {
        e->vx = -e->vx;
        r = (uint8_t)e->vx;         /* the original's quirk: its A holds -vx */
    } else {                        /* now, so that bit decides vy (even: */
        r >>= 1;                    /* never), else the random bit 1 does */
    }
    if (r & 1)
        e->vy = -e->vy;
}

static void enemies_reset(void) __bank(1)
{
    ent_t *e = &ent[1];
    for (uint8_t n = 1; n < SLOTS; n++, e++)
        if (e->type && e->type != ET_MOTH && e->type != ET_DEW)
            enemy_spawn(e, n);
}

static void enemies_vanish(void) __bank(1)
{
    ent_t *e = &ent[1];
    for (uint8_t n = 1; n < SLOTS; n++, e++)
        if (e->type) {
            e->st = ES_DEAD;
            e->t = 255;
        }
}

static const uint8_t flare_pts[10] = { 0x01, 0x50, 0x02, 0x00, 0x01, 0x00, 0x00, 0x00, 0x03, 0x00 };

static void enemy_flared(ent_t *e, uint8_t n) __bank(1)
{
    if (e->type == ET_SPIDER) {
        if (e->st >= ES_DROP)
            e->st = ES_CLIMB;
        return;
    }
    e->st = ES_DYING;
    e->t = 16;
    ent_paint(n);
    {
        const uint8_t *p = &flare_pts[(e->type - 1) << 1];
        score_add(p[0], p[1]);
    }
    g_kills++;
    kit_sfx_play(sfx_pop, 7);
}

static void moth_shoo(ent_t *e) __bank(1)
{
    if (e->st >= ES_FLEE)
        return;
    e->st = ES_FLEE;
    e->t = 60;
    e->vx = e->x >= ent[0].x ? 56 : -56;
    e->vy = e->y >= ent[0].y ? 40 : -40;
    score_add(0, 0x10);
    kit_sfx_play(sfx_chirp, 2);
}

static int8_t damp(int8_t a) __bank(1)
{
    if (!a)
        return 0;
    return a < 0 ? a + 1 : a - 1;
}

static int8_t clamp_e(int8_t a, uint8_t top) __bank(1)
{
    if (a >= 0)
        return (uint8_t)a < top ? a : (int8_t)top;
    {
        uint8_t n = (uint8_t)(-a);
        return n < top ? a : -(int8_t)top;
    }
}

/* steer: accelerate e by st_d towards bx, by (top speed st_top; globals:
   a banked function takes at most three arguments). */
static uint8_t st_d, st_top;
static void steer(ent_t *e, uint8_t bx, uint8_t by) __bank(1)
{
    uint8_t d = st_d, top = st_top;
    int8_t v = e->vx;
    if (e->x == bx)
        v = damp(v);
    else if (e->x < bx)
        v += d;
    else
        v -= d;
    e->vx = clamp_e(v, top);
    v = e->vy;
    if (e->y == by)
        v = damp(v);
    else if (e->y < by)
        v += d;
    else
        v -= d;
    e->vy = clamp_e(v, top);
}

/* move_ent: apply e's velocity, staying inside the playfield. */
static void move_ent(ent_t *e) __bank(1)
{
    uint16_t p = add_vel(POS(&e->xf), e->vx);
    uint8_t h = p >> 8;
    if (h < X_MIN)
        h = X_MIN;
    else if (h >= X_MAX + 1)
        h = X_MAX;
    e->xf = (uint8_t)p;
    e->x = h;
    p = add_vel(POS(&e->yf), e->vy);
    h = p >> 8;
    if (h < Y_MIN)
        h = Y_MIN;
    else if (h >= Y_MAX + 1)
        h = Y_MAX;
    e->yf = (uint8_t)p;
    e->y = h;
}

static void move_ent_bounce(ent_t *e) __bank(1)
{
    if (e->x < X_MIN + 2 || e->x >= X_MAX - 2)
        e->vx = -e->vx;
    if (e->y < Y_MIN + 2 || e->y >= Y_MAX - 2)
        e->vy = -e->vy;
    move_ent(e);
}

/* nearest_lit: the lantern burning (or lighting) nearest e, $FF none. */
static uint8_t nearest_lit(ent_t *e) __bank(1)
{
    uint8_t best = 0xFF, bd = 0xFF;
    lant_t *l = lant;
    for (uint8_t i = 0; i < g_nlant; i++, l++) {
        uint8_t d;
        if (!l->tgt)
            continue;
        d = (absdiff(l->row << 3, e->y) >> 1) + (absdiff(l->col << 3, e->x) >> 1);
        if (d < bd) {
            bd = d;
            best = i;
        }
    }
    return best;
}

static void moth_update(ent_t *e) __bank(1)
{
    uint8_t bx, by;
    lant_t *l;
    if (e->st == ES_SNUFF) {
        l = &lant[e->tg];
        if (!l->tgt) {
            e->st = ES_LIVE;        /* it is out: find another */
            return;
        }
        l->snuff += g_speed + 1;    /* 4 s a step on the first night */
        if (l->snuff >= 200) {
            l->snuff = 0;
            l->tgt--;
            l->step = 1;
            kit_sfx_play(sfx_dim, 2);
        }
        return;
    }
    if (e->st == ES_FLEE) {
        move_ent_bounce(e);
        if (!--e->t) {
            e->st = ES_LIVE;
            e->vx = 0;
            e->vy = 0;
        }
        return;
    }
    /* seek: (re)choose a lantern every 32 frames or when it went out */
    if (!(e->a & 31) || e->tg == 0xFF || !lant[e->tg].tgt)
        e->tg = nearest_lit(e);
    if (e->tg == 0xFF) {
        bx = ent[0].x;              /* no light: circle Pip's glow */
        by = ent[0].y - 20;
        if (by < Y_MIN)
            by = Y_MIN;
    } else {
        l = &lant[e->tg];
        bx = l->col << 3;           /* lamp_perch */
        by = (l->row << 3) - 9;
    }
    st_d = 2;
    st_top = (g_speed << 2) + 22;
    steer(e, bx, by);
    e->p += 3;                      /* flutter */
    e->vy += (int8_t)sine32[(e->p >> 2) & 31];
    move_ent(e);
    if (e->tg == 0xFF)
        return;
    if (absdiff(e->x, bx) < 5 && absdiff(e->y, by) < 5) {
        e->st = ES_SNUFF;
        e->x = bx;
        e->y = by;
        e->vx = 0;
        e->vy = 0;
    }
}

static void gloom_update(ent_t *e, uint8_t n) __bank(1)
{
    uint8_t d;
    uint16_t p;
    if (light_at(e->x + 8, e->y + 8) >= 2) {
        enemy_flared(e, n);         /* caught in strong light: it bursts */
        return;
    }
    if (e->a & 1)
        return;                     /* moves every other frame */
    d = (g_speed << 2) + 24;
    if (ent[0].x != e->x) {
        p = add_vel(POS(&e->xf), ent[0].x > e->x ? (int8_t)d : -(int8_t)d);
        if (light_at((p >> 8) + 8, e->y + 8) < 2)
            POS(&e->xf) = p;
    }
    if (ent[0].y == e->y)
        return;
    p = add_vel(POS(&e->yf), ent[0].y > e->y ? (int8_t)d : -(int8_t)d);
    if (light_at(e->x + 8, (p >> 8) + 8) < 2)
        POS(&e->yf) = p;
}

static void bat_update(ent_t *e) __bank(1)
{
    uint16_t p = add_vel(POS(&e->xf), e->vx);
    uint8_t h = p >> 8;
    if (h < X_MIN || h >= X_MAX + 1 || solid_at(h + 8, e->y + 8))
        e->vx = -e->vx;
    else
        POS(&e->xf) = p;
    p = add_vel(POS(&e->yf), e->vy);
    h = p >> 8;
    if (h < Y_MIN || h >= Y_MAX + 1 || solid_at(e->x + 8, h + 8))
        e->vy = -e->vy;
    else
        POS(&e->yf) = p;
}

static void spider_update(ent_t *e) __bank(1)
{
    uint8_t a;
    switch (e->st) {
    case ES_DROP:
        a = e->y + (((g_speed >> 1) & 1) + 3);
        e->y = a;
        if (a < Y_MAX && (uint8_t)(a - e->hy) < 100 && !solid_at(e->x + 8, a + 15))
            return;
        e->st = ES_WAIT;
        e->t = 30;
        return;
    case ES_WAIT:
        if (!--e->t)
            e->st = ES_CLIMB;
        return;
    case ES_CLIMB:
        a = e->y - 1;
        if (a <= e->hy) {
            e->y = e->hy;
            e->st = ES_LIVE;
            e->t = 60;
        } else {
            e->y = a;
        }
        return;
    }
    if (e->t) {                     /* hanging, cooling down */
        e->t--;
        return;
    }
    if (ent[0].y < e->y)
        return;                     /* Pip is above */
    if (absdiff(ent[0].x, e->x) >= 14)
        return;
    e->st = ES_DROP;
    kit_sfx_play(sfx_drop, 1);
}

static void wraith_update(ent_t *e) __bank(1)
{
    st_d = 1;
    st_top = (g_speed << 1) + 14;
    steer(e, ent[0].x, ent[0].y);
    move_ent(e);
}

static void enemies_update(void) __bank(1)
{
    ent_t *e = &ent[1];
    for (uint8_t n = 1; n < SLOTS; n++, e++) {
        if (!e->type)
            continue;
        e->a++;
        if (e->st == ES_DYING) {
            if (!--e->t) {
                e->st = ES_DEAD;
                e->t = e->type == ET_MOTH ? 150 : 240;
            }
            continue;
        }
        if (e->st == ES_DEAD) {
            if (g_state == ST_DAWN)
                continue;           /* nothing comes back at dawn */
            if (!--e->t)
                enemy_spawn(e, n);
            continue;
        }
        switch (e->type) {
        case ET_MOTH: moth_update(e); break;
        case ET_GLOOM: gloom_update(e, n); break;
        case ET_BAT: bat_update(e); break;
        case ET_SPIDER: spider_update(e); break;
        case ET_WRAITH: wraith_update(e); break;
        }
    }
}

/* ---- light (light.asm) -------------------------------------------- */

static void lamp_glyphs(lant_t *l) __bank(1)
{
    uint8_t g = l->str ? G_LIT_TL : G_LAMP_TL;
    kit_bg_set_glyph(g, l->col, l->row);
    kit_bg_set_glyph(g + 1, l->col + 1, l->row);
    kit_bg_set_glyph(g + 2, l->col, l->row + 1);
    kit_bg_set_glyph(g + 3, l->col + 1, l->row + 1);
}

/* stamp_row: one row of the current job's 10x10 box. */
static void stamp_row(void) __bank(1)
{
    lant_t *l = &lant[g_jobl];
    uint8_t row = g_jobr + l->row - 4;
    if (row >= 2 && row < 24) {
        uint8_t weak = 3 - l->str;
        const uint8_t *pat = light_pat + (g_jobr << 3) + (g_jobr << 1);
        uint8_t col = l->col - 4;
        uint16_t base = (uint16_t)row << 5;
        for (uint8_t k = 0; k < 10; k++, col++, pat++) {
            uint8_t v;
            uint16_t i;
            if (col >= 32)
                continue;           /* off the sides */
            v = *pat >= weak ? *pat - weak : 0;
            i = base + col;
            if (light[i] == v)
                continue;
            light[i] = v;
            cell_relight_e(i, v);
        }
    }
    if (++g_jobr >= 10)
        g_jobl = 0xFF;
}

static void light_update(void) __bank(1)
{
    lant_t *l = lant;
    uint8_t c = 0;
    for (uint8_t i = 0; i < g_nlant; i++, l++) {
        if (l->str != l->tgt && !--l->step) {
            uint8_t old = l->str;
            l->step = 8;
            if (l->str < l->tgt)
                l->str++;
            else
                l->str--;
            l->dirty = 1;
            if (!l->str || !old)
                lamp_glyphs(l);     /* lit <-> out: the lamp's glyphs */
            hud_dirty_lamps();
        }
        if (l->str)
            c++;
    }
    g_lit = c;
    if (g_flare)
        return;                     /* (the stamping waits while a flare burns) */
    if (g_jobl == 0xFF) {
        l = lant;
        for (uint8_t i = 0;; i++, l++) {
            if (i == g_nlant)
                return;
            if (l->dirty) {
                l->dirty = 0;
                g_jobl = i;
                g_jobr = 0;
                break;
            }
        }
    }
    stamp_row();
}

/* ---- the flare ------------------------------------------------------ */

static void flare_start(void) __bank(1)
{
    if (g_flare)
        return;
    if (g_glow < FLARE_COST) {
        kit_sfx_play(sfx_fizzle, 1);
        return;
    }
    g_glow -= FLARE_COST;
    g_flcx = (uint8_t)(ent[0].x + 8) >> 3;
    g_flcy = (uint8_t)(ent[0].y + 8) >> 3;
    g_flare = 1;
    g_fltime = 0;
    kit_sfx_play(sfx_flare, 6);
}

static void flare_hits(void) __bank(1)
{
    uint8_t r = (g_flare << 3) + 8;
    uint8_t cx = (g_flcx << 3) + 4, cy = (g_flcy << 3) + 4;
    ent_t *e = &ent[1];
    for (uint8_t n = 1; n < SLOTS; n++, e++) {
        uint8_t dx, dy;
        if (!e->type || e->type == ET_DEW || e->st >= ES_DYING)
            continue;
        dx = absdiff(e->x + 8, cx);
        dy = absdiff(e->y + 8, cy);
        if (dy < dx)
            dy = dx;
        if (dy < r)
            enemy_flared(e, n);
    }
}

static void flare_update(void) __bank(1)
{
    if (!g_flare)
        return;
    flare_hits();
    if (++g_fltime & 1)
        return;
    if (++g_flare >= 6)
        g_flare = 0;
}

/* flare_ring: ring rad on the draw screen's attributes, flashing or back
   to what the cell shows (the background, or the sprite painted there). */
static void flare_ring(uint8_t rad, uint8_t flash)
{
    const int8_t *p = (const int8_t *)flare_rings[rad - 1];
    uint8_t n = *p++;
    uint8_t hi = kit_scr_hi | 0x18;
    for (; n; n--, p += 2) {
        uint8_t col = g_flcx + p[0];
        uint8_t row = g_flcy + p[1];
        uint8_t third, low;
        if (col >= 32 || row < 2 || row >= 24)
            continue;
        third = row >> 3;
        low = (row << 5) | col;
        *(uint8_t *)(((uint16_t)(hi + third) << 8) | low) = flash ? FLASH_ATTR : kit_spr_cell_attr(third, low);
    }
}

static uint8_t draw_buf(void)
{
    return kit_scr_hi == 0xC0;
}

static void flare_draw(void)
{
    uint8_t *shown = &g_flr[draw_buf()];
    if (*shown == g_flare)
        return;                     /* this screen already shows it */
    if (*shown)
        flare_ring(*shown, 0);
    *shown = g_flare;
    if (g_flare)
        flare_ring(g_flare, 1);
}

/* ---- Pip (game.asm) ------------------------------------------------- */

static void pip_respawn(void) __bank(1)
{
    ent_t *e = &ent[0];
    e->x = g_pipx0;
    e->y = g_pipy0;
    e->xf = 0;
    e->yf = 0;
    e->vx = 0;
    e->vy = 0;
    e->st = 0;
    g_inv = 100;
}

static int8_t friction(int8_t b) __bank(1)
{
    if (!b)
        return 0;
    if (b < 0)
        return b > -FRIC ? 0 : b + FRIC;
    return b < FRIC ? 0 : b - FRIC;
}

static int8_t clampv(int8_t a) __bank(1)
{
    if (a > MAXV)
        return MAXV;
    if (a < -MAXV)
        return -MAXV;
    return a;
}

/* pip_blocked: Pip at x, y would touch a wall (or leave the playfield):
   a solid cell anywhere under his hitbox, x+2..x+13, y+3..y+12. */
static uint8_t pip_blocked(uint8_t x, uint8_t y) __bank(1)
{
    uint8_t e, d;
    const uint8_t *m;
    if (y < 17 || y >= 177 || x >= 240)
        return 1;
    e = y + 3;
    d = x + 2;
    m = &kit_bg_map[0][0] + ((uint16_t)(e & 0xF8) << 2) + (d >> 3);
    /* 2 or 3 columns by 2 or 3 rows of cells, unrolled */
    if ((glyph_flags[m[0]] | glyph_flags[m[1]] | glyph_flags[m[32]] | glyph_flags[m[33]]) & 1)
        return 1;
    if ((d & 7) >= 5 && ((glyph_flags[m[2]] | glyph_flags[m[34]]) & 1))
        return 1;
    if ((e & 7) >= 7) {
        m += 64;
        if ((glyph_flags[m[0]] | glyph_flags[m[1]]) & 1)
            return 1;
        if ((d & 7) >= 5 && (glyph_flags[m[2]] & 1))
            return 1;
    }
    return 0;
}

static void pip_die(void) __bank(1)
{
    if (g_cheat & 1)
        return;
    g_state = ST_DYING;
    g_timer = 80;
    g_dbg_deaths++;
    g_flare = 0;
    kit_sfx_play(sfx_die, 9);
}

/* pip_lanterns: light any lantern Pip is touching. */
static void pip_lanterns(void) __bank(1)
{
    uint8_t d = ent[0].x + 8, e = ent[0].y + 8;
    lant_t *l = lant;
    for (uint8_t i = 0; i < g_nlant; i++, l++) {
        if ((uint8_t)(d - (uint8_t)((l->col << 3) - 10)) >= 36)
            continue;
        if ((uint8_t)(e - (uint8_t)((l->row << 3) - 10)) >= 36)
            continue;
        if (l->tgt == 3)
            continue;
        l->tgt = 3;
        l->snuff = 0;
        l->step = 1;
        if (!l->str)
            score_add(1, 0);        /* a dark lantern: 100 */
        else
            score_add(0, 0x50);     /* rekindled: 50 */
        kit_sfx_play(sfx_lamp, 3);
        hud_dirty_lamps();
    }
}

static void pip_update(void) __bank(1)
{
    ent_t *e = &ent[0];
    uint8_t c = kit_in_now;
    int8_t v;
    uint16_t p;
    if (c & KIT_IN_RIGHT)
        v = e->vx + ACC;
    else if (c & KIT_IN_LEFT)
        v = e->vx - ACC;
    else
        v = friction(e->vx);
    e->vx = clampv(v);
    if (c & KIT_IN_DOWN)
        v = e->vy + ACC;
    else if (c & KIT_IN_UP)
        v = e->vy - ACC;
    else
        v = friction(e->vy);
    e->vy = clampv(v);
    if (e->vx)
        e->f = e->vx < 0;           /* 1 = facing left */
    p = add_vel(POS(&e->xf), e->vx);
    if (pip_blocked(p >> 8, e->y))
        e->vx = -(e->vx >> 1);      /* bump: bounce back a little */
    else
        POS(&e->xf) = p;
    p = add_vel(POS(&e->yf), e->vy);
    if (pip_blocked(e->x, p >> 8))
        e->vy = -(e->vy >> 1);
    else
        POS(&e->yf) = p;
    e->a++;
    /* glow: recharge in light, drain in the dark */
    if (light_at(e->x + 8, e->y + 8) >= 2) {
        if (g_glow < GLOW_MAX)
            g_glow++;
    } else if (!(g_cheat & 2) && ++g_drain >= 9) {
        g_drain = 0;
        if (!g_glow) {
            pip_die();              /* the light went out */
            return;
        }
        if (--g_glow < 24 && !g_warn) {
            g_warn = 50;            /* low glow: a warning beep now and then */
            kit_sfx_play(sfx_warn, 1);
        }
    }
    if (g_warn)
        g_warn--;
    if (kit_in_new & KIT_IN_FIRE)
        flare_start();
    pip_lanterns();
    if (g_inv)
        g_inv--;
}

/* collide: Pip against the creatures: |dx| < 11 and |dy| < 11. */
static void collide(void) __bank(1)
{
    ent_t *e = &ent[1];
    uint8_t px = ent[0].x, py = ent[0].y;
    for (uint8_t n = 1; n < SLOTS; n++, e++) {
        if (!e->type || e->st >= ES_DYING)
            continue;
        if (absdiff(px, e->x) >= 11 || absdiff(py, e->y) >= 11)
            continue;
        if (e->type == ET_MOTH)
            moth_shoo(e);
        else if (!g_inv)
            pip_die();
    }
}

/* ---- dewdrops ------------------------------------------------------- */

static void dew_set(uint8_t g, uint8_t col, uint8_t row) __bank(1)
{
    kit_bg_set_glyph(g, col, row);
    cell_relight(col, row);
}

static void dew_remove(void) __bank(1)
{
    g_dewon = 0;
    dew_set(g_dewg, g_dewx, g_dewy);
}

static void dew_update(void) __bank(1)
{
    if (g_dewon) {
        if ((uint8_t)(((uint8_t)(ent[0].x + 8) >> 3) - g_dewx + 1) < 3 && (uint8_t)(((uint8_t)(ent[0].y + 8) >> 3) - g_dewy + 1) < 3) {
            uint8_t g;
            dew_remove();           /* drunk */
            g = g_glow + 48;
            g_glow = g < GLOW_MAX ? g : GLOW_MAX;
            score_add(0, 0x50);
            kit_sfx_play(sfx_dew, 4);
            return;
        }
        if (!--g_dewt) {
            g_dewt = 700;
            dew_remove();
        }
        return;
    }
    if (!g_ndew || --g_dewt)
        return;
    g_dewt = 250;                   /* it lasts five seconds */
    {
        const uint8_t *s = g_dews + (kit_rand_below(g_ndew) << 1);
        g_dewx = s[0] >> 3;
        g_dewy = s[1] >> 3;
    }
    g_dewg = kit_bg_map[g_dewy][g_dewx];
    dew_set(G_DEW, g_dewx, g_dewy);
    g_dewon = 1;
}

/* ---- dawn, dying ------------------------------------------------------ */

static void check_dawn(void) __bank(1)
{
    if (g_cheat & 8)
        return;                     /* (tests: stay in this garden) */
    if (g_lit != g_nlant || g_jobl != 0xFF)
        return;
    g_state = ST_DAWN;
    g_timer = 200;
    g_flare = 0;
    enemies_vanish();
    g_dawntxt = 2;                  /* the message, on each screen */
}

static void dawn_update(void) __bank(1)
{
    uint8_t b;
    if (g_timer == 200)
        kit_mus_play(song_dawn);
    b = 199 - g_timer;              /* frames 199, 198, ...: one lantern each */
    if (b <= (uint8_t)(g_nlant - 1) && lant[b].str == 3) {
        score_add(5, 0);
        kit_sfx_play(sfx_lamp, 2);
    }
    if (g_timer < 160 && g_glow) {
        g_glow = g_glow >= 2 ? g_glow - 2 : 0;
        score_add(0, 0x20);
        if (!(g_tick & 3))
            kit_sfx_play(sfx_tick, 1);
    }
    g_timer--;
}

static void dying_update(void) __bank(1)
{
    if (--g_timer)
        return;
    g_lives--;
    hud_dirty_lives();
    if (!g_lives) {
        g_state = ST_OVER;
        kit_mus_play(song_over);
        g_over = 1;                 /* the dirge plays over the garden (fe's wait) */
        return;
    }
    pip_respawn();
    if (g_glow < 80)
        g_glow = 80;
    enemies_reset();
    g_state = ST_PLAY;
}

/* ---- sprites (sync_sprites) ------------------------------------------ */

/* the frame and Pip's paint each slot was last given (spr_image and
   spr_paint only when they change; level_setup forgets them) */
static const void *sh_img[SLOTS];
static uint8_t sh_and, sh_or;
static void set_image(uint8_t n, const void *img) __bank(1)
{
    if (sh_img[n] != img) {
        sh_img[n] = img;
        kit_spr_image(n, (void *)img);
    }
}

static void set_paint(uint8_t and_, uint8_t or_) __bank(1)
{
    if (sh_and != and_ || sh_or != or_) {
        sh_and = and_;
        sh_or = or_;
        kit_spr_paint(kit_spr, and_, or_);
    }
}

static void sync_sprites(void) __bank(1)
{
    ent_t *e = ent;
    kit_sprite *s = kit_spr;
    /* Pip: wings, facing; flashing while protected; a burst while dying */
    if (g_state == ST_DYING) {
        set_image(0, (g_timer & 4) ? spr_puff_b : spr_puff_a);
        set_paint(0x38, 0x40 | (g_timer & 7));
    } else {
        set_image(0, pip_frames[((e->a & 6) >> 1) | (e->f << 2)]);
        set_paint(0x38, (g_inv & 4) ? 0x46 : 0x47);
    }
    kit_spr_move(0, e->x, e->y);
    e++;
    s++;
    for (uint8_t n = 1; n < SLOTS; n++, e++, s++) {
        if (!e->type || e->st == ES_DEAD) {
            s->flags &= ~1;
            continue;
        }
        if (e->st == ES_DYING)
            set_image(n, (e->t & 4) ? spr_puff_b : spr_puff_a);
        else
            set_image(n, look_table[((e->type - 1) << 1) | ((e->a >> 3) & 1)]);
        kit_spr_move(n, e->x, e->y);
    }
}

/* ---- the HUD (hud.asm): rows 0-1, parts redrawn only when they change,
   once on each screen ------------------------------------------------ */

static void hud_digits(const uint8_t *v, uint8_t *shown, uint8_t col, uint8_t attr)
{
    for (uint8_t i = 0; i < 3; i++, v++, shown++, col += 2) {
        uint8_t d = *shown ^ *v;
        if (!d)
            continue;
        *shown = *v;
        if (d & 0xF0)
            kit_print_glyph('0' + (*v >> 4), col, 0, attr);
        kit_print_glyph('0' + (*v & 15), col + 1, 0, attr);
    }
}

static uint8_t hud_bit(uint8_t part, uint8_t scr)
{
    if (scr)
        part <<= 1;
    if (!(g_hud & part))
        return 0;
    g_hud &= ~part;
    return 1;
}

static void hud_parts(uint8_t scr)
{
    uint8_t *shown = &g_shown[scr ? 6 : 0];
    if (hud_bit(HUD_SCORE, scr)) {
        hud_digits(g_score, shown, 6, 0x46);
        hud_digits(g_hiscore, shown + 3, 17, 0x45);
    }
    if (hud_bit(HUD_LIVES, scr)) {
        uint8_t d = g_lives;
        for (uint8_t col = 26; col < 31; col++) {
            kit_print_glyph(d ? LIFE_GLYPH : ' ', col, 0, 0x46);
            if (d)
                d--;
        }
    }
    if (hud_bit(HUD_LAMPS, scr)) {
        lant_t *l = lant;
        for (uint8_t i = 0; i < g_nlant; i++, l++) {
            if (l->str)
                kit_print_glyph(LANTERN_LIT_GLYPH, 25 + i, 1, 0x46);
            else
                kit_print_glyph(LANTERN_GLYPH, 25 + i, 1, 0x07);
        }
    }
}

static void hud_glow(uint8_t scr)
{
    uint8_t low = g_glow < 24 ? 0xFF : 0;
    uint8_t nw, old, first, cells;
    if (g_glowlow[scr] != low) {    /* crossing the "low" line recolours it */
        uint8_t *a = (uint8_t *)(((uint16_t)(kit_scr_hi + 0x18) << 8) | (32 + 6));
        uint8_t c = low ? 0x42 : 0x44;
        g_glowlow[scr] = low;
        for (uint8_t i = 0; i < 16; i++)
            a[i] = c;
    }
    nw = g_glow >> 2;               /* quarter cells: 0-32 */
    old = g_glows[scr];
    if (nw == old)
        return;
    g_glows[scr] = nw;
    if (old == 0xFF) {
        first = 0;
        cells = 16;
    } else {
        uint8_t lo = old, hi = nw;
        if (hi < lo) {
            lo = nw;
            hi = old;
        }
        first = lo >> 1;
        cells = (hi >> 1) + 1 - first;
        if (first + cells >= 17)
            cells = 16 - first;
    }
    for (; cells; cells--, first++) {
        uint8_t k = first << 3;
        uint8_t v = g_glow >= k ? g_glow - k : 0;
        if (v >= 9)
            v = 8;
        kit_print_glyph(BAR0 + v, 6 + first, 1, g_glow < 24 ? 0x42 : 0x44);
    }
}

static void hud_draw(void)
{
    uint8_t scr = draw_buf();
    hud_parts(scr);
    hud_glow(scr);
}

/* hud_full: the whole HUD on the draw screen (a garden's start). */
static void hud_full(void)
{
    kit_print_str(txt_hud, 0, 0, 0x05, 0, 0, 0);
    g_glows[0] = g_glows[1] = 0xFF;
    g_hud = 0xFF;
    for (uint8_t i = 0; i < 12; i++)
        g_shown[i] = 0xFF;          /* digits nobody has seen (not BCD) */
    hud_parts(0);
    hud_glow(0);
    for (uint8_t i = 0; i < 6; i++)
        g_shown[6 + i] = g_shown[i];
    g_glows[1] = g_glows[0];
    g_glowlow[1] = g_glowlow[0];
    g_hud = 0;
}

static void dawn_draw(void)
{
    if (!g_dawntxt || g_timer >= 181)
        return;                     /* once the creatures have gone */
    g_dawntxt--;
    kit_print_str(txt_dawn, 11, ent[0].y < 88 ? 17 : 6, 0xC6, 0, 0, 0);
}

/* ---- a garden (level_start) ------------------------------------------- */

void level_setup(void) __bank(1)
{
    const uint8_t *h = level_head[g_level];
    uint8_t n;
    kit_mus_stop();
    kit_spr_clear();
    for (uint8_t i = 0; i < SLOTS; i++)
        sh_img[i] = 0;
    sh_and = sh_or = 0;
    kit_bg_init();
    g_pipx0 = h[0];
    g_pipy0 = h[1];
    for (uint8_t i = 0; i < 6; i++) {
        lant_t *l = &lant[i];
        l->col = l->row = l->str = l->tgt = l->snuff = l->step = l->dirty = 0;
    }
    g_nlant = h[2];
    h += 3;
    for (uint8_t i = 0; i < g_nlant; i++, h += 2) {
        lant[i].col = h[0];
        lant[i].row = h[1];
    }
    kit_memset(ent, sizeof ent, 0);
    n = *h++;
    for (uint8_t i = 1; i <= n; i++, h += 3) {
        ent_t *e = &ent[i];
        e->type = h[0];
        e->hx = e->x = h[1];
        e->hy = e->y = h[2];
        enemy_spawn(e, i);
    }
    g_ndew = *h++;
    g_dews = h;
    {
        const char *nm = level_name[g_level];
        uint8_t k = 0;
        while ((g_name[k] = nm[k]) != 0 && k < 22)
            k++;
        g_name[k] = 0;
    }
    kit_bk_dzx0((void *)level_map[g_level], &kit_bg_map[2][0], 0);
    kit_memset(&kit_bg_map[0][0], 64, 0);       /* the HUD rows: blank */
    kit_memset(light, 768, 0);                  /* no light */
    kit_memset(&kit_bg_attr[0][0], 64, 0x07);   /* class palette at light 0 */
    {
        const uint8_t *m = &kit_bg_map[2][0];
        uint8_t *a = &kit_bg_attr[2][0];
        for (uint16_t i = 0; i < 704; i++)
            a[i] = pal_table[glyph_class[m[i]]];
    }
    ent[0].type = ET_PIP;
    pip_respawn();
    g_state = ST_INTRO;
    g_flare = 0;
    g_flr[0] = g_flr[1] = 0;
    g_dawntxt = 0;
    g_lit = 0;
    g_warn = 0;
    g_jobl = 0xFF;
    g_glow = 96;
    g_dewt = 500;
    g_dewon = 0;
    g_speed = g_night < 3 ? g_night : 3;
    g_intro = 0;
}

/* The intro's first picture: the playfield hidden, the HUD, the banner. */
static void intro_draw(void)
{
    uint8_t len;
    const char *name = g_name;
    kit_db_enable(0);               /* one screen while the intro builds */
    kit_border = 0;
    kit_cls(0);
    kit_bg_draw_rows(2, 22);
    kit_memset((void *)0x5840, 704, 0);         /* hide the garden */
    hud_full();
    kit_mus_play(song_ready);
    kit_print_str("NIGHT", 11, 10, 0x46, 0, 0, 0);
    kit_print_u8((g_night << 3) + g_level + 1, 17, 10, 0x47);
    for (len = 0; name[len]; len++)
        ;
    kit_print_str(name, (32 - len) >> 1, 12, 0x45, 0, 0, 0);
    if (g_demo)
        kit_print_str("  DEMO   ", 13, 14, 0xC5, 0, 0, 0);
    else
        kit_print_str("GET READY", 13, 14, 0xC6, 0, 0, 0);
}

/* One frame of the intro: the banner for 90 frames, then the garden
   revealed one column a frame (level_reveal), then play. */
static void intro_step(void)
{
    uint8_t t = g_intro++;
    if (t < 90)
        return;
    if (t == 90) {
        kit_bg_draw_rows(10, 5);    /* the banner goes */
        kit_memset((void *)(0x5800 + 10 * 32), 5 * 32, 0);
        return;
    }
    t -= 91;
    if (t < 32) {
        const uint8_t *a = &kit_bg_attr[2][t];
        uint8_t *s = (uint8_t *)(0x5840 + t);
        for (uint8_t r = 0; r < 22; r++, a += 32, s += 32)
            *s = *a;
        return;
    }
    hud_full();
    kit_copy_screen();
    kit_db_enable(1);
    kit_mus_play(song_game);
    g_state = ST_PLAY;
}

/* ---- the game ---------------------------------------------------------- */

/* One play step: the original's game_frame after its drawing (in RAM
   bank 1 with everything it calls). */
void step(void) __bank(1)
{
    g_loops++;
    g_tick++;
    g_trace = 1;
    if (g_state == ST_PLAY) {
        pip_update();
        enemies_update();
        flare_update();
        dew_update();
        collide();
        check_dawn();
    } else if (g_state == ST_DYING) {
        dying_update();
    } else if (g_state == ST_DAWN) {
        dawn_update();
    }
    light_update();
    sync_sprites();
}

/* The game over's frames: the light and the sprites go on. */
void idle_step(void) __bank(1)
{
    light_update();
    sync_sprites();
}

static void draw(void)
{
    kit_fr_begin();
    kit_spr_frame();
    flare_draw();
    hud_draw();
    dawn_draw();
    kit_db_end();
}

uint8_t pilot(void) __bank(1);
void level_setup(void) __bank(1);

/* The front end: a new game (mode 1: the attract mode, the pilot plays a
   garden of its own). */
void start(uint8_t mode)
{
    g_demo = mode;
    g_level = g_levsel;
    if (mode) {
        g_demot = 1500;             /* 30 seconds */
        g_level = g_demolv;
        g_demolv = (g_demolv + 1) & (NLEVELS - 1);
    }
    g_lives = 3;
    g_score[0] = g_score[1] = g_score[2] = 0;
    g_night = 0;
    g_dbg_level = 0;
    g_dbg_deaths = 0;
    g_loops = 0;
    g_extra = 0x02;                 /* the first extra life at 20 000 */
    g_over = 0;
    g_hiscore[0] = kit_hs_tab[0].score[0];
    g_hiscore[1] = kit_hs_tab[0].score[1];
    g_hiscore[2] = kit_hs_tab[0].score[2];
    level_setup();
    intro_draw();
}

/* One update (the front end calls it after reading the controls). */
void frame(uint8_t el)
{
    (void)el;
    if (g_state == ST_INTRO) {
        intro_step();
        return;
    }
    if (g_state >= ST_OVER) {       /* game over: the garden still glows */
        draw();
        idle_step();
        return;
    }
    draw();
    if (g_demo && !--g_demot) {
        g_state = ST_QUIT;
        g_over = 1;
        return;
    }
    step();
    if (g_state == ST_DAWN && !g_timer) {
        g_dbg_level++;              /* dawn finished: the next garden */
        if (g_demo) {
            g_state = ST_QUIT;
            g_over = 1;
            return;
        }
        if (++g_level == NLEVELS) {
            g_night++;              /* all gardens lit: a harder night */
            g_level = 0;
        }
        level_setup();
        intro_draw();
    }
}

/* ---- the attract mode's pilot: to the nearest lantern not burning full,
   flaring at creatures close by, a random wriggle when stuck --------- */
static uint8_t pl_lastx, pl_lasty, pl_stuck, pl_wdir, pl_best = 0xFF;

uint8_t pilot(void) __bank(1)
{
    ent_t *p = &ent[0];
    uint8_t k = 0, best = 0xFF, bd = 0xFF;
    lant_t *l = lant;
    if (g_state != ST_PLAY)
        return 0;
    if (pl_stuck) {
        pl_stuck--;
        return pl_wdir;
    }
    best = pl_best;                 /* the target: looked for every 8th frame */
    if ((g_tick & 7) == 0 || best >= g_nlant || lant[best].tgt == 3) {
        best = 0xFF;
        for (uint8_t i = 0; i < g_nlant; i++, l++) {
            uint8_t d;
            if (l->tgt == 3)
                continue;
            d = (absdiff(l->col << 3, p->x) >> 1) + (absdiff(l->row << 3, p->y) >> 1);
            if (d < bd) {
                bd = d;
                best = i;
            }
        }
        pl_best = best;
    }
    if (best != 0xFF) {
        uint8_t tx = lant[best].col << 3, ty = lant[best].row << 3;
        if (tx > p->x + 2)
            k |= KIT_IN_RIGHT;
        else if (tx + 2 < p->x)
            k |= KIT_IN_LEFT;
        if (ty > p->y + 2)
            k |= KIT_IN_DOWN;
        else if (ty + 2 < p->y)
            k |= KIT_IN_UP;
    }
    {
        ent_t *e = &ent[1];
        for (uint8_t n = 1; n < SLOTS; n++, e++)
            if (e->type && e->type != ET_MOTH && e->st < ES_DYING && absdiff(e->x, p->x) < 28 && absdiff(e->y, p->y) < 28 && g_glow >= 40)
                k |= KIT_IN_FIRE;
    }
    if ((g_tick & 15) == 0) {
        if (absdiff(p->x, pl_lastx) < 3 && absdiff(p->y, pl_lasty) < 3) {
            pl_stuck = 20;
            pl_wdir = 1 << (kit_rand(0) & 3);
        }
        pl_lastx = p->x;
        pl_lasty = p->y;
    }
    return k;
}

void title(void)
{
    kit_print_str((const char *)logo_text, 0, 0, 0x46, 0, 0, 0);
    kit_print_str("2", 29, 3, 0x46, 0, 0, 0);
    kit_print_str("KEEP THE LANTERNS BURNING", 3, 6, 0x45, 0, 0, 0);
}

static const kit_fe_game g2_game = {
    start, frame, pilot, title, &g_over, g_score, (uint8_t *)REC_BUF, REC_SIZE, (const char *)g2_ticker, "GLIMMER2",
    KIT_BRIGHT | KIT_INK_CYAN, KIT_BRIGHT | KIT_PAPER_YELLOW, 150
};

#ifdef VAR_ULAPLUS
/* The ULAplus build: a night garden's palette (G3 R3 B2) for the same
   attributes; set 0 inks, papers, set 1 (BRIGHT) inks, papers; the
   FLASH sets as 0 and 1; black is the night's dark blue in every set.
   Without ULAplus the standard colours show. */
static const uint8_t g2_palette[64] = {
    0x01, 0x22, 0x58, 0x33, 0x84, 0xA6, 0xDC, 0xDB,
    0x01, 0x21, 0x74, 0x31, 0x60, 0x86, 0xB8, 0xDA,
    0x01, 0x27, 0x7C, 0x77, 0xC4, 0xEB, 0xFC, 0xFF,
    0x01, 0x23, 0x98, 0x53, 0xA0, 0xC7, 0xF8, 0xFF,
    0x01, 0x22, 0x58, 0x33, 0x84, 0xA6, 0xDC, 0xDB,
    0x01, 0x21, 0x74, 0x31, 0x60, 0x86, 0xB8, 0xDA,
    0x01, 0x27, 0x7C, 0x77, 0xC4, 0xEB, 0xFC, 0xFF,
    0x01, 0x23, 0x98, 0x53, 0xA0, 0xC7, 0xF8, 0xFF
};
#endif

int main(void)
{
    kit_init();
    kit_sav_init();
    kit_mirror();                   /* sprites and glyphs into bank 7 too */
    kit_input_init();
    kit_snd_init();
    kit_bg_init();
    kit_spr_clear();
    kit_srand(0x4A1D);
    kit_db_enable(1);               /* 128K: two screens, no tearing */
    kit_fr_init(1);
    kit_spr_view(0, 32, 16, 192);
    kit_hs_init(g2_best);
#ifdef VAR_ULAPLUS
    kit_up_detect();
    kit_up_load(g2_palette);
#endif
    kit_fe_run(&g2_game);
}
