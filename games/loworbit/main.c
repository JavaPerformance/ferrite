/* Low Orbit: a planet-defence side scroller on the Ferrite Game Kit
   (Kit 6). The world wraps round, 2048 pixels; the planet's band is
   three scroll layers at three speeds (hills, city, ground); the ship
   and the raiders fly in the sky above it (Sprites 2), the camera
   follows the ship (dead zone, look-ahead, shake), the raiders fly paths
   and fire patterns of bullets, scripted in waves. Six seed pods on the
   ground: harvesters come down to drain them. The pods are the radar
   too: the scanner shows a raider only near a live pod. Design:
   README.md. */
#include <stdint.h>
#include "kit.h"
#include "asm.h"

#define SHIP 0          /* sprite slot 0; raiders are actors 0-2, slots 1-3 */
#define BOLTS 2         /* XOR objects 0-1; the bullets 2-5 (SCR_XO0) */
#define PODS 6
#define WORLD 2048
#define T_HARV 1        /* actor types */
#define T_LANCER 2
#define T_SPINNER 3
#define EV_PICK 8       /* path events (the Kit's own are 1-3) */
#define EV_DRAIN 9
#define EV_DRESS 10     /* a raider's sprite and colour */
#define T_POD 184       /* ferrite_games::loworbit's glyphs */
#define T_WITHERED 186
#define T_STAR 216
#define STARS 16
#define U_POD 0         /* the actor's user byte: its pod */

uint8_t score[3];               /* BCD (the front end reads it) */
uint8_t game_over;
uint8_t autoplay = 1;
uint16_t ticks;
uint16_t kills;                 /* (the tests read these) */
uint8_t pods_alive;
uint16_t drains;

static uint8_t lives, hurt, facing, score_dirty, round_no;
static uint16_t ship_xf;        /* world x, 1/16 pixel (0 .. 32767) */
static int16_t ship_vx;         /* 1/16 pixel a frame */
static uint8_t ship_y;
static uint8_t bolt_x[BOLTS], bolt_y[BOLTS], bolt_life[BOLTS];
static int8_t bolt_dx[BOLTS];
static uint16_t pod_x[PODS];
static uint8_t pod_c[PODS];     /* its x / 8: the scanner's (and the nearness test's) */
static int16_t shipx;           /* ship_xf / 16, this update's */
static uint8_t retile_q[4], retile_n; /* ground columns to redraw, one an update */
static uint8_t pod_hp[PODS];
static kit_scl_def ground_def;
static uint8_t star_x[STARS], star_col[STARS], star_g[STARS], star_at;
static const uint8_t star_seed[STARS] = { 7, 29, 52, 88, 97, 120, 149, 166, 178, 203, 215, 240, 15, 73, 142, 221 };

static const kit_cam_def view = { WORLD, 192, 0, 0, 255, 192, 96, 160, 0, 191, 48, 2 };

static const kit_sfx_step sfx_shot[] = { { 3, 30, 10, 11 * KIT_SFX_VOL }, { KIT_SFX_END } };
static const kit_sfx_step sfx_boom[] = { { 10, 200, -12, 15 * KIT_SFX_VOL | KIT_SFX_NOISE }, { KIT_SFX_END } };
static const kit_sfx_step sfx_wither[] = { { 20, 120, 6, 13 * KIT_SFX_VOL }, { KIT_SFX_END } };

/* Bullet patterns (kind, n, angle, step, speed, life): scr_event fires
   pattern e - KIT_SCR_EV of this table from a path's event e. */
static const kit_scr_pat aimed = { KIT_SCR_AIM, 1, 0, 0, 36, 80 };
static const kit_scr_pat ring = { KIT_SCR_RING, 4, 32, 64, 22, 70 };
static const kit_scr_pat spiral = { KIT_SCR_SPIRAL, 2, 22, 128, 26, 70 };
static const kit_scr_pat *const patterns[] = { &aimed, &ring, &spiral };
#define FIRE_AIMED KIT_SCR_EV
#define FIRE_RING (KIT_SCR_EV + 1)
#define FIRE_SPIRAL (KIT_SCR_EV + 2)

/* Paths (cmd, a, b, frames; velocities 1/16 pixel a frame). */
static kit_path_step harv_path[] = {
    { KIT_PATH_EVENT, EV_DRESS, 0, 0 },
    { KIT_PATH_EVENT, EV_PICK, 0, 0 },      /* home: the nearest live pod */
    { KIT_PATH_HOME, 20, 0, 0 },
    { KIT_PATH_WAIT, 0, 0, 120 },           /* draining */
    { KIT_PATH_EVENT, EV_DRAIN, 0, 0 },
    { KIT_PATH_GOTO, -2, 0, 0 },
};
static kit_path_step lancer_path[] = {
    { KIT_PATH_EVENT, EV_DRESS, 0, 0 },
    { KIT_PATH_VEL, 36, 0, 50 },
    { KIT_PATH_EVENT, FIRE_AIMED, 0, 0 },
    { KIT_PATH_VEL, 36, 10, 40 },
    { KIT_PATH_EVENT, FIRE_AIMED, 0, 0 },
    { KIT_PATH_VEL, 36, -10, 40 },
    { KIT_PATH_GOTO, -5, 0, 0 },
};
static kit_path_step spinner_path[] = {
    { KIT_PATH_EVENT, EV_DRESS, 0, 0 },
    { KIT_PATH_VEL, 10, 8, 50 },
    { KIT_PATH_EVENT, FIRE_RING, 0, 0 },
    { KIT_PATH_VEL, -10, -8, 50 },
    { KIT_PATH_EVENT, FIRE_SPIRAL, 0, 0 },
    { KIT_PATH_WAIT, 0, 0, 8 },
    { KIT_PATH_EVENT, FIRE_SPIRAL, 0, 0 },
    { KIT_PATH_GOTO, -6, 0, 0 },
};

/* A wave, as data (scr_script): raiders spread round the world; when
   it is cleared the script ends and the next round starts it again. */
static const kit_scr_step wave[] = {
    { KIT_SCR_SPAWN, T_HARV, harv_path, 320, 30 },
    { KIT_SCR_WAIT, 40, 0, 0, 0 },
    { KIT_SCR_SPAWN, T_LANCER, lancer_path, 40, 60 },
    { KIT_SCR_WAIT, 120, 0, 0, 0 },
    { KIT_SCR_SPAWN, T_SPINNER, spinner_path, 900, 50 },
    { KIT_SCR_WAIT, 90, 0, 0, 0 },
    { KIT_SCR_SPAWN, T_HARV, harv_path, 1500, 30 },
    { KIT_SCR_WAIT, 150, 0, 0, 0 },
    { KIT_SCR_SPAWN, T_LANCER, lancer_path, 1200, 80 },
    { KIT_SCR_CLEAR, 0, 0, 0, 0 },
    { KIT_SCR_END, 0, 0, 0, 0 },
};

static kit_actor *actor(uint8_t n) { return &kit_act[n]; }
static uint8_t actor_no(kit_actor *a) { return a - kit_act; }
static int16_t ship_x(void) { return shipx; }

/* The short way from a to b round the world. */
static int16_t near(int16_t d)
{
    d &= WORLD - 1;
    return d >= WORLD / 2 ? d - WORLD : d;
}

static void add_score(uint8_t tens)
{
    uint8_t v[3] = { 0, 0, 0 };
    v[2] = tens << 4;
    kit_bcd_add(score + 2, v + 2, 3);
    score_dirty = 3;
}

static void draw_hud(uint8_t part)
{
    if (part == 0)
        kit_print_bcd(score, 3, 6, 0, KIT_BRIGHT | KIT_INK_WHITE);
    else if (part == 1)
        kit_print_u8(pods_alive, 18, 0, KIT_BRIGHT | KIT_INK_GREEN);
    else
        kit_print_u8(lives, 29, 0, KIT_BRIGHT | KIT_INK_CYAN);
}

/* Pod drain_p withers: its tiles in the ground's map, redrawn over the
   next updates. (Statics, not locals: a replay's state is the same.) */
static uint8_t drain_p;

static void wither(void)
{
    lo_ground[pod_c[drain_p]] = T_WITHERED;
    lo_ground[pod_c[drain_p] + 1] = T_WITHERED + 1;
    retile_q[retile_n++] = pod_c[drain_p];
    retile_q[retile_n++] = pod_c[drain_p] + 1;
    pods_alive--;
    score_dirty = 3;
    kit_sfx_play(sfx_wither, 2);
    if (!pods_alive)
        game_over = 1;
}

/* The nearest live pod to x (PODS: none), in 8-pixel steps (the world
   is 256 of them: 8-bit differences wrap round it); near_d its distance. */
static uint8_t near_d;

static uint8_t nearest_pod(int16_t x)
{
    uint8_t best = PODS, c = x >> 3;
    near_d = 255;
    for (uint8_t p = 0; p < PODS; p++) {
        if (!pod_hp[p])
            continue;
        uint8_t d = pod_c[p] - c;
        if (d >= 128)
            d = -d;
        if (d < near_d) {
            near_d = d;
            best = p;
        }
    }
    return best;
}

/* The actors' events (HL = IX = the actor). */
static void on_actor(kit_actor *a)
{
    uint8_t ev = a->event;
    if (ev >= KIT_SCR_EV) {
        kit_scr_event(a, ev);
        return;
    }
    if (ev == EV_DRESS) {
        uint8_t slot = actor_no(a) + 1;
        if (a->type == T_HARV) {
            kit_anim_play(slot, gfx_harvester_pulse);
            kit_spr_ink(slot, KIT_BRIGHT | KIT_INK_GREEN);
        } else if (a->type == T_SPINNER) {
            kit_anim_play(slot, gfx_spinner_turn);
            kit_spr_ink(slot, KIT_BRIGHT | KIT_INK_MAGENTA);
        } else {
            kit_spr_image(slot, gfx_lancer);
            kit_spr_ink(slot, KIT_BRIGHT | KIT_INK_RED);
        }
    } else if (ev == EV_PICK) {
        uint8_t p = nearest_pod(a->x);
        a->user[U_POD] = p;
        if (p == PODS) {
            a->home_x = a->x;
            a->home_y = 40;
        } else {
            a->home_x = a->x + near(pod_x[p] + 8 - a->x);
            a->home_y = 168;
        }
    } else if (ev == EV_DRAIN) {
        drain_p = a->user[U_POD];
        if (drain_p < PODS && pod_hp[drain_p]) {
            drains++;
            if (!--pod_hp[drain_p])
                wither();
        }
        if (drain_p >= PODS || !pod_hp[drain_p])
            kit_act_path(actor_no(a), harv_path); /* the next pod */
    } else if (ev == KIT_ACT_EV_END) {
        kit_act_kill(actor_no(a));
    }
}

static void burst(int16_t sx, uint8_t y)
{
    if (sx >= 0 && sx < 256 && y >= 24 && y < 168)
        kit_pt_burst(sx, y, 4);
    kit_sfx_play(sfx_boom, 1);
}

static void ship_hit(void)
{
    if (hurt)
        return;
    hurt = 100;
    kit_cam_shake(20, 3);
    burst(kit_cam_sx(ship_x()), ship_y);
    if (lives)
        lives--;
    score_dirty = 3;
    if (!lives)
        game_over = 1;
}

/* Bolt b at its screen x, y: a raider there? */
static uint8_t bolt_hits(uint8_t b)
{
    kit_actor *a = kit_act;
    for (uint8_t n = 0; n < KIT_ACT_MAX; n++, a++) {
        if (!a->type)
            continue;
        int16_t dx = kit_cam_sx(a->x) - bolt_x[b] - 4;
        int16_t dy = a->y - bolt_y[b];
        if (dx > -10 && dx < 10 && dy > -10 && dy < 10) {
            add_score(a->type == T_HARV ? 3 : a->type == T_SPINNER ? 2 : 1);
            burst(kit_cam_sx(a->x), a->y);
            kit_act_kill(n);
            kills++;
            return 1;
        }
    }
    return 0;
}

static void fire(void)
{
    for (uint8_t b = 0; b < BOLTS; b++) {
        if (!bolt_life[b]) {
            int16_t sx = kit_cam_sx(ship_x());
            sx += facing ? -14 : 6;
            if (sx < 0 || sx > 247)
                return;
            bolt_x[b] = sx;
            bolt_y[b] = ship_y;
            bolt_dx[b] = facing ? -8 : 8;
            bolt_life[b] = 20;
            kit_spr_move_xor(b, bolt_x[b], bolt_y[b]);
            kit_sfx_play(sfx_shot, 0);
            return;
        }
    }
}

static void move_bolts(uint8_t el)
{
    for (uint8_t b = 0; b < BOLTS; b++) {
        if (!bolt_life[b])
            continue;
        int16_t x = bolt_x[b];
        for (uint8_t i = 0; i < el; i++)
            x += bolt_dx[b];
        if (bolt_life[b] <= el || x < 0 || x > 247 || bolt_hits(b)) {
            bolt_life[b] = 0;
            kit_spr_hide_xor(b);
            continue;
        }
        bolt_life[b] -= el;
        bolt_x[b] = x;
        kit_spr_move_xor(b, bolt_x[b], bolt_y[b]);
    }
}

/* The attract mode's pilot: after the nearest raider, level with it,
   firing when it is ahead. */
static int16_t want_dx;
static uint8_t want_y = 80;

uint8_t auto_keys(void)
{
    if ((ticks & 7) == 0) {
        kit_actor *a = kit_act;
        int16_t best = WORLD;
        want_dx = 0;
        for (uint8_t n = 0; n < KIT_ACT_MAX; n++, a++) {
            if (!a->type)
                continue;
            int16_t d = near(a->x - ship_x());
            int16_t m = d < 0 ? -d : d;
            if (a->type == T_HARV)
                m >>= 2;        /* the harvesters first */
            if (m < best) {
                best = m;
                want_dx = d;
                want_y = a->y < 32 ? 32 : a->y > 160 ? 160 : a->y;
            }
        }
    }
    uint8_t k = 0;
    if (want_dx > 60)
        k |= KIT_IN_RIGHT;
    else if (want_dx < -60)
        k |= KIT_IN_LEFT;
    else if (want_dx > 0 && facing)
        k |= KIT_IN_RIGHT;
    else if (want_dx < 0 && !facing)
        k |= KIT_IN_LEFT;
    if (want_y + 2 < ship_y)
        k |= KIT_IN_UP;
    if (want_y > ship_y + 2)
        k |= KIT_IN_DOWN;
    if ((ticks & 7) == 0 && want_dx > -120 && want_dx < 120)
        k |= KIT_IN_FIRE;
    return k;
}

static void move_ship(uint8_t el)
{
    uint8_t k = kit_in_now;
    if (k & KIT_IN_RIGHT) {
        facing = 0;
        if (ship_vx < 64)
            ship_vx += el << 2;
    } else if (k & KIT_IN_LEFT) {
        facing = 1;
        if (ship_vx > -64)
            ship_vx -= el << 2;
    } else if (ship_vx > 0) {
        ship_vx -= ship_vx > 2 * el ? 2 * el : ship_vx;
    } else if (ship_vx < 0) {
        ship_vx += -ship_vx > 2 * el ? 2 * el : -ship_vx;
    }
    for (uint8_t i = 0; i < el; i++)
        ship_xf += ship_vx;
    ship_xf &= 0x7FFF;
    shipx = ship_xf >> 4;
    if ((k & KIT_IN_UP) && ship_y > 32)
        ship_y -= el + el;
    if ((k & KIT_IN_DOWN) && ship_y < 160)
        ship_y += el + el;
    if (kit_in_new & KIT_IN_FIRE)
        fire();
    kit_act_target_x = ship_x();
    kit_act_target_y = ship_y;
    if (hurt) {
        hurt = hurt > el ? hurt - el : 0;
        kit_spr_ink(SHIP, (hurt & 4) ? KIT_INK_RED | KIT_BRIGHT : KIT_INK_WHITE | KIT_BRIGHT);
    }
}

/* The ship against the raiders and their bullets. */
static void ship_hits(void)
{
    static kit_scr_box box;
    box.x = ship_x() - 6;
    box.y = ship_y - 3;
    box.w = 12;
    box.h = 6;
    if (kit_scr_hit(&box) != 0xFF)
        ship_hit();
    kit_actor *a = kit_act;
    for (uint8_t n = 0; n < KIT_ACT_MAX; n++, a++) {
        if (!a->type)
            continue;
        int16_t dx = near(a->x - ship_x());
        int16_t dy = a->y - ship_y;
        if (dx > -12 && dx < 12 && dy > -8 && dy < 8) {
            burst(kit_cam_sx(a->x), a->y);
            kit_act_kill(n);
            ship_hit();
        }
    }
}

/* The stars, 4 an update: at a sixteenth of the camera's speed, glyphs
   in the background (so a sprite's erase puts them back). */
static void move_stars(void)
{
    uint8_t off = kit_cam_x >> 4;
    for (uint8_t k = 0; k < 4; k++) {
        uint8_t i = star_at;
        star_at = (star_at + 1) & (STARS - 1);
        uint8_t x = star_x[i] - off;
        uint8_t col = x >> 3, g = T_STAR + (x & 7), row = 3 + i;
        if (col != star_col[i]) {
            kit_bg_set_glyph(0, star_col[i], row);
            star_col[i] = col;
        } else if (g == star_g[i]) {
            continue;
        }
        star_g[i] = g;
        kit_bg_set_glyph(g, col, row);
    }
}

/* The scanner: the whole world an eighth of its size; the ship, the
   live pods, the view's ends, and the raiders near a live pod. */
static void scanner(void)
{
    uint8_t n = 0;
    scan_x[n] = ship_x() >> 3;
    scan_y[n++] = 9 + (ship_y >> 4);
    for (uint8_t p = 0; p < PODS; p++) {
        if (pod_hp[p]) {
            scan_x[n] = pod_c[p] + 1;
            scan_y[n++] = 22;
        }
    }
    scan_x[n] = kit_cam_x >> 3;
    scan_y[n++] = 8;
    scan_x[n] = (kit_cam_x >> 3) + 31;
    scan_y[n++] = 8;
    kit_actor *a = kit_act;
    for (uint8_t i = 0; i < KIT_ACT_MAX; i++, a++) {
        if (!a->type)
            continue;
        if (nearest_pod(a->x) != PODS && near_d < 32) {
            scan_x[n] = a->x >> 3;
            scan_y[n++] = 9 + (a->y >> 4);
        }
    }
    scan_n = n;
}

static void colours(void)
{
    for (uint8_t c = 0; c < 32; c++) {
        kit_bg_attr[0][c] = KIT_INK_WHITE;
        kit_bg_attr[1][c] = kit_bg_attr[2][c] = (KIT_INK_BLUE << 3) | KIT_INK_WHITE | KIT_BRIGHT;
        for (uint8_t r = 3; r < 19; r++)
            kit_bg_attr[r][c] = KIT_INK_WHITE;
        kit_bg_attr[19][c] = kit_bg_attr[20][c] = KIT_INK_WHITE;
        kit_bg_attr[21][c] = map_orbit_attrs[0];
        kit_bg_attr[22][c] = KIT_INK_CYAN;
        kit_bg_attr[23][c] = c ? map_orbit_attrs[2] : 0;
    }
}

static void new_game(void)
{
    lives = 3;
    score[0] = score[1] = score[2] = 0;
    game_over = 0;
    hurt = 0;
    round_no = 0;
    kills = drains = 0;
    ticks = 0;
    facing = 0;
    ship_vx = 0;
    ship_y = 80;
    ship_xf = map_orbit_START_X << 4;
    shipx = map_orbit_START_X;
    want_dx = 0;
    want_y = 80;
    star_at = 0;
    retile_n = drain_p = 0;
    for (uint8_t i = 0; i < 4; i++)
        retile_q[i] = 0;
    for (uint8_t b = 0; b < BOLTS; b++) {
        bolt_life[b] = 0;
        kit_spr_hide_xor(b);
    }
    for (uint8_t n = 0; n < KIT_ACT_MAX; n++)
        if (actor(n)->type)
            kit_act_kill(n);
    /* the pods (the map's entities) and the ground, whole again */
    const uint8_t *e = map_orbit_ents + 1;
    pods_alive = 0;
    for (uint8_t p = 0; p < PODS; p++, e += 5) {
        pod_x[p] = e[1] | (e[2] << 8);
        pod_c[p] = pod_x[p] >> 3;
        pod_hp[p] = 3;
        pods_alive++;
    }
    for (uint16_t i = 0; i < 256; i++)
        lo_ground[i] = map_orbit_m2[i];
    kit_scl_layer(2, &ground_def);
    kit_scl_dirty(0);
    kit_scl_dirty(1);
    kit_scr_clear();
    kit_scr_script(wave);
    kit_cam_init(&view);
    kit_cam_jump(ship_x(), ship_y);
    score_dirty = 3;
}

/* A game's screen (both screens) and sprites. */
static void setup(void)
{
    kit_bg_init();
    lo_clear_queue();
    kit_spr_clear();
    colours();
    for (uint8_t r = 3; r < 3 + STARS; r++)    /* (the last game's stars) */
        for (uint8_t c = 0; c < 32; c++)
            kit_bg_map[r][c] = 0;
    for (uint8_t i = 0; i < STARS; i++) {
        star_x[i] = star_seed[i];
        star_col[i] = star_x[i] >> 3;
        star_g[i] = T_STAR + (star_x[i] & 7);
        kit_bg_map[3 + i][star_col[i]] = star_g[i];
    }
    kit_cls(0);
    kit_bg_draw_rows(0, 24);
    kit_print_str("SCORE\x01\x0D\x00PODS\x01\x17\x00SHIPS", 0, 0, KIT_INK_WHITE, 0, 0);
    kit_copy_screen();
    scan_reset();
    for (uint8_t b = 0; b < BOLTS; b++)
        kit_spr_image_xor(b, gfx_bolt);
    kit_spr_image(SHIP, gfx_skimmer);
    for (uint8_t n = 1; n <= KIT_ACT_MAX; n++)
        kit_spr_image(n, gfx_lancer);   /* (until a raider's first step dresses it) */
    kit_spr_ink(SHIP, KIT_BRIGHT | KIT_INK_WHITE);
    kit_act_init(on_actor);
    kit_scr_init(patterns, gfx_bullet);
}

/* Once: the Kit, the hills' and the city's rings (scl_layer fills
   them), the ground's layer record (its map in RAM: pods wither), the
   hi-scores. One screen on both machines (cold.asm: no room for the
   128K's double buffer). */
void lo_init(void)
{
    kit_init();
    kit_sav_init();
    kit_scl_init();
    kit_scl_layer(0, &map_orbit[0]);
    kit_scl_layer(1, &map_orbit[1]);
    uint8_t *d = (uint8_t *)&ground_def;
    const uint8_t *s = (const uint8_t *)&map_orbit[2];
    for (uint8_t i = 0; i < 16; i++)
        d[i] = s[i];
    ground_def.map = lo_ground;
    kit_input_init();
    kit_snd_init();
    kit_srand(0x0B17);
    setup();
    kit_fr_init(2);             /* 25 fps (docs/kit2/K6.md: the measures) */
    kit_spr_view(0, 32, 24, 168);
    kit_scl_view(0, 32, 168, 192);
    kit_hs_init(lo_best);
}

/* The front end calls these (lo_game in cold.asm). */
void start(uint8_t mode)
{
    autoplay = mode;
    if (mode)
        kit_srand(0x0B17);
    setup();
    new_game();
}

void frame(uint8_t el)
{
    kit_fr_begin();
    kit_scl_draw();
    for (uint8_t n = 0; n < KIT_ACT_MAX; n++)   /* raiders down in the band */
        if (actor(n)->type == T_HARV && actor(n)->y > 160)
            kit_scl_stamp(n + 1);
    kit_spr_frame();
    scan_draw();
    if (score_dirty) {
        score_dirty--;
        draw_hud(score_dirty % 3);
    }
    kit_db_end();
    move_ship(el);
    kit_cam_follow(ship_x(), ship_y, facing ? -1 : 1);
    kit_scl_move(kit_cam_ox & (WORLD - 1), 0);
    kit_spr_image(SHIP, facing ? gfx_skimmer_l : gfx_skimmer);
    kit_spr_move(SHIP, kit_cam_sx(ship_x()), ship_y);
    move_bolts(el);
    kit_act_update(el);
    kit_actor *a = kit_act;
    for (uint8_t n = 0; n < KIT_ACT_MAX; n++, a++)
        a->x &= WORLD - 1;
    kit_scr_update(el);
    kit_cam_sprites();
    kit_anim_tick(el);
    kit_pt_tick(el);
    if (!hurt)
        ship_hits();
    if (retile_n)
        kit_scl_retile(2, retile_q[--retile_n]);
    else
        move_stars();
    scanner();
    if (!kit_scr_at && !game_over) {
        round_no++;
        kit_scr_script(wave);
    }
    ticks++;
}

int main(void)
{
    lo_init();
    kit_fe_run(&lo_game);
}
