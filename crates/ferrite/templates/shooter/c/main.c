/* An arcade shooter on the Ferrite Game Kit (Kit 3), built the way Swarm
   is (games/swarm): the game logic is C; the Kit draws (Sprites 2:
   clipped, animated sprites, XOR shots, particles), flies the bugs along
   their paths (actor), finds the hits (collide) and keeps the 50 fps pace
   (frame). Keys: O P move, SPACE fires (or a joystick).
   The graphics are gfx/shooter.anim (Tools > Graphics studio). */
#include <stdint.h>
#include "kit.h"
#include "asm.h"

#define SHIP 0          /* sprite slot 0; the bugs (actors) use slots 1-KIT_ACT_MAX */
#define SHOT 0          /* XOR object 0: the ship's shot */
#define BOMB0 1         /* XOR objects 1-2: the bugs' bombs */
#define BOMBS 2
#define T_BUG 1         /* the actors' type */
#define EV_BOMB 16      /* a path event: drop a bomb */
#define T_STAR 136      /* the star tiles */

uint8_t lives;
uint8_t game_over;
uint16_t ticks;         /* main loop iterations (the tests read it) */
uint8_t autoplay = 1;   /* until a key is pressed, the ship plays itself */
static uint8_t score[3];        /* BCD, 6 digits */
static uint8_t hud_dirty;       /* parts of the status line still to draw */
static uint8_t flying;          /* bugs in the air */
static uint8_t wave_no;
static uint8_t hurt;            /* frames the ship is safe after a hit */
static int16_t ship_x = 128;
static uint8_t shot_x, shot_y;  /* shot_y 0: no shot */
static uint8_t bomb_x[BOMBS], bomb_y[BOMBS];

/* Sound effects: frames, period, sweep, volume and flags. */
static const kit_sfx_step sfx_shot[] = { { 4, 20, 8, 12 * KIT_SFX_VOL }, { KIT_SFX_END } };
static const kit_sfx_step sfx_boom[] = { { 10, 200, -12, 15 * KIT_SFX_VOL | KIT_SFX_NOISE }, { KIT_SFX_END } };
static const kit_sfx_step sfx_hurt[] = { { 30, 250, -4, 15 * KIT_SFX_VOL | KIT_SFX_NOISE }, { KIT_SFX_END } };

/* Paths (the actor module's steps: command, a, b, frames). Velocities
   are in 1/16 pixel a frame; a turn turns the velocity a little each
   frame. */
static kit_path_step swoop_left[] = {
    { KIT_PATH_VEL, 40, 24, 24 },       /* in from the top left */
    { KIT_PATH_TURN, 10, 0, 40 },       /* a curve */
    { KIT_PATH_EVENT, EV_BOMB, 0, 0 },
    { KIT_PATH_TURN, -10, 0, 40 },
    { KIT_PATH_EVENT, EV_BOMB, 0, 0 },
    { KIT_PATH_VEL, -8, 40, 120 },      /* down and away */
    { KIT_PATH_END, 0, 0, 0 },
};
static kit_path_step swoop_right[] = {
    { KIT_PATH_VEL, -40, 24, 24 },
    { KIT_PATH_TURN, -10, 0, 40 },
    { KIT_PATH_EVENT, EV_BOMB, 0, 0 },
    { KIT_PATH_TURN, 10, 0, 40 },
    { KIT_PATH_EVENT, EV_BOMB, 0, 0 },
    { KIT_PATH_VEL, 8, 40, 120 },
    { KIT_PATH_END, 0, 0, 0 },
};

/* A wave: a bug every 20 frames, from the left and the right in turn
   (frames to wait, type, path, x, y). */
#define W(p, x) { 20, T_BUG, p, x, 12 }
static kit_wave_step wave[] = {
    W(swoop_left, 24), W(swoop_right, 232), W(swoop_left, 24), W(swoop_right, 232),
    W(swoop_left, 24), W(swoop_right, 232), W(swoop_left, 24), W(swoop_right, 232),
    { KIT_WAVE_END, 0, 0, 0, 0 },
};

/* The status line, one part a frame, on each screen. */
static void draw_hud(uint8_t part)
{
    if (part == 0)
        kit_print_bcd(score, 3, 6, 0, KIT_BRIGHT | KIT_INK_WHITE);
    else
        kit_print_u8(lives, 29, 0, KIT_BRIGHT | KIT_INK_CYAN);
}

static void hud_changed(void)
{
    hud_dirty = 2 + 2 * kit_machine;    /* 2 parts, twice on the 128K */
}

/* Points in tens, up to 9 (as packed BCD, the last digit always 0). */
static void add_score(uint8_t tens)
{
    uint8_t v[3] = { 0, 0, 0 };
    v[2] = tens << 4;
    kit_bcd_add(score + 2, v + 2, 3);
    hud_changed();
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

/* What happens to the bugs (the Kit calls this for each event). */
static void on_actor(kit_actor *a)
{
    uint8_t n = a - kit_act;
    switch (a->event) {
    case KIT_ACT_EV_SPAWN:              /* a new bug from the wave */
        flying++;
        kit_anim_play(n + 1, gfx_bug_flap);
        kit_spr_ink(n + 1, (n & 1 ? KIT_INK_GREEN : KIT_INK_MAGENTA) | KIT_BRIGHT);
        break;
    case KIT_ACT_EV_END:                /* flew off the bottom */
        flying--;
        kit_act_kill(n);
        break;
    case EV_BOMB:
        drop_bomb(a->x, a->y + 6);
        break;
    }
}

/* Something was hit at x, y: a burst of particles and a bang. */
static void burst(int16_t x, int16_t y)
{
    if (x >= 0 && x < 256 && y >= 8 && y < 192)
        kit_pt_burst(x, y, 4);
    kit_sfx_play(sfx_boom, 2);
}

/* The shot: up 6 pixels a frame; a bug it touches is gone. */
static void move_shot(uint8_t el)
{
    if (!shot_y)
        return;
    uint8_t d = (el << 2) + (el << 1);
    if (shot_y < 10 + d) {
        shot_y = 0;
        kit_spr_hide_xor(SHOT);
        return;
    }
    shot_y -= d;
    uint8_t slot = flying ? kit_col_find(shot_x + 3, shot_y) : 0xFF;
    if (slot != 0xFF) {
        kit_actor *a = &kit_act[slot - 1];
        burst(a->x, a->y);
        kit_act_kill(slot - 1);
        flying--;
        add_score(1);
        shot_y = 0;
        kit_spr_hide_xor(SHOT);
        return;
    }
    kit_spr_move_xor(SHOT, shot_x, shot_y);
}

static void ship_hit(void)
{
    if (hurt)
        return;
    burst(ship_x, 180);
    kit_sfx_play(sfx_hurt, 3);
    hurt = 120;
    if (lives)
        lives--;
    hud_changed();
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
        if (kit_col_point(SHIP, bomb_x[b] + 3, bomb_y[b] + 2)) {
            bomb_y[b] = 0;
            kit_spr_hide_xor(BOMB0 + b);
            ship_hit();
            continue;
        }
        kit_spr_move_xor(BOMB0 + b, bomb_x[b], bomb_y[b]);
    }
}

/* The attract mode: follow the first bug and fire every 16 frames. */
static uint8_t auto_keys(void)
{
    int16_t want = 128;
    for (uint8_t n = 0; n < KIT_ACT_MAX; n++) {
        if (kit_act[n].type == T_BUG) {
            want = kit_act[n].x;
            break;
        }
    }
    uint8_t k = 0;
    if (want < ship_x - 4)
        k |= KIT_IN_LEFT;
    if (want > ship_x + 4)
        k |= KIT_IN_RIGHT;
    if ((ticks & 15) == 0)
        k |= KIT_IN_FIRE;
    return k;
}

static void move_ship(uint8_t el)
{
    uint8_t k = kit_read_input();
    uint8_t fire = kit_in_new & KIT_IN_FIRE;
    if (k)
        autoplay = 0;
    if (autoplay) {
        k = auto_keys();
        fire = k & KIT_IN_FIRE;
    }
    uint8_t d = el << 1;
    if ((k & KIT_IN_RIGHT) && ship_x < 246)
        ship_x += d;
    if ((k & KIT_IN_LEFT) && ship_x > 10)
        ship_x -= d;
    if (fire && !shot_y) {
        shot_x = ship_x - 4;
        shot_y = 168;
        kit_spr_move_xor(SHOT, shot_x, shot_y);
        kit_sfx_play(sfx_shot, 0);
    }
    kit_spr_move(SHIP, ship_x, 180);
    kit_act_target_x = ship_x;          /* (paths can aim at the ship) */
    kit_act_target_y = 180;
    if (hurt) {
        hurt = hurt > el ? hurt - el : 0;
        kit_spr_ink(SHIP, (hurt & 4) ? KIT_INK_RED | KIT_BRIGHT : KIT_INK_WHITE | KIT_BRIGHT);
    }
    if (!hurt && flying && kit_col_scan(SHIP, 1, KIT_ACT_MAX) != 0xFF)
        ship_hit();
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
    game_over = 0;
    hurt = 0;
    wave_no = 0;
    ship_x = 128;
    shot_y = 0;
    kit_spr_hide_xor(SHOT);
    for (uint8_t b = 0; b < BOMBS; b++) {
        bomb_y[b] = 0;
        kit_spr_hide_xor(BOMB0 + b);
    }
    for (uint8_t n = 0; n < KIT_ACT_MAX; n++)
        if (kit_act[n].type)
            kit_act_kill(n);
    flying = 0;
    kit_act_wave(wave);
    hud_changed();
}

/* Everything before the first game: the Kit, the screen, the sprites,
   the actors' handler. */
void game_init(void)
{
    kit_init();
    kit_mirror();
    kit_input_init();
    kit_snd_init();
    kit_bg_init();
    kit_spr_clear();
    kit_srand(0x3A7C);
    draw_stars();
    kit_cls(0);
    kit_bg_draw_rows(0, 24);
    /* SCORE 000000 ... SHIPS 3: labels at columns 0 and 23 */
    kit_print_str("SCORE\x01\x17\x00SHIPS", 0, 0, KIT_INK_WHITE, 0, 0);
    kit_copy_screen();
    kit_db_enable(1);                   /* double buffering on the 128K */
    kit_fr_init(1);                     /* 50 frames a second */
    kit_spr_view(0, 32, 8, 192);
    kit_spr_image_xor(SHOT, gfx_shot);
    for (uint8_t b = 0; b < BOMBS; b++)
        kit_spr_image_xor(BOMB0 + b, gfx_bomb);
    kit_spr_image(SHIP, gfx_ship);
    kit_spr_ink(SHIP, KIT_BRIGHT | KIT_INK_WHITE);
    kit_col_range(1, KIT_ACT_MAX);
    kit_act_init(on_actor);
}

int main(void)
{
    game_init();
    new_game();
    for (;;) {
        uint8_t el = kit_fr_update(3);  /* frames since the last loop (1 when on time) */
        kit_fr_begin();
        kit_spr_frame();                /* draw the sprites */
        if (hud_dirty) {
            hud_dirty--;
            draw_hud(hud_dirty & 1);
        }
        kit_db_end();
        if (flying)
            kit_col_update();           /* the hitboxes as drawn */
        move_ship(el);
        move_shot(el);
        move_bombs(el);
        kit_act_update(el);             /* the bugs fly */
        kit_anim_tick(el);
        kit_pt_tick(el);
        if (!flying && !kit_act_wave_at) {
            wave_no++;
            kit_act_wave(wave);
        }
        if (game_over && (autoplay || (kit_in_new & KIT_IN_FIRE)))
            new_game();
        ticks++;
    }
}
