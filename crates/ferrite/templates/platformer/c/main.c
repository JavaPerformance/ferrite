/* A flick-screen platformer from Kit's demo, Rooms (games/rooms/README.md).
 *
 * Pip climbs an old observatory looking for the sparks that went out:
 * 24 rooms on the 128K (12 of them packed in RAM bank 1), the 12 rooms
 * of the 48K's world in main memory. The world is gfx/world.zxa (the
 * graphics studio's map editor); the Kit does the rest:
 *
 *   map.asm   rooms (room_load unpacks one, room_show draws it at one
 *             flip), exits per machine, spawns, items that stay taken,
 *             tile flags (map_at), animated tiles (map_anim)
 *   plat.asm  the physics: variable jump, coyote time, slopes, ladders,
 *             moving platforms that carry (pf_step, pf_plats_move)
 *   bank.asm  the rooms as resources (bk_table, bk_load: ZX0 from a bank
 *             or from main memory)
 *
 * The game here: leaving the room by an edge, the sparks, the enemies
 * (crawlers walk, bats fly up and down), lives, the HUD, the attract
 * mode's player (auto_input). The front end is Kit's (front.asm:
 * the title, menus, hi-scores, the attract mode replaying the last
 * game; the record is rooms_game below, its code in cold.asm).
 */
#include <stdint.h>
#include "kit.h"
#include "asm.h"

/* Sprite slots. */
#define PIP 0
#define ENEMY0 1
#define ENEMIES 3
#define LIFT0 4
#define LIFTS 2

/* Entity types (world.zxa's `type` lines); bit 7: an item. */
#define T_SPARK 1
#define T_CRAWLER 2
#define T_BAT 3
#define T_LIFT 4
#define T_ELEV 5
#define ITEM 0x80

/* The spark's tile (world.zxa's tile 13) as a glyph. */
#define SPARK_TILE 13
#define SPARK_ATTR (KIT_BRIGHT | KIT_INK_YELLOW)
#define SPARKS_MAX 6

#define HUD_ATTR (KIT_BRIGHT | KIT_INK_WHITE)
#define TOP (KIT_MAP_TOP * 8) /* the map's first pixel row */
#define HEIGHT (192 - TOP)

kit_pf_body pip;
uint8_t room_in;    /* the room Pip came into, and where: a life lost */
int16_t in_x, in_y; /* starts there again */
uint8_t lives, got, total, dead, won;
uint8_t game_over;  /* the front end waits, then the hi-scores */
uint8_t score[1];   /* the sparks taken, packed BCD (the hi-scores) */
uint8_t tick;       /* frames played (the enemies' and autopilot's beat) */
uint8_t facing;     /* 0 right, 1 left */
uint8_t pose;       /* the frame shown */
uint8_t walk_at;
uint8_t autoplay, auto_left, auto_bits, auto_dir;
uint8_t hud_parts;  /* parts of the HUD to draw (1 counts, 2 the name) */
uint8_t hud_left;   /* frames to draw them on (both screens: 2) */
uint16_t room_changes;
uint8_t last_change; /* frames the last room change took */

/* The sparks in this room: their cell, item bit and what they cover. */
uint8_t sp_n;
uint8_t sp_col[SPARKS_MAX], sp_row[SPARKS_MAX], sp_bit[SPARKS_MAX];
uint8_t sp_glyph[SPARKS_MAX], sp_attr[SPARKS_MAX];

/* Enemies: crawlers patrol left and right, bats up and down. */
uint8_t en_type[ENEMIES];
int16_t en_x[ENEMIES], en_y[ENEMIES];
int16_t en_lo[ENEMIES], en_hi[ENEMIES];
int8_t en_d[ENEMIES];

static void *const pip_frames[10] = {
    gfx_pip_stand, gfx_pip_walk1, gfx_pip_walk2, gfx_pip_jump, gfx_pip_climb,
    gfx_pip_stand_l, gfx_pip_walk1_l, gfx_pip_walk2_l, gfx_pip_jump_l, gfx_pip_climb_l,
};

static void hud(uint8_t parts)
{
    hud_parts |= parts;
    hud_left = 2;
}

static void place_sparks(void)
{
    sp_n = 0;
    for (uint8_t i = 0; i < kit_room_nspawn; i++) {
        kit_spawn *s = &kit_room_spawns[i];
        if (s->type != (ITEM | T_SPARK) || sp_n == SPARKS_MAX)
            continue;
        uint8_t col = s->x >> 3, row = s->y >> 3;
        sp_col[sp_n] = col;
        sp_row[sp_n] = row;
        sp_bit[sp_n] = s->param;
        sp_glyph[sp_n] = kit_bg_map[row][col];
        sp_attr[sp_n] = kit_bg_attr[row][col];
        kit_bg_map[row][col] = map_world.glyph0 + SPARK_TILE;
        kit_bg_attr[row][col] = SPARK_ATTR;
        sp_n++;
    }
}

static void place_things(void)
{
    uint8_t e = 0, l = 0;
    for (uint8_t i = 0; i < kit_room_nspawn; i++) {
        kit_spawn *s = &kit_room_spawns[i];
        uint8_t t = s->type;
        if ((t == T_CRAWLER || t == T_BAT) && e < ENEMIES) {
            en_type[e] = t;
            en_x[e] = s->x;
            en_y[e] = s->y;
            en_lo[e] = t == T_CRAWLER ? s->x : s->y;
            en_hi[e] = en_lo[e] + s->param;
            en_d[e] = 1;
            kit_spr_image(ENEMY0 + e, t == T_CRAWLER ? gfx_crawler_a : gfx_bat_a);
            kit_spr_ink(ENEMY0 + e, KIT_BRIGHT | (t == T_CRAWLER ? KIT_INK_GREEN : KIT_INK_MAGENTA));
            e++;
        } else if ((t == T_LIFT || t == T_ELEV) && l < LIFTS) {
            kit_pf_plat *p = &kit_pf_plats[l];
            p->x = s->x;
            p->y = s->y;
            p->w = 16;
            p->dx = t == T_LIFT;
            p->dy = t == T_ELEV;
            p->lo = t == T_LIFT ? s->x : s->y;
            p->hi = p->lo + s->param;
            p->rate = 2;
            p->time = 1;
            p->moved = 0;
            kit_spr_image(LIFT0 + l, gfx_lift);
            kit_spr_ink(LIFT0 + l, KIT_BRIGHT | KIT_INK_YELLOW);
            kit_spr_move(LIFT0 + l, p->x, p->y);
            l++;
        }
    }
    for (uint8_t i = e; i < ENEMIES; i++) {
        en_type[i] = 0;
        kit_spr_hide(ENEMY0 + i);
    }
    for (uint8_t i = l; i < LIFTS; i++)
        kit_spr_hide(LIFT0 + i);
    kit_pf_nplat = l;
}

/* Into room r (Pip already where it comes in). */
static void enter(uint8_t r)
{
    uint16_t t0 = kit_frames;
    if (!kit_room_load(r))
        return;
    place_sparks();
    place_things();
    kit_border = kit_room_border;
    kit_room_show();
    last_change = (uint8_t)(kit_frames - t0);
    room_changes++;
    room_in = r;
    in_x = pip.x;
    in_y = pip.y;
    pip.ride = 0;
    hud(3);
}

/* Leaving by an edge: the room that way, Pip at the other side of it
 * (as the studio's reachability check does it: the body's centre). */
static void edges(void)
{
    int16_t cx = pip.x + 4, cy = pip.y + 7;
    uint8_t dir;
    if (cx < 0)
        dir = KIT_MAP_LEFT;
    else if (cx >= 256)
        dir = KIT_MAP_RIGHT;
    else if (cy < TOP)
        dir = KIT_MAP_UP;
    else if (cy >= 192)
        dir = KIT_MAP_DOWN;
    else
        return;
    uint8_t to = kit_room_exits[dir];
    if (to == KIT_MAP_NONE) {
        /* A closed way out: a wall. */
        if (dir == KIT_MAP_LEFT) {
            pip.x = -4;
            pip.vx = 0;
        } else if (dir == KIT_MAP_RIGHT) {
            pip.x = 251;
            pip.vx = 0;
        } else if (dir == KIT_MAP_UP) {
            pip.y = TOP - 7;
            pip.vy = 0;
        } else {
            pip.y = 184;
            pip.vy = 0;
        }
        return;
    }
    if (dir == KIT_MAP_LEFT)
        pip.x += 256;
    else if (dir == KIT_MAP_RIGHT)
        pip.x -= 256;
    else if (dir == KIT_MAP_UP)
        pip.y += HEIGHT;
    else
        pip.y -= HEIGHT;
    enter(to);
}

static void put_pip(int16_t x, int16_t y)
{
    pip.x = x;
    pip.y = y;
    pip.vx = 0;
    pip.vy = 0;
    pip.flags = 0;
    pip.coyote = 0;
    pip.ride = 0;
    pip.hit = 0;
    pip.w = 8;
    pip.h = 14;
}

static void new_game(void)
{
    kit_map_init(&map_world); /* (the tile animations from their start) */
    kit_map_clear();
    lives = 3;
    got = 0;
    score[0] = 0;
    dead = 0;
    won = 0;
    game_over = 0;
    tick = 0;
    auto_left = 0;
    auto_bits = 0;
    auto_dir = 0;
    total = kit_machine ? map_world.items : map_world.items48;
    facing = 0;
    /* (all of Pip's body, its sub-pixel parts too, which put_pip leaves:
       a replay starts as its game did) */
    uint8_t *body = (uint8_t *)&pip;
    for (uint8_t i = 0; i < sizeof pip; i++)
        body[i] = 0;
    put_pip(map_world.start_x, map_world.start_y);
    enter(map_world.start_room);
    hud(3);
}

/* The attract mode's player (the front end's pilot: its bits go in
 * through in_force): a way to go, held a while; jumps, and up or down
 * ladders it meets; turns round at walls now and then. */
uint8_t auto_input(void)
{
    if (pip.flags & KIT_PF_WALL && !(tick & 7)) {
        auto_dir ^= KIT_IN_LEFT | KIT_IN_RIGHT;
        auto_left = 0;
    }
    if (!auto_left) {
        uint8_t r = kit_rand(0);
        auto_left = 16 + (r & 63);
        if ((r & 0xE0) == 0xE0 || !auto_dir)
            auto_dir = (r & 0x10) ? KIT_IN_LEFT : KIT_IN_RIGHT;
        auto_bits = auto_dir;
        r = kit_rand(0) & 7;
        if (r < 4)
            auto_bits |= KIT_IN_FIRE;
        if (kit_map_at(pip.x + 4, pip.y + 7) & KIT_MAP_LADDER || kit_map_at(pip.x + 4, pip.y + 14) & KIT_MAP_LADDER) {
            if (r & 4)
                auto_bits = (r & 1) ? KIT_IN_UP : KIT_IN_DOWN;
        }
    }
    auto_left--;
    /* (a climb goes on to the ladder's end) */
    if (pip.flags & KIT_PF_CLIMB && auto_bits & (KIT_IN_UP | KIT_IN_DOWN))
        auto_left++;
    return auto_bits;
}

static uint8_t touches(int16_t x, int16_t y, uint8_t w, uint8_t h)
{
    return pip.x < x + w && pip.x + 8 > x && pip.y < y + h && pip.y + 14 > y;
}

static const uint8_t one[1] = { 1 };

static void take_sparks(void)
{
    for (uint8_t i = 0; i < sp_n; i++) {
        if (sp_bit[i] == 0xFF)
            continue;
        if (!touches(sp_col[i] * 8, sp_row[i] * 8, 8, 8))
            continue;
        kit_map_take(sp_bit[i]);
        sp_bit[i] = 0xFF;
        kit_bg_set_glyph(sp_glyph[i], sp_col[i], sp_row[i]);
        kit_bg_set_attr(sp_attr[i], sp_col[i], sp_row[i]);
        got++;
        kit_bcd_add(score, one, 1);
        hud(1);
        if (got == total) {
            won = 1;
            game_over = 1;
            hud(2);
        }
    }
}

static void move_enemies(uint8_t el)
{
    for (uint8_t i = 0; i < ENEMIES; i++) {
        uint8_t t = en_type[i];
        if (!t)
            continue;
        int16_t *v = t == T_CRAWLER ? &en_x[i] : &en_y[i];
        for (uint8_t k = 0; k < el; k++) {
            if (!(tick & 1) || t == T_BAT)
                *v += en_d[i];
            if (*v <= en_lo[i])
                en_d[i] = 1;
            else if (*v >= en_hi[i])
                en_d[i] = -1;
        }
        uint8_t odd = (*v >> 2) & 1;
        if (t == T_CRAWLER)
            kit_spr_image(ENEMY0 + i, en_d[i] > 0 ? (odd ? gfx_crawler_b : gfx_crawler_a) : (odd ? gfx_crawler_b_l : gfx_crawler_a_l));
        else
            kit_spr_image(ENEMY0 + i, odd ? gfx_bat_b : gfx_bat_a);
        kit_spr_move(ENEMY0 + i, en_x[i], en_y[i]);
        if (!dead && touches(en_x[i], en_y[i] + 2, 8, 6))
            dead = 1;
    }
}

static void show_pip(void)
{
    uint8_t p;
    if (pip.flags & KIT_PF_CLIMB) {
        p = 4;
        facing = (pip.y >> 3) & 1;
    } else if (!(pip.flags & KIT_PF_GROUND)) {
        p = 3;
    } else if (pip.vx) {
        uint8_t s = (pip.x >> 3) & 3;
        p = s == 1 ? 1 : s == 3 ? 2 : 0;
    } else {
        p = 0;
    }
    if (pip.vx > 0)
        facing = 0;
    else if (pip.vx < 0)
        facing = 1;
    p += facing ? 5 : 0;
    if (p != pose) {
        pose = p;
        kit_spr_image(PIP, pip_frames[p]);
    }
    kit_spr_move(PIP, pip.x, pip.y);
}

/* The HUD: row 0 the sparks and lives, row 1 the room's name. Each part
 * is drawn on two frames running (both screens of the 128K's double
 * buffer). */
static void draw_hud(uint8_t part)
{
    if (part & 1) {
        kit_print_u8(got, 7, 0, SPARK_ATTR);
        kit_print_str("/", 10, 0, HUD_ATTR, 0, 0);
        kit_print_u8(total, 11, 0, HUD_ATTR);
        kit_print_glyph('0' + lives, 30, 0, HUD_ATTR);
    }
    if (part & 2) {
        kit_clear_rect(0, 1, 32, 1);
        const char *name = (const char *)map_world_names[kit_room_cur];
        kit_print_str(name, 1, 1, KIT_BRIGHT | KIT_INK_CYAN, 0, 0);
        if (autoplay)
            kit_print_str("PRESS A KEY", 20, 1, KIT_INK_YELLOW, 0, 0);
        if (dead && !lives)
            kit_print_str("GAME OVER  ", 20, 1, KIT_BRIGHT | KIT_INK_RED, 0, 0);
        if (won)
            kit_print_str("ALL SPARKS!", 20, 1, KIT_BRIGHT | KIT_INK_YELLOW, 0, 0);
    }
}

static void lose_life(void)
{
    kit_border = KIT_INK_RED;
    if (lives)
        lives--;
    hud(3);
    if (!lives) {
        game_over = 1;
        return;
    }
    put_pip(in_x, in_y);
    dead = 0;
    kit_border = kit_room_border;
}

/* A game's screen: the HUD's labels on both screens, the sprites. */
static void setup(void)
{
    kit_spr_clear();
    kit_cls(0);
    kit_print_str("SPARKS", 0, 0, HUD_ATTR, 0, 0);
    kit_print_str("LIVES", 24, 0, HUD_ATTR, 0, 0);
    kit_copy_screen();
    kit_spr_image(PIP, gfx_pip_stand);
    kit_spr_ink(PIP, KIT_BRIGHT | KIT_INK_WHITE);
    pose = 0;
}

/* Everything before the first page (and the start-up of the Kit's unit
   tests on Rooms: games/kit/tests/tile_maps.toml). */
void rooms_init(void)
{
    kit_init();
    kit_sav_init();
    kit_mirror();
    kit_input_init();
    kit_bg_init();
    kit_srand(0x2B7D);
    kit_bk_table(BK_RES);
    kit_map_init(&map_world);
    kit_pf_init(&map_world_phys);
    setup();
    kit_db_enable(1);
    kit_fr_init(1);
    kit_spr_view(0, 32, TOP, 192);
    kit_hs_init(rooms_best);
}

/* The front end calls these. A new game: mode 1 the attract mode's (the
   autopilot plays, always from the same seed), 0 a player's. */
void start(uint8_t mode)
{
    autoplay = mode;
    if (mode)
        kit_srand(0x2B7D);
    setup();
    new_game();
}

/* The title page's top: the name, Pip and a spark. */
void title(void)
{
    kit_print_str("R  O  O  M  S", 9, 2, KIT_BRIGHT | KIT_INK_CYAN, 0, 0);
    kit_print_str("PIP LOOKS FOR THE SPARKS", 4, 5, KIT_INK_WHITE, 0, 0);
    kit_print_str("THAT WENT OUT", 9, 6, KIT_INK_WHITE, 0, 0);
}

/* One update of the game (A: the frames since the last). */
void frame(uint8_t el)
{
    kit_fr_begin();
    kit_spr_frame();
    if (hud_left) {
        draw_hud(hud_parts);
        if (!--hud_left)
            hud_parts = 0;
    }
    kit_db_end();
    if (game_over)
        return; /* (the front end goes on a while: GAME OVER shown) */
    uint8_t in = kit_in_now;
    for (uint8_t k = 0; k < el; k++) {
        kit_pf_plats_move();
        kit_pf_step(&pip, in);
    }
    for (uint8_t i = 0; i < kit_pf_nplat; i++)
        kit_spr_move(LIFT0 + i, kit_pf_plats[i].x, kit_pf_plats[i].y);
    if (pip.hit & KIT_MAP_HAZARD)
        dead = 1;
    take_sparks();
    move_enemies(el);
    show_pip();
    kit_map_anim(el);
    tick += el;
    if (dead) {
        lose_life();
        return;
    }
    edges();
}

static const char ticker[] = "ROOMS  -  FIND EVERY SPARK IN THE OLD OBSERVATORY.  O P WALK, Q A CLIMB, SPACE JUMPS, H PAUSES.  "
                             "OR CHOOSE A JOYSTICK OR MOUSE IN CONTROLS.        ";

/* The front end's record (games/kit/front.asm). */
static const kit_fe_game rooms_game = {
    start, frame, auto_input, title, &game_over, score, (uint8_t *)REC_BUF, REC_SIZE, ticker, "ROOMS",
    KIT_BRIGHT | KIT_INK_YELLOW, KIT_BRIGHT | KIT_PAPER_YELLOW, 150
};

int main(void)
{
    rooms_init();
    kit_fe_run(&rooms_game);
}
