/* Swarm: a formation shooter on the Ferrite Game Kit (Kit 3). The game
   logic is C; the Kit draws (Sprites 2: clipped, mirrored, animated
   sprites, XOR shots, particles), flies the divers along their paths
   (actor), tests the hits (collide) and keeps the 50 fps pace (frame).
   Design: README.md. */
#include <stdint.h>
#include "kit.h"
#include "asm.h"

#define KEEPER 0        /* sprite slot 0; actors use slots 1-KIT_ACT_MAX */
#define SHOTS 1         /* XOR object 0: the keeper's shot (one at a time) */
#define BOMB0 1         /* XOR objects 1-2: the drones' bombs */
#define BOMBS 2
#define COLS 8
#define ROWS 4
#define CELLS (COLS * ROWS)

/* Actor types. */
#define T_ARRIVE 1      /* flying in to its cell */
#define T_DIVER 2       /* diving */
#define T_RETURN 3      /* escaped: coming back to bud */
#define T_WARDEN 4      /* sweeping across */
#define EV_BOMB 16      /* path event: drop a bomb */
#define EV_FACE 17      /* path event: face the way it flies now */

/* Hive cells. */
#define EMPTY 0
#define MITE 1
#define HORNET 2
#define AWAY 3          /* its drone is flying (it comes back here) */

/* Tiles (ferrite_games::swarm): a drone is two glyphs. */
#define T_MITE_A 128
#define T_HORNET_A 132
#define T_STAR 136

/* The actor's user bytes. */
#define U_CELL 0
#define U_KIND 1

static uint8_t hive[CELLS];
static uint8_t in_hive;         /* MITE or HORNET cells */
static uint8_t flying;          /* drones as actors (not the warden) */
static uint8_t arrive_next;     /* the cell the next arrival takes */
static uint8_t ripple;          /* the cell whose wings beat next */
static uint8_t clear_at = CELLS; /* a new game: the cells' tiles cleared, 4 a frame */
static uint8_t flap;            /* 0 / 2: wing glyphs of this pass */
static uint8_t round_no;
static uint8_t dive_wait;       /* frames to the next dive */
static uint8_t dive_every;
static uint8_t warden_due;
static uint8_t warden_on;       /* the warden is flying */
static uint8_t lives;
static uint8_t hurt;            /* frames the keeper is safe after a hit */
uint8_t score[3];               /* BCD, 6 digits (the front end reads it) */
static uint8_t score_dirty;
static int16_t keeper_x;
static uint8_t shot_y[SHOTS];   /* 0: free */
static uint8_t shot_x[SHOTS];
static uint8_t bomb_y[BOMBS];
static uint8_t bomb_x[BOMBS];
uint8_t autoplay = 1;           /* the attract mode plays itself (the tests read it) */
uint16_t ticks;                 /* main loop iterations (the tests read it) */
uint8_t game_over;
uint16_t buds;                  /* drones grown by returning divers (the tests read it) */

static const uint8_t row_ink[4] = { KIT_INK_MAGENTA, KIT_INK_CYAN, KIT_INK_GREEN, KIT_INK_YELLOW };

/* Sound effects: frames, period, sweep, volume and flags. */
static const kit_sfx_step sfx_shot[] = { { 4, 20, 8, 12 * KIT_SFX_VOL }, { KIT_SFX_END } };
static const kit_sfx_step sfx_boom[] = { { 10, 200, -12, 15 * KIT_SFX_VOL | KIT_SFX_NOISE }, { KIT_SFX_END } };
static const kit_sfx_step sfx_bud[] = { { 6, 90, -6, 10 * KIT_SFX_VOL }, { KIT_SFX_END } };
static const kit_sfx_step sfx_hurt[] = { { 30, 250, -4, 15 * KIT_SFX_VOL | KIT_SFX_NOISE }, { KIT_SFX_END } };

/* Paths (the actor module's steps: cmd, a, b, frames). */
static kit_path_step arrive_left[] = {
    { KIT_PATH_VEL, 56, 14, 14 },
    { KIT_PATH_TURN, 18, 0, 30 },
    { KIT_PATH_HOME, 56, 0, 0 },
    { KIT_PATH_END, 0, 0, 0 },
};
static kit_path_step arrive_right[] = {
    { KIT_PATH_VEL, -56, 14, 14 },
    { KIT_PATH_TURN, -18, 0, 30 },
    { KIT_PATH_HOME, 56, 0, 0 },
    { KIT_PATH_END, 0, 0, 0 },
};
static kit_path_step dive_mite_l[] = {
    { KIT_PATH_VEL, 0, -12, 6 },
    { KIT_PATH_TURN, -14, 0, 26 },
    { KIT_PATH_AIM, 40, 0, 0 },
    { KIT_PATH_TURN, 0, 0, 24 },
    { KIT_PATH_EVENT, EV_BOMB, 0, 0 },
    { KIT_PATH_TURN, 3, 0, 90 },
    { KIT_PATH_END, 0, 0, 0 },
};
static kit_path_step dive_mite_r[] = {
    { KIT_PATH_VEL, 0, -12, 6 },
    { KIT_PATH_TURN, 14, 0, 26 },
    { KIT_PATH_AIM, 40, 0, 0 },
    { KIT_PATH_TURN, 0, 0, 24 },
    { KIT_PATH_EVENT, EV_BOMB, 0, 0 },
    { KIT_PATH_TURN, -3, 0, 90 },
    { KIT_PATH_END, 0, 0, 0 },
};
/* Hornets dive at the keeper, then loop out past a side of the screen. */
static kit_path_step dive_hornet_l[] = {
    { KIT_PATH_VEL, -8, -10, 6 },
    { KIT_PATH_EVENT, EV_FACE, 0, 0 },
    { KIT_PATH_TURN, -18, 0, 20 },
    { KIT_PATH_AIM, 48, 0, 0 },
    { KIT_PATH_EVENT, EV_FACE, 0, 0 },
    { KIT_PATH_TURN, 0, 0, 20 },
    { KIT_PATH_EVENT, EV_BOMB, 0, 0 },
    { KIT_PATH_TURN, 10, 0, 20 },
    { KIT_PATH_EVENT, EV_FACE, 0, 0 },
    { KIT_PATH_TURN, 10, 0, 20 },
    { KIT_PATH_VEL, -48, -4, 90 },
    { KIT_PATH_EVENT, EV_FACE, 0, 0 },
    { KIT_PATH_END, 0, 0, 0 },
};
static kit_path_step dive_hornet_r[] = {
    { KIT_PATH_VEL, 8, -10, 6 },
    { KIT_PATH_EVENT, EV_FACE, 0, 0 },
    { KIT_PATH_TURN, 18, 0, 20 },
    { KIT_PATH_AIM, 48, 0, 0 },
    { KIT_PATH_EVENT, EV_FACE, 0, 0 },
    { KIT_PATH_TURN, 0, 0, 20 },
    { KIT_PATH_EVENT, EV_BOMB, 0, 0 },
    { KIT_PATH_TURN, -10, 0, 20 },
    { KIT_PATH_EVENT, EV_FACE, 0, 0 },
    { KIT_PATH_TURN, -10, 0, 20 },
    { KIT_PATH_VEL, 48, -4, 90 },
    { KIT_PATH_EVENT, EV_FACE, 0, 0 },
    { KIT_PATH_END, 0, 0, 0 },
};
static kit_path_step come_back[] = {
    { KIT_PATH_VEL, 0, 24, 16 },
    { KIT_PATH_HOME, 32, 0, 0 },
    { KIT_PATH_END, 0, 0, 0 },
};
static kit_path_step sweep_right[] = {
    { KIT_PATH_VEL, 24, 0, 255 },
    { KIT_PATH_VEL, 24, 0, 30 },
    { KIT_PATH_END, 0, 0, 0 },
};
static kit_path_step sweep_left[] = {
    { KIT_PATH_VEL, -24, 0, 255 },
    { KIT_PATH_VEL, -24, 0, 30 },
    { KIT_PATH_END, 0, 0, 0 },
};

/* The arrivals: a drone every 6 frames from beyond the top corners. */
#define W(p, x) { 6, T_ARRIVE, p, x, 24 }
static kit_wave_step arrivals[] = {
    W(arrive_left, -12), W(arrive_right, 268), W(arrive_left, -12), W(arrive_right, 268),
    W(arrive_left, -12), W(arrive_right, 268), W(arrive_left, -12), W(arrive_right, 268),
    W(arrive_left, -12), W(arrive_right, 268), W(arrive_left, -12), W(arrive_right, 268),
    W(arrive_left, -12), W(arrive_right, 268), W(arrive_left, -12), W(arrive_right, 268),
    W(arrive_left, -12), W(arrive_right, 268), W(arrive_left, -12), W(arrive_right, 268),
    W(arrive_left, -12), W(arrive_right, 268), W(arrive_left, -12), W(arrive_right, 268),
    W(arrive_left, -12), W(arrive_right, 268), W(arrive_left, -12), W(arrive_right, 268),
    W(arrive_left, -12), W(arrive_right, 268), W(arrive_left, -12), W(arrive_right, 268),
    { KIT_WAVE_END, 0, 0, 0, 0 },
};

/* (shifts and adds: no multiplies in the per-frame code) */
static uint8_t cell_col(uint8_t cell) { uint8_t c = cell & 7; return 4 + (c << 1) + c; }
static uint8_t cell_row(uint8_t cell) { return 3 + ((cell >> 3) << 1); }
static int16_t cell_x(uint8_t cell) { return ((int16_t)cell_col(cell) << 3) + 8; }
static int16_t cell_y(uint8_t cell) { return ((int16_t)cell_row(cell) << 3) + 4; }
/* actor n and back */
static kit_actor *actor(uint8_t n) { return &kit_act[n]; }
static uint8_t actor_no(kit_actor *a) { return a - kit_act; }
static uint8_t cell_kind(uint8_t cell) { return cell < 8 ? HORNET : MITE; }

static void put_tiles(uint8_t cell, uint8_t glyph)
{
    uint8_t col = cell_col(cell), row = cell_row(cell);
    kit_bg_set_glyph(glyph, col, row);
    kit_bg_set_glyph(glyph ? glyph + 1 : 0, col + 1, row);
}

static uint8_t drone_glyph(uint8_t cell)
{
    return (hive[cell] == HORNET ? T_HORNET_A : T_MITE_A) + flap;
}

static void colour_hive(void)
{
    for (uint8_t r = 0; r < ROWS; r++) {
        uint8_t ink = row_ink[r] | KIT_BRIGHT;
        uint8_t *a = kit_bg_attr[3 + r * 2];
        for (uint8_t c = 4; c < 28; c++)
            a[c] = ink;
    }
    kit_bg_refresh_attrs();
}

/* One part of the status line a frame (the score, the hive, the
   ships), so that printing it never adds much to a busy frame. */
static void draw_hud(uint8_t part)
{
    if (part == 0)
        kit_print_bcd(score, 3, 6, 0, KIT_BRIGHT | KIT_INK_WHITE);
    else if (part == 1)
        kit_print_u8(in_hive + flying, 19, 0, KIT_BRIGHT | KIT_INK_YELLOW);
    else
        kit_print_u8(lives, 29, 0, KIT_BRIGHT | KIT_INK_CYAN);
}

/* Points in tens (1 = 10 points; up to 19): as packed BCD, the last
   digit always 0. */
static void add_score(uint8_t tens)
{
    uint8_t v[3] = { 0, 0, 0 };
    if (tens >= 10) {
        v[1] = 1;
        tens -= 10;
    }
    v[2] = tens << 4;
    kit_bcd_add(score + 2, v + 2, 3);
    score_dirty = 3 + 3 * kit_machine; /* 3 parts, on each screen */
}

static void start_round(void)
{
    for (uint8_t i = 0; i < CELLS; i++)
        hive[i] = EMPTY;
    in_hive = 0;
    arrive_next = 0;
    dive_every = round_no < 6 ? 90 - round_no * 12 : 20;
    dive_wait = 250;
    warden_due = 1;
    kit_act_wave(arrivals);
}

/* A drone settles in its cell (arriving, or back from a dive). */
static void settle(uint8_t cell)
{
    hive[cell] = cell_kind(cell);
    in_hive++;
    put_tiles(cell, drone_glyph(cell));
}

/* Budding: the drone back from a dive grows a new one in the nearest
   empty cell of its row, else of the row below. */
static void bud(uint8_t cell)
{
    static const int8_t near[] = { -1, 1, -2, 2, 8, -8, 7, 9, -9, -7 };
    for (uint8_t i = 0; i < sizeof near; i++) {
        int8_t n = (int8_t)cell + near[i];
        if (n < 0 || n >= CELLS)
            continue;
        if (((n ^ cell) & 0xF8) && near[i] > -2 && near[i] < 2)
            continue; /* (not across a row end) */
        if (hive[n] == EMPTY) {
            settle(n);
            buds++;
            kit_sfx_play(sfx_bud, 1);
            return;
        }
    }
}

static void drop_bomb(int16_t x, int16_t y)
{
    if (x < 4 || x > 251 || y < 8 || y > 170)
        return;
    for (uint8_t b = 0; b < BOMBS; b++) {
        if (!bomb_y[b]) {
            bomb_x[b] = x - 4;
            bomb_y[b] = y;
            kit_spr_move_xor(BOMB0 + b, bomb_x[b], bomb_y[b]);
            return;
        }
    }
}

/* The actors' events (the Kit calls this: HL = IX = the actor). */
static void on_actor(kit_actor *a)
{
    uint8_t n = actor_no(a);
    uint8_t slot = n + 1;
    uint8_t cell = a->user[U_CELL];
    switch (a->event) {
    case KIT_ACT_EV_SPAWN: /* an arrival from the wave */
        cell = arrive_next++;
        a->user[U_CELL] = cell;
        hive[cell] = AWAY;
        a->home_x = cell_x(cell);
        a->home_y = cell_y(cell);
        flying++;
        kit_anim_play(slot, cell_kind(cell) == HORNET ? gfx_hornet_right : gfx_mite_flap);
        kit_spr_ink(slot, row_ink[cell >> 3] | KIT_BRIGHT);
        break;
    case KIT_ACT_EV_HOME: /* in its cell: tiles again */
        flying--;
        settle(cell);
        if (a->type == T_RETURN)
            bud(cell);
        kit_act_kill(n);
        break;
    case KIT_ACT_EV_END:
        if (a->type == T_WARDEN) {
            warden_on = 0;
            kit_act_kill(n);
        } else if (a->type == T_DIVER) {
            /* escaped: back in over the top, to its cell, to bud */
            a->type = T_RETURN;
            a->x = cell_x(cell);
            a->y = -12;
            a->home_x = cell_x(cell);
            a->home_y = cell_y(cell);
            kit_act_path(n, come_back);
        } else {
            /* an arrival or a return that never got home: settle now */
            flying--;
            settle(cell);
            kit_act_kill(n);
        }
        break;
    case EV_BOMB:
        drop_bomb(a->x, a->y + 6);
        break;
    case EV_FACE: /* hornets face the way they fly (mirrored frames) */
        kit_anim_play(slot, a->vx < 0 ? gfx_hornet_left : gfx_hornet_right);
        break;
    }
}

static void dive(void)
{
    uint8_t cell = kit_rand_below(CELLS);
    for (uint8_t i = 0; i < CELLS; i++, cell = (cell + 1) & (CELLS - 1)) {
        uint8_t kind = hive[cell];
        if (kind != MITE && kind != HORNET)
            continue;
        uint8_t n = kit_act_spawn(T_DIVER, cell_x(cell), cell_y(cell));
        if (n == 0xFF)
            return;
        kit_actor *a = actor(n);
        a->user[U_CELL] = cell;
        a->user[U_KIND] = kind;
        hive[cell] = AWAY;
        in_hive--;
        flying++;
        put_tiles(cell, 0);
        uint8_t left = (cell & 7) < 4;
        if (kind == HORNET)
            kit_act_path(n, left ? dive_hornet_l : dive_hornet_r);
        else
            kit_act_path(n, left ? dive_mite_l : dive_mite_r);
        kit_anim_play(n + 1, kind == HORNET ? gfx_hornet_left : gfx_mite_flap);
        kit_spr_ink(n + 1, row_ink[cell >> 3] | KIT_BRIGHT);
        return;
    }
}

static void warden(void)
{
    uint8_t from_left = round_no & 1;
    uint8_t n = kit_act_spawn(T_WARDEN, from_left ? -16 : 272, 48);
    if (n == 0xFF)
        return;
    warden_due = 0;
    warden_on = 1;
    kit_act_path(n, from_left ? sweep_right : sweep_left);
    kit_anim_play(n + 1, gfx_warden_walk);
    kit_spr_ink(n + 1, KIT_BRIGHT | KIT_INK_RED);
}

/* Something was hit at x, y: its burst. */
static void burst(int16_t x, int16_t y)
{
    if (x >= 0 && x < 256 && y >= 8 && y < 192)
        kit_pt_burst(x, y, 4);
    kit_sfx_play(sfx_boom, 2);
}

/* A shot at x, y: a flying actor, else a drone in the hive. */
static uint8_t shot_hits(uint8_t x, uint8_t y)
{
    uint8_t slot = flying || warden_on ? kit_col_find(x, y) : 0xFF;
    if (slot != 0xFF) {
        uint8_t n = slot - 1;
        kit_actor *a = actor(n);
        if (a->type == T_WARDEN) {
            add_score(10);
            warden_on = 0;
        } else {
            add_score(3);
            hive[a->user[U_CELL]] = EMPTY;
            flying--;
        }
        burst(a->x, a->y);
        kit_act_kill(n);
        return 1;
    }
    uint8_t g = kit_col_tile(x, y);
    if (g >= T_MITE_A && g < T_STAR) {
        uint8_t col = (x >> 3) - 4, row = (y >> 3) - 3, c3 = 0;
        while (col >= 3) {
            col -= 3;
            c3++;
        }
        uint8_t cell = ((row >> 1) << 3) + c3;
        if (hive[cell] == MITE || hive[cell] == HORNET) {
            hive[cell] = EMPTY;
            in_hive--;
            put_tiles(cell, 0);
            add_score(1);
            burst(cell_x(cell), cell_y(cell));
            return 1;
        }
    }
    return 0;
}

static void move_shots(uint8_t el)
{
    for (uint8_t s = 0; s < SHOTS; s++) {
        if (!shot_y[s])
            continue;
        uint8_t d = (el << 2) + (el << 1);
        if (shot_y[s] < 10 + d) {
            shot_y[s] = 0;
            kit_spr_hide_xor(s);
            continue;
        }
        shot_y[s] -= d;
        if (shot_hits(shot_x[s] + 3, shot_y[s])) {
            shot_y[s] = 0;
            kit_spr_hide_xor(s);
            continue;
        }
        kit_spr_move_xor(s, shot_x[s], shot_y[s]);
    }
}

static void keeper_hit(void)
{
    if (hurt)
        return;
    burst(keeper_x, 180);
    kit_sfx_play(sfx_hurt, 3);
    hurt = 120;
    if (lives)
        lives--;
    score_dirty = 3 + 3 * kit_machine;
    if (!lives)
        game_over = 1;
}

static void move_bombs(uint8_t el)
{
    for (uint8_t b = 0; b < BOMBS; b++) {
        if (!bomb_y[b])
            continue;
        bomb_y[b] += (el << 1) + el;
        if (bomb_y[b] > 186) {
            bomb_y[b] = 0;
            kit_spr_hide_xor(BOMB0 + b);
            continue;
        }
        if (kit_col_point(KEEPER, bomb_x[b] + 3, bomb_y[b] + 2)) {
            bomb_y[b] = 0;
            kit_spr_hide_xor(BOMB0 + b);
            keeper_hit();
            continue;
        }
        kit_spr_move_xor(BOMB0 + b, bomb_x[b], bomb_y[b]);
    }
}

static void fire(void)
{
    for (uint8_t s = 0; s < SHOTS; s++) {
        if (!shot_y[s]) {
            shot_x[s] = keeper_x - 4;
            shot_y[s] = 168;
            kit_spr_move_xor(s, shot_x[s], shot_y[s]);
            kit_sfx_play(sfx_shot, 0);
            return;
        }
    }
}

/* The attract mode's autopilot (the front end's pilot: its bits go in
   through in_force): follow the lowest diving hornet still well above
   the keeper, or the hive's middle, and fire every 16 frames (the mites
   it leaves alone get away off the bottom and come back to bud). */
static int16_t want_x = 128;

uint8_t auto_keys(void)
{
    if ((ticks & 3) == 0) {
        int16_t low = -100;
        kit_actor *a = kit_act;
        want_x = 128;
        for (uint8_t n = 0; n < KIT_ACT_MAX; n++, a++) {
            if (a->type == T_DIVER && a->user[U_KIND] == HORNET && a->y > low && a->y < 120) {
                low = a->y;
                want_x = a->x;
            }
        }
    }
    int16_t want = want_x;
    uint8_t k = 0;
    if (want < keeper_x - 4)
        k |= KIT_IN_LEFT;
    if (want > keeper_x + 4)
        k |= KIT_IN_RIGHT;
    if ((ticks & 15) == 0)
        k |= KIT_IN_FIRE;
    return k;
}

static void move_keeper(uint8_t el)
{
    /* The controls as the front end read them this update (rec_step:
       the player's, the attract mode's autopilot through in_force, or
       a recorded game's). */
    uint8_t k = kit_in_now;
    uint8_t fire_now = kit_in_new & KIT_IN_FIRE;
    uint8_t d = el << 1;
    if ((k & KIT_IN_RIGHT) && keeper_x < 246)
        keeper_x += d;
    if ((k & KIT_IN_LEFT) && keeper_x > 10)
        keeper_x -= d;
    if (fire_now)
        fire();
    kit_spr_move(KEEPER, keeper_x, 180);
    kit_act_target_x = keeper_x;
    kit_act_target_y = 180;
    if (hurt) {
        hurt = hurt > el ? hurt - el : 0;
        kit_spr_ink(KEEPER, (hurt & 4) ? KIT_INK_RED | KIT_BRIGHT : KIT_INK_WHITE | KIT_BRIGHT);
    }
    if (!hurt && (flying || warden_on) && kit_col_scan(KEEPER, 1, KIT_ACT_MAX) != 0xFF)
        keeper_hit();
}

/* One drone a frame beats its wings: a ripple along the rows. */
static void ripple_wings(void)
{
    uint8_t c = ripple;
    if (hive[c] == MITE || hive[c] == HORNET)
        put_tiles(c, drone_glyph(c));
    ripple = (ripple + 1) & (CELLS - 1);
    if (!ripple)
        flap ^= 2;
}

static void draw_stars(void)
{
    uint8_t *map = &kit_bg_map[0][0];
    uint8_t *attr = &kit_bg_attr[0][0];
    for (uint16_t i = 0; i < 768; i++) {
        uint8_t r = kit_rand();
        map[i] = i >= 32 && r < 10 ? T_STAR + (r & 1) : 0;
        attr[i] = i < 32 ? KIT_INK_WHITE : (r & 1 ? KIT_INK_BLUE | KIT_BRIGHT : KIT_INK_WHITE);
    }
}

static void new_game(void)
{
    lives = 3;
    score[0] = score[1] = score[2] = 0;
    round_no = 0;
    game_over = 0;
    hurt = 0;
    keeper_x = 128;
    for (uint8_t s = 0; s < SHOTS; s++) {
        shot_y[s] = 0;
        kit_spr_hide_xor(s);
    }
    for (uint8_t b = 0; b < BOMBS; b++) {
        bomb_y[b] = 0;
        kit_spr_hide_xor(BOMB0 + b);
    }
    for (uint8_t n = 0; n < KIT_ACT_MAX; n++)
        if (actor(n)->type)
            kit_act_kill(n);
    clear_at = 0; /* the old hive's tiles go over the next frames */
    flying = 0;
    warden_on = 0;
    ticks = 0;    /* (a replay starts the same: everything else too) */
    ripple = 0;
    flap = 0;
    want_x = 128;
    start_round();
    score_dirty = 3 + 3 * kit_machine;
}

/* A game's screen and sprites (both screens): the stars, the hive's
   colours, the status line, the sprites' graphics, the actor handler. */
static void setup(void)
{
    kit_bg_init();
    kit_spr_clear();
    draw_stars();
    colour_hive();
    kit_cls(0);
    kit_bg_draw_rows(0, 24);
    /* SCORE 000000  HIVE 000  SHIPS 003: labels at columns 0, 14, 23 */
    kit_print_str("SCORE\x01\x0E\x00HIVE\x01\x17\x00SHIPS", 0, 0, KIT_INK_WHITE, 0, 0);
    kit_copy_screen();
    for (uint8_t s = 0; s < SHOTS; s++)
        kit_spr_image_xor(s, gfx_shot);
    for (uint8_t b = 0; b < BOMBS; b++)
        kit_spr_image_xor(BOMB0 + b, gfx_bomb);
    kit_spr_image(KEEPER, gfx_keeper);
    kit_spr_ink(KEEPER, KIT_BRIGHT | KIT_INK_WHITE);
    kit_act_init(on_actor);
}

/* Everything before the first page: the Kit, a game's screen and
   sprites, the hi-scores. sav_init comes before kit_mirror: it keeps
   the ROM's system variables, which the 128K's mirror copy overwrites.
   (Also the start-up of the Kit's unit tests on Swarm:
   games/kit/tests/kit3.toml.) */
void swarm_init(void)
{
    kit_init();
    kit_sav_init();
    kit_mirror();
    kit_input_init();
    kit_snd_init();
    kit_srand(0x5A3D);
    setup();
    kit_db_enable(1);
    kit_fr_init(1);
    kit_spr_view(0, 32, 8, 192);
    kit_col_range(1, KIT_ACT_MAX);
    kit_hs_init(swarm_best);
}

/* The front end (games/kit/front.asm; the record is swarm_game in
   cold.asm, with the title page's top, swarm_title) calls these. A new game: mode 1 is the attract mode (the
   autopilot plays: always the same game, from the same seed), 0 a
   player's (the seed as it is: replays restore it). */
void start(uint8_t mode)
{
    autoplay = mode;
    if (mode)
        kit_srand(0x5A3D);
    setup();
    new_game();
}

/* One update of the game (A: the frames since the last). */
void frame(uint8_t el)
{
    kit_fr_begin();
    kit_spr_frame();
    if (score_dirty) {
        score_dirty--;
        draw_hud(score_dirty % 3); /* (each part on each screen) */
    }
    kit_db_end();
    if (flying || warden_on)
        kit_col_update(); /* the hitboxes as drawn */
    move_keeper(el);
    move_shots(el);
    move_bombs(el);
    kit_act_update(el);
    kit_anim_tick(el);
    kit_pt_tick(el);
    ripple_wings();
    if (clear_at < CELLS) {
        for (uint8_t i = 0; i < 4; i++)
            put_tiles(clear_at++, 0);
    }
    if (!kit_act_wave_at) {
        if (dive_wait > el) {
            dive_wait -= el;
        } else {
            dive_wait = dive_every;
            dive();
        }
        if (warden_due && in_hive < 24)
            warden();
    }
    if (!in_hive && !flying && !kit_act_wave_at) {
        round_no++;
        start_round();
        score_dirty = 3 + 3 * kit_machine;
    }
    ticks++;
}

int main(void)
{
    swarm_init();
    kit_fe_run(&swarm_game);
}
