/* Cogwhistle: Kit's demo, an isometric game on the Ferrite Game Kit's
   isometric rooms (iso.asm, iso_) for the 48K and the 128K.

   The tower clock has stopped: four cogs of its going train were lost in
   the storerooms under the belfry. Cogwhistle, the clock's little brass
   porter, goes down to find them. Crates can be pushed, and climbed:
   two of the cogs lie on stacks too high to jump onto from the floor.
   The dust mites that patrol the rooms rust a porter's joints: touch one
   and you start the room again (three winds of the key in all).

   The rooms are drawn by iso.asm (depth sorted, masked, by dirty
   rectangles: nothing flickers); this file is the game: input, the
   porter's walking and jumping, the mites' patrols, the doors between
   the four rooms, the cogs, the status lines. An update every 4 frames
   (12.5 fps). Controls: Q A O P walk along the room's axes, SPACE jumps
   (Kit input: keyboard, Kempston, Sinclair, cursor, redefinable). Kit
   5's front end runs it all (cw_game in data.asm: start, frame, pilot,
   title): the title page and menu, hi-scores, the attract mode.

   The rooms, block types and figures: gfx/cogwhistle.zxa, exported to
   gen/iso.asm (cw_rooms, cw_kinds, cw_titles). Design: README.md. */
#include <stdint.h>
#include "kit.h"
#include "asm.h"

#define RATE 4                  /* frames an update: 12.5 fps */
#define NROOMS 4
#define NONE 255

/* Kinds: the types' order in cogwhistle.zxa (the blocks first). */
#define K_STONE 0
#define K_CRATE 1
#define K_HERO 2
#define K_HERO2 3
#define K_MITE 4                /* m: patrols along x */
#define K_MITE2 5               /* n: patrols along y */
#define K_COG 6
#define K_COG2 7

#define HERO 0                  /* slot */
#define HERO_W 8
#define ROOM_UNITS 96
#define CELL 12
#define SPEED 2                 /* units an update */
#define JUMP 5                  /* the jump's first rise: 5+4+3+2+1 = 15 units */

#define HUD_ATTR (KIT_BRIGHT | KIT_INK_WHITE)
#define COG_ATTR (KIT_BRIGHT | KIT_INK_YELLOW)

/* The rooms: 0 the landing, 1 the lamp store (beyond the landing's
   right front), 2 the crate yard (beyond its left front), 3 the clock
   cellar (beyond both). Walking off a front edge (+x, +y) at the next
   room's doorway goes there; walking into a doorway in a back wall goes
   back. */
static const uint8_t exit_px[NROOMS] = {1, NONE, 3, NONE};
static const uint8_t exit_py[NROOMS] = {2, 3, NONE, NONE};
static const uint8_t exit_mx[NROOMS] = {NONE, 0, NONE, 2};
static const uint8_t exit_my[NROOMS] = {NONE, NONE, 0, 1};

static uint8_t room;
static uint8_t cogs_taken;      /* bit r: room r's cog */
static uint8_t ncogs;
static uint8_t lives;
uint8_t game_over;              /* the front end's: not 0 when the game is over */
static uint8_t won;
uint8_t score[1];               /* BCD: cogs found, then the keys left if the clock strikes */
uint8_t soak;                   /* tests: the pilot drives a player's game, game after game */
static uint8_t autoplay;        /* the attract mode's game: the pilot's */
static uint8_t pilot_dir, pilot_left;
static int8_t vz;
static uint8_t grounded;
static uint8_t step;            /* the porter's walk frame */
static uint8_t tick;
static uint8_t entry_x, entry_y; /* where the porter came in */
static uint8_t cog_slot;
static uint8_t nslots;          /* slots in use (the porter and the room's objects) */
static int8_t vel[16];          /* a mite's patrol speed (its axis by kind) */
uint16_t cw_games;              /* (for tests: games started, rooms entered, deaths) */
uint16_t cw_rooms_entered;
uint8_t cw_room;                /* (for tests: the room shown) */
uint8_t cw_start_room;          /* (for tests: the room a game starts in; 0) */
uint16_t cw_deaths;
uint16_t cw_pushes;

static const uint8_t *kind_rec(uint8_t k)
{
    return &cw_kinds[(uint8_t)(k * 10)];
}

static const void *kind_gfx(uint8_t k)
{
    const uint8_t *r = kind_rec(k);
    return (const void *)(r[8] | (uint16_t)r[9] << 8);
}

static const uint8_t *room_rec(uint8_t r)
{
    return (const uint8_t *)cw_rooms[(uint8_t)(r * 2)];
}

static const char *title_of(uint8_t r)
{
    const char *t = cw_titles;
    while (r) {
        while (*t)
            t++;
        t++;
        r--;
    }
    return t;
}

static void print_status(void)
{
    kit_print_str("COGS", 21, 0, HUD_ATTR, 0, 0);
    kit_print_u8(ncogs, 26, 0, COG_ATTR);
    kit_print_str("/4", 28, 0, HUD_ATTR, 0, 0);
    kit_print_str("KEY", 1, 23, HUD_ATTR, 0, 0);
    kit_print_glyph('0' + lives, 5, 23, COG_ATTR);
}

/* The room's name on line 22, centred. */
static void print_title(void)
{
    const char *t = title_of(room);
    uint8_t n = 0;
    while (t[n])
        n++;
    kit_print_str("                                ", 0, 22, 0, 0, 0);
    kit_print_str(t, (32 - n) / 2, 22, (uint8_t)(room_rec(room)[0] | KIT_BRIGHT), 0, 0);
}

/* Room `room` from its data, the porter at (entry_x, entry_y). */
static void enter_room(void)
{
    kit_iso_init();
    kit_iso_room((const kit_iso_room_data *)room_rec(room));
    kit_iso_new(HERO, kind_rec(K_HERO));
    kit_iso_object *h = kit_iso_obj(HERO);
    h->flags = KIT_ISO_SHOWN | KIT_ISO_SOLID | KIT_ISO_PUSHER;
    kit_iso_mark(HERO);
    h->x = entry_x;
    h->y = entry_y;
    h->z = 0;
    const uint8_t *o = (const uint8_t *)cw_rooms[(uint8_t)(room * 2 + 1)];
    uint8_t n = *o++;
    uint8_t s = 1;
    cog_slot = NONE;
    for (uint8_t i = 0; i < n; i++, o += 4) {
        uint8_t k = o[0];
        if (k == K_COG && (cogs_taken & (1 << room)))
            continue;
        kit_iso_new(s, kind_rec(k));
        kit_iso_object *b = kit_iso_obj(s);
        b->x = o[1];
        b->y = o[2];
        b->z = o[3];
        vel[s] = 0;
        if (k == K_CRATE)
            b->flags = KIT_ISO_SHOWN | KIT_ISO_SOLID | KIT_ISO_PUSH | KIT_ISO_MOVED;
        else if (k == K_MITE || k == K_MITE2) {
            b->flags = KIT_ISO_SHOWN | KIT_ISO_SOLID | KIT_ISO_MOVED;
            vel[s] = (s & 1) ? 1 : -1;
        } else if (k == K_COG)
            cog_slot = s;
        s++;
    }
    nslots = s;
    vz = 0;
    grounded = 1;
    kit_iso_frame();
    print_title();
    cw_room = room;
    kit_fr_init(RATE);          /* (the room took a while: the clock restarts) */
}

/* Through the doorway of the wall the porter pushed against? (r: the
   move's result; dx, dy: the move.) */
static void doors(uint8_t r, int8_t dx, int8_t dy)
{
    kit_iso_object *h = kit_iso_obj(HERO);
    uint8_t cy = (uint8_t)(h->y + HERO_W / 2) / CELL;
    uint8_t cx = (uint8_t)(h->x + HERO_W / 2) / CELL;
    uint8_t to = NONE;
    if (r & KIT_ISO_EDGE_X) {
        if (dx > 0 && exit_px[room] != NONE && (room_rec(exit_px[room])[10] >> cy) & 1) {
            to = exit_px[room];
            entry_x = 1;
            entry_y = cy * CELL + 2;
        } else if (dx < 0 && exit_mx[room] != NONE && (room_rec(room)[10] >> cy) & 1) {
            to = exit_mx[room];
            entry_x = ROOM_UNITS - HERO_W - 1;
            entry_y = cy * CELL + 2;
        }
    }
    if (to == NONE && (r & KIT_ISO_EDGE_Y)) {
        if (dy > 0 && exit_py[room] != NONE && (room_rec(exit_py[room])[9] >> cx) & 1) {
            to = exit_py[room];
            entry_y = 1;
            entry_x = cx * CELL + 2;
        } else if (dy < 0 && exit_my[room] != NONE && (room_rec(room)[9] >> cx) & 1) {
            to = exit_my[room];
            entry_y = ROOM_UNITS - HERO_W - 1;
            entry_x = cx * CELL + 2;
        }
    }
    if (to != NONE) {
        cw_rooms_entered++;
        room = to;
        enter_room();
    }
}

static void lose_key(void)
{
    cw_deaths++;
    kit_border = 2;
    lives--;
    print_status();
    if (!lives) {
        game_over = 1;
        kit_print_str("   THE PORTER RUSTS AWAY  ", 3, 22, KIT_BRIGHT | KIT_INK_RED, 0, 0);
        return;
    }
    enter_room();
    kit_border = 0;
}

/* The porter: walk (pushing crates), jump and fall, touch. */
static void porter(uint8_t in)
{
    int8_t dx = 0, dy = 0;
    if (in & KIT_IN_RIGHT)
        dx = SPEED;
    else if (in & KIT_IN_LEFT)
        dx = -SPEED;
    if (in & KIT_IN_DOWN)
        dy = SPEED;
    else if (in & KIT_IN_UP)
        dy = -SPEED;
    if (dx | dy) {
        uint8_t r = kit_iso_move(HERO, dx, dy);
        if (r & KIT_ISO_PUSHED)
            cw_pushes++;
        if (r & (KIT_ISO_EDGE_X | KIT_ISO_EDGE_Y)) {
            uint8_t was = room;
            doors(r, dx, dy);
            if (room != was)
                return;
        }
        if (!(tick & 1)) {
            step ^= 1;
            kit_iso_gfx(HERO, kind_gfx(step ? K_HERO2 : K_HERO));
        }
    }
    if ((in & KIT_IN_FIRE) && grounded)
        vz = JUMP;
    if (vz > 0) {
        if (kit_iso_fall(HERO, vz))
            vz = 0;             /* (a head against a block) */
        else
            vz--;
        grounded = 0;
    } else if (kit_iso_fall(HERO, vz - 2)) {
        grounded = 1;
        vz = 0;
    } else {
        grounded = 0;
        if (vz > -5)
            vz--;
    }
    /* what it touches: a mite rusts it, a cog is taken */
    uint8_t o = kit_iso_touch(HERO, 1);
    while (o != KIT_ISO_NONE) {
        uint8_t k = kit_iso_objs[o].kind;
        if ((k == K_MITE || k == K_MITE2) && o < nslots) {
            lose_key();
            return;
        }
        if ((k == K_COG || k == K_COG2) && o == cog_slot) {
            kit_iso_hide(o);
            cog_slot = NONE;
            cogs_taken |= 1 << room;
            ncogs++;
            score[0] = ncogs << 4;
            kit_border = 6;
            print_status();
            if (ncogs == 4) {
                won = 1;
                score[0] |= lives;
                game_over = 1;
                kit_print_str(" THE CLOCK STRIKES AGAIN! ", 3, 22, KIT_BRIGHT | KIT_INK_YELLOW, 0, 0);
            }
        }
        o = kit_iso_touch(HERO, o + 1);
    }
}

/* The mites patrol, turning at whatever stops them; the cog turns. */
static void others(void)
{
    for (uint8_t s = 1; s < nslots; s++) {
        int8_t v = vel[s];
        if (!v)
            continue;
        kit_iso_object *b = &kit_iso_objs[s];
        uint8_t along_x = b->kind == K_MITE;
        uint8_t r = along_x ? kit_iso_move(s, v, 0) : kit_iso_move(s, 0, v);
        if (r & (KIT_ISO_BLOCK_X | KIT_ISO_BLOCK_Y | KIT_ISO_EDGE_X | KIT_ISO_EDGE_Y))
            vel[s] = -v;
        kit_iso_gfx(s, (tick & 2) ? kind_gfx(K_MITE2) : kind_gfx(K_MITE));
        /* (the gfx swap keeps the kind: the record's kind byte is the patrol's axis) */
    }
    if (cog_slot != NONE && !(tick & 3))
        kit_iso_gfx(cog_slot, kind_gfx((tick & 4) ? K_COG2 : K_COG));
}

static void new_game(void)
{
    cw_games++;
    kit_cls(0);
    kit_print_str("COGWHISTLE", 1, 0, KIT_BRIGHT | KIT_INK_YELLOW, 0, 0);
    room = cw_start_room & 3;
    cogs_taken = 0;
    ncogs = 0;
    lives = 3;
    game_over = 0;
    won = 0;
    score[0] = 0;
    tick = 0;
    step = 0;
    pilot_dir = 0;
    pilot_left = 0;
    entry_x = room ? 8 : 44;
    entry_y = entry_x;
    print_status();
    enter_room();
}

/* The autopilot (the attract mode, soaks): walks a while one way,
   then another, now and then a jump; pushes what it meets. */
uint8_t pilot(void)
{
    static const uint8_t dirs[8] = {KIT_IN_RIGHT, KIT_IN_DOWN, KIT_IN_LEFT, KIT_IN_UP,
                                    KIT_IN_RIGHT | KIT_IN_DOWN, KIT_IN_UP, KIT_IN_DOWN, KIT_IN_RIGHT};
    if (!pilot_left) {
        pilot_dir = (pilot_dir + 3 + (tick & 1)) & 7;
        pilot_left = 12 + (tick & 15);
    }
    pilot_left--;
    uint8_t k = dirs[pilot_dir];
    if ((tick & 31) == 7)
        k |= KIT_IN_FIRE;
    return k;
}

/* The front end calls these (cw_game in data.asm). A new game: mode 1
   the attract mode's (the pilot plays), 0 a player's. */
void start(uint8_t mode)
{
    autoplay = mode;
    new_game();
}

/* The title page's top (rows 0-8). */
void title(void)
{
    kit_print_str("C O G W H I S T L E", 6, 1, KIT_BRIGHT | KIT_INK_YELLOW, 0, 0);
    kit_print_str("THE TOWER CLOCK HAS STOPPED.", 2, 3, KIT_INK_WHITE, 0, 0);
    kit_print_str("FIND ITS FOUR LOST COGS.", 4, 5, KIT_BRIGHT | KIT_INK_CYAN, 0, 0);
    kit_print_str("PUSH CRATES, MIND THE MITES.", 2, 7, KIT_INK_WHITE, 0, 0);
}

/* One update: el frames have passed (the game moves a step each
   update: it runs at its rate, 12.5 fps, and the front end's replay
   gives the same updates). The controls: kit_in_now (the player's, the
   replay's or the pilot's). */
void frame(uint8_t el)
{
    (void)el;
    if (game_over) {
        if (soak)
            new_game();         /* (a soak plays on) */
        return;
    }
    uint8_t in = soak ? pilot() : kit_in_now;
    tick++;
    if (!(tick & 7))
        kit_border = 0;
    others();
    porter(in);
    kit_iso_frame();
}

/* Everything before the front end (and the start-up of the Kit's unit
   tests on Cogwhistle: games/kit/tests/isometric.toml). */
void cw_init(void)
{
    kit_init();
    kit_sav_init();
    kit_input_init();
    kit_iso_init();
}

int main(void)
{
    cw_init();
    kit_fr_init(RATE);
    kit_hs_init(cw_best);
    kit_fe_run(&cw_game);
}
