/* Tideway: the island post by road, on the Ferrite Game Kit (Kit 10).
   Drive the post van round the islands of Skerry Post's world, across
   the causeways between them, before the tide closes them: the water
   rises all the time and narrows the low roads from their edges; each
   post box reached (the island's delivery) holds it back a little. The
   game logic is C; the Kit walks and draws the road (road.asm), the
   scaled objects (scale.asm) and runs the front end (Kit 5). Design:
   README.md. */
#include <stdint.h>
#include "kit.h"
#include "asm.h"

#define RATE 5          /* frames an update on the 128K: 10 fps (see README.md) */
#define RATE48 6        /* and on the 48K (the shadow and its copy): 8.3 fps */
#define SKY (KIT_BRIGHT | KIT_PAPER_CYAN | KIT_INK_BLUE)
#define GROUND (KIT_BRIGHT | KIT_PAPER_YELLOW | KIT_INK_BLUE)
#define HUD (KIT_PAPER_BLUE | KIT_INK_WHITE | KIT_BRIGHT)
#define HUD_HI (KIT_PAPER_BLUE | KIT_INK_YELLOW | KIT_BRIGHT)
#define TOP_SKY (KIT_PAPER_CYAN | KIT_INK_WHITE | KIT_BRIGHT)

#define SPD_MAX 16384   /* 1/65536 slot a frame: 64/256 slot, 180 km/h */
#define AHEAD 410       /* the van is 1.6 slots ahead of the camera */
#define NCARS 5
#define RIVALS 2        /* cars 0-1 the rival couriers, 2-4 carts */
#define WATER0 (-100)
#define MSG_TIME 40
#define FAR 16          /* the road's boundaries drawn (72 m): the detail ladder */
#define FS_COMMIT 28    /* the fork: the other road's offset (units of 4) where they part */

uint8_t game_over;
uint8_t score[3];
uint8_t autoplay;
uint8_t soak;           /* tests: the pilot drives the player's games */
uint8_t lives;
uint8_t isle;           /* the island the post goes to next */
uint16_t ticks;
uint16_t games;
uint16_t total_boxes;
uint16_t total_bumps;
uint16_t spd;           /* the van's speed: 1/65536 slot a frame */
int16_t px;             /* its place across the road (units) */
uint8_t wet_t;          /* updates in deep water */
uint8_t tide_rate;      /* the tide's rise: 1/256 unit a frame */
uint16_t tide_acc;
uint16_t dist;          /* 1/256 slots towards the next point */
uint16_t box_slot;      /* the slot of the last post box taken */
uint8_t drawn;
static uint8_t calm;   /* updates in time since the ladder moved */
static uint8_t parted;  /* past the fork's choice */
static uint8_t dirty;    /* the panel's score, vans, island and tide: screens to draw */
static uint8_t msg_dirty; /* and the message's (row 3) */
static const char *msg;
static uint8_t msg_t;
static const char blank[] = "                                ";

/* the other cars: their place on the course (slot, fraction), across
   the road (units), speed (1/256 slot a frame) */
uint16_t c_slot[NCARS];
uint8_t c_frac[NCARS];
int8_t c_x[NCARS];
uint8_t c_spd[NCARS];
int16_t c_rel[NCARS];   /* 1/256 slots ahead of the camera */
static uint8_t c_was[NCARS];    /* ahead of the van last update */
static kit_road_obj c_rec[NCARS];
static kit_road_obj me;
static uint8_t order[NCARS];

/* Sound (README.md "Sound"). 128K: tw_isr (cold.asm, on the Kit's ISR
   hook) writes the AY every frame and glides its notes to the targets
   sound() sets once an update: the van's engine on A (the envelope's
   sawtooth, its period the revs of a 5-gear box), the nearest other
   car's on B (its volume the distance, its note doppler shifted), and
   on C the effects (tw_fx, by priority) or the tyres' screech (its
   level from move()). 48K: short beeper blips at the events and a
   chirp every other update while the tyres screech, inside the update
   (a few kT); no engine drone. */

/* The effects for tw_fx: a priority, the frames, the volume (4.4) and
   its fall a frame, C's tone period and its sweep a frame, the noise
   period, the mixer's C bits ($04 no tone, $20 no noise), 1 = the noise
   on B too. */
#define BUMP 0
#define CHIME 10
#define SWAMP 20
static const uint8_t sfx[30] = {
    2, 12, 240, 20, 0x78, 5, 40, 24, 0x00, 0,       /* a thump, falling */
    3, 40, 240, 6, 110, 0, 0, 0, 0x20, 0,           /* the chime: 1 kHz */
    4, 100, 240, 2, 0, 0, 0, 20, 0x04, 1,           /* the splash */
};

static void effect(uint8_t i)
{
    if (kit_machine && !autoplay)
        tw_fx(sfx + i);
}

/* the 48K's blip at an event */
static void beep(uint8_t n, uint8_t c)
{
    if (!kit_machine && !autoplay)
        tw_beep(n, c);
}

/* The engine: the gear for the speed (s = spd >> 6, 0-255), each gear's
   top; the envelope's period is gk[g] / s, so the revs rise through a
   gear to 190 Hz (period 36) and fall at the change (to 95, 117, 130,
   141 Hz); 43 Hz at idle. */
#define EP_IDLE 160
#define GRIP 240        /* the bend's demand the tyres hold: (|curve| + 1.5 steering) x speed^2 */
static const uint8_t gtop[4] = {40, 80, 130, 190};
static const uint16_t gk[5] = {1458, 2917, 4740, 6927, 9297};
static uint8_t scr;     /* the screech's level, 0-15 (move) */
static uint8_t rough;   /* off the road at speed: gravel, not the tyres */

static void sound(void)
{
    uint8_t s, g, i, n;
    int16_t dz, bd, v;
    uint16_t p;
    if (!kit_machine)
        return;
    if (game_over || autoplay) {
        tw_live = 0;
        return;
    }
    s = spd > 16319 ? 255 : (uint8_t)(spd >> 6);
    for (g = 0; g < 4 && s >= gtop[g]; g++)
        ;
    p = EP_IDLE;
    if (s > 9)
        p = gk[g] / s;
    if (p > EP_IDLE)
        p = EP_IDLE;
    tw_te = p << 8;
    tw_eng = 16;
    /* the nearest other car along the road (within 6.5 slots): its
       engine, its volume the distance, its note shifted by the closing
       speed v along the line (the speeds' difference, scaled by where
       it is within 2 slots, so the shift sweeps as it passes):
       f' = f c / (c - v), so the period is p (c - v) / c, with c = 171
       in the speed's units (64 is 180 km/h): about 480 km/h, sound at a
       third of its speed, so the drop is heard */
    n = NCARS;
    bd = 1664;
    for (i = 0; i < NCARS; i++) {
        dz = c_rel[i] - AHEAD;
        if (dz < 0)
            dz = -dz;
        if (dz < bd) {
            bd = dz;
            n = i;
        }
    }
    tw_tv = 0;
    if (n < NCARS) {
        dz = c_rel[n] - AHEAD;
        if (dz > 512)
            dz = 512;
        if (dz < -512)
            dz = -512;
        v = ((int16_t)(spd >> 8) - c_spd[n]) * (dz >> 4) >> 5;
        p = n < RIVALS ? 760 + n * 64 : 1500 + n * 48;
        tw_tb = (p - ((int16_t)(p >> 4) * v * 3 >> 5)) << 4;
        tw_tv = (uint16_t)(13 - (bd >> 7)) << 8;
    }
    /* (the AY's volume is 3 dB a step: the screech's 1-15 as 9-15) */
    tw_ts = scr ? (uint16_t)(8 + ((scr + 1) >> 1)) << 8 : 0;
    tw_sk = rough;
    tw_live = 15;
    tw_new = 1;
}

static void say(const char *m)
{
    msg = m;
    msg_t = MSG_TIME;
    msg_dirty = 2;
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

/* A car (re)placed ahead, out of sight: a rival in the race or a slow
   cart, in a lane. */
static void place_car(uint8_t i, uint8_t far)
{
    c_slot[i] = kit_road_cam.slot + far + (kit_rand() & 15);
    c_frac[i] = 0;
    c_x[i] = (kit_rand() & 1) ? 18 : -18;
    c_spd[i] = i < RIVALS ? 50 + (kit_rand() & 7) : 18 + (kit_rand() & 7);
    c_was[i] = 1;
}

static void labels(void)
{
    uint8_t c;
    for (c = 0; c < 2; c++) {
        kit_print_str(blank, 0, c, HUD, 0, 0);
        kit_print_str(blank, 0, 22 + c, HUD, 0, 0);
    }
    kit_print_str("SCORE\x01\x0D\x00" "VANS\x01\x16\x00" "NEXT", 0, 0, HUD, 0, 0);
    kit_print_str("SPEED\x01\x0A\x16" "KM/H\x01\x00\x17" "TIDE", 0, 22, HUD, 0, 0);
}

/* The screen: the panel's labels and the sky above the view, both
   screens (road_attrs colours the view's rows). */
static void setup(void)
{
    kit_cls(TOP_SKY);
    labels();
    kit_copy_screen();
}

/* The car at the van's place: the slot under it. */
static kit_road_slot *under(void)
{
    uint8_t s = (uint8_t)kit_road_cam.slot + (uint8_t)((kit_road_cam.frac + AHEAD) >> 8);
    return &kit_road_ring[s & 31];
}

static void new_van(void)
{
    spd = 0;
    px = 0;
    wet_t = 0;
}

void start(uint8_t mode)
{
    uint8_t i;
    autoplay = mode;
    kit_srand(0x7D3E);
    setup();
    kit_road_init(course);
    kit_road_patterns(tw_pats);
    kit_road_pano = (void *)tw_pano;
    kit_road_colours[0] = SKY;
    kit_road_colours[1] = GROUND;
    kit_road_cam.eye = 35;
    kit_road_cam.hz = 100;
    kit_road_water = WATER0;
    kit_road_far = FAR;
    lives = 3;
    score[0] = score[1] = score[2] = 0;
    game_over = 0;
    isle = 1;
    ticks = 0;
    tide_rate = 4;
    tide_acc = 0;
    dist = 0;
    box_slot = 0xFFFF;
    new_van();
    for (i = 0; i < NCARS; i++)
        place_car(i, 8 + i * 14);
    say("THE POST IS IN THE VAN: TO HOLM ");
    dirty = 2;
    games++;
}

/* The panel: the speed every update, the rest when it changed. */
static void draw_panel(void)
{
    uint8_t g, c;
    kit_print_u8((uint8_t)(((spd >> 8) * 45) >> 4), 6, 22, HUD_HI);
    if (msg_t && !--msg_t) {
        msg = blank;
        msg_dirty = 2;
    }
    if (dirty) {
        dirty--;
        kit_print_bcd(score, 3, 6, 0, HUD_HI);
        kit_print_u8(lives, 18, 0, HUD_HI);
        kit_print_str((const char *)&isle_names[isle * 6], 27, 0, HUD_HI, 0, 0);
        g = (uint8_t)((kit_road_water - WATER0) >> 3);
        for (c = 0; c < 12; c++)
            kit_print_glyph(c < g ? 128 : 129, 5 + c, 23, c < 8 ? KIT_PAPER_BLUE | KIT_INK_CYAN | KIT_BRIGHT : KIT_PAPER_BLUE | KIT_INK_RED | KIT_BRIGHT);
    }
    /* (the message only when it changed: 32 glyphs) */
    if (msg_dirty) {
        msg_dirty--;
        if (msg)
            kit_print_str(msg, 0, 3, TOP_SKY, 0, 0);
    }
}

/* The other cars, far to near among the roadside objects (road_collect's
   list, far to near). */
static void draw_objects(void)
{
    uint8_t n, i, k, t, oi;
    kit_road_obj *o;
    n = kit_road_collect();
    /* the cars in view, far first */
    k = 0;
    for (i = 0; i < NCARS; i++) {
        if (c_rel[i] > AHEAD - 200 && c_rel[i] < 24 * 256)
            if (kit_road_place(&c_rec[i], (uint16_t)c_rel[i], c_x[i]))
                order[k++] = i;
    }
    for (i = 1; i < k; i++)
        for (t = i; t > 0 && c_rel[order[t]] > c_rel[order[t - 1]]; t--) {
            oi = order[t];
            order[t] = order[t - 1];
            order[t - 1] = oi;
        }
    drawn = 0;
    t = 0;
    o = kit_road_objs;
    for (i = 0; i < n; i++, o++) {
        while (t < k && c_rec[order[t]].j >= o->j) {
            kit_rsp_draw(order[t] < RIVALS ? &o_van : &o_cart, &c_rec[order[t]]);
            t++;
            drawn++;
        }
        kit_rsp_draw(o->kind == 2 ? &o_box : &o_pole, o);
        drawn++;
    }
    while (t < k) {
        kit_rsp_draw(order[t] < RIVALS ? &o_van : &o_cart, &c_rec[order[t]]);
        t++;
        drawn++;
    }
    /* the van */
    kit_rsp_draw(&o_van, &me);
}

/* The attract mode's pilot (and the soak's): flat out, the van kept to
   the middle of the road, or the other side of a car close ahead. */
uint8_t auto_keys(void)
{
    uint8_t i, k = KIT_IN_UP;
    int16_t aim = 0, r;
    kit_road_slot *u = under();
    /* at the fork: the low sands while the tide is low */
    if (u->fork > 0 && u->fork < FS_COMMIT && kit_road_water < WATER0 + 24)
        aim = u->fork * 4;
    for (i = 0; i < NCARS; i++) {
        r = c_rel[i];
        if (r > AHEAD - 64 && r < AHEAD + 1536 && c_x[i] - px < 30 && px - c_x[i] < 30) {
            aim = c_x[i] > 0 ? -24 : 24;
            if (r < AHEAD + 384 && (aim > 0 ? px < 4 : px > -4))
                k = KIT_IN_DOWN;        /* not past it yet: hold back */
        }
    }
    aim -= u->curve * 2;
    if (px < aim - 2)
        k |= KIT_IN_RIGHT;
    else if (px > aim + 2)
        k |= KIT_IN_LEFT;
    if ((u->curve > 3 || u->curve < -3) && spd > 13000)
        k = k & ~KIT_IN_UP;
    return k;
}

static void deliver(void)
{
    total_boxes++;
    effect(CHIME);              /* C, 1 kHz */
    beep(24, 40);
    beep(32, 28);
    add_points(100);
    kit_road_water -= 14;
    if (kit_road_water < WATER0)
        kit_road_water = WATER0;
    if (tide_rate < 12)
        tide_rate++;
    isle = (isle + 1) & 3;
    say(isle == 0 ? "POST DELIVERED: HOME TO NESS    " : isle == 1 ? "POST DELIVERED: ON TO HOLM      " : isle == 2 ? "POST DELIVERED: ON TO SULE      " : "POST DELIVERED: ON TO VARDE     ");
}

static void swamped(void)
{
    lives--;
    effect(SWAMP);
    beep(60, 120);
    say("SWAMPED! THE TIDE TOOK THE VAN  ");
    dirty = 2;
    kit_road_water -= 24;
    new_van();
    if (!lives)
        game_over = 1;
}

/* v * the update's frames (1-3: the front end's FE_CAP) by adding: the
   same bits as the multiply, a fraction of its time. */
static uint8_t m_el;
static uint16_t by_el(uint16_t v)
{
    uint16_t r = 0;
    uint8_t k;
    for (k = m_el; k; k--)
        r += v;
    return r;
}

/* The moves of one update (el frames): the controls, the van, the
   tide, the other cars. */
static void move(uint8_t el)
{
    uint8_t i, in, w, w2;
    int8_t f;
    int16_t wet, d, cf;
    uint16_t dz;
    kit_road_slot *u;
    m_el = el;
    in = soak ? auto_keys() : kit_in_now;
    /* the speed */
    u = under();
    scr = 0;
    if (in & (KIT_IN_UP | KIT_IN_FIRE)) {
        spd += by_el(60 - (spd >> 9));
    } else if (in & KIT_IN_DOWN) {
        if (spd > 4096)
            scr = (spd >> 10) - 3;      /* hard braking: the tyres */
        dz = by_el(200);
        spd = spd > dz ? spd - dz : 0;
    } else {
        dz = by_el(12);
        spd = spd > dz ? spd - dz : 0;
    }
    if (spd > SPD_MAX)
        spd = SPD_MAX;
    /* the road's edge here, narrowed by the water */
    w = u->hw;
    wet = kit_road_water - u->h;
    if (wet > 0)
        w = wet >= w ? 0 : w - (uint8_t)wet;
    d = px < 0 ? -px : px;
    /* the tyres: a hard corner at speed (the bend's demand on the grip:
       its curve, and the steering, by the speed squared); off the road,
       gravel */
    w2 = (uint8_t)(spd >> 8);
    cf = (int16_t)(((u->curve < 0 ? -u->curve : u->curve) * 2 + (in & (KIT_IN_LEFT | KIT_IN_RIGHT) ? 3 : 0)) * ((w2 * w2) >> 6) >> 1) - GRIP;
    if (cf > 0 && (cf >> 3) > scr)
        scr = cf >> 3;
    rough = d > w + 4 && spd > SPD_MAX / 4;
    if (rough && scr < (spd >> 11))
        scr = spd >> 11;
    if (scr > 15)
        scr = 15;
    if (scr > 3 && !(ticks & 1))
        beep(12, 14);           /* the 48K's screech: a chirp (3 kT) */
    if (d > w + 4) {
        /* off the road: sand, or water if it is wet */
        if (wet > 0) {
            if (spd > SPD_MAX / 4)
                spd -= spd >> 3;
        } else if (spd > SPD_MAX / 2) {
            spd -= spd >> 5;
        }
    }
    if (wet > (int16_t)u->hw + 16) {
        if (++wet_t > 8)
            swamped();
    } else {
        wet_t = 0;
    }
    /* steering, and the bend's pull outwards */
    cf = (int16_t)by_el((uint16_t)((int16_t)u->curve * (int16_t)(spd >> 8))) >> 7;
    px -= cf;
    if (in & KIT_IN_LEFT)
        px -= by_el(1 + (spd >> 13));
    if (in & KIT_IN_RIGHT)
        px += by_el(1 + (spd >> 13));
    if (px > 110)
        px = 110;
    if (px < -110)
        px = -110;
    /* the fork: the van is on the other road once nearer to it (its
       offset f under the van, units of 4), until the two part */
    f = u->fork;
    if (f > -FS_COMMIT && f < FS_COMMIT) {
        if (f && (f > 0 ? px > f * 2 : px < f * 2)) {
            kit_road_refork(kit_road_alt ^ 1);
            px -= f * 4;
            kit_road_far = FAR - 6;     /* (the walk again costs ~15 kT) */
        }
        if (!f)
            parted = 0;
    } else if (!parted) {
        parted = 1;
        say(kit_road_alt ? "THE LOW SANDS: BEAT THE TIDE    " : "THE HIGH ROAD: DRY, BUT LONGER  ");
    }
    kit_road_cam.x = (int8_t)px;
    /* on */
    dz = by_el(spd >> 8);
    kit_road_move(dz);
    kit_road_skyx += (uint8_t)(u->curve * (int8_t)(spd >> 12)) >> 2;
    dist += dz;
    if (dist >= 4096) {
        dist -= 4096;
        add_points(1);
    }
    u = under();
    if (u->obj == 2) {
        uint16_t s = kit_road_cam.slot;
        if (s - box_slot > 8) {
            box_slot = s;
            deliver();
        }
    }
    /* the tide */
    tide_acc += by_el(tide_rate);
    while (tide_acc >= 256) {
        tide_acc -= 256;
        kit_road_water++;
        if (((uint8_t)kit_road_water & 7) == 0)
            dirty = 2;
    }
    /* the other cars */
    for (i = 0; i < NCARS; i++) {
        uint16_t f = c_frac[i] + by_el(c_spd[i]);
        c_slot[i] += f >> 8;
        c_frac[i] = (uint8_t)f;
        d = (int16_t)(c_slot[i] - kit_road_cam.slot);
        if (d < -4 || d > 100) {
            place_car(i, 26);
            d = (int16_t)(c_slot[i] - kit_road_cam.slot);
        }
        c_rel[i] = (d << 8) + c_frac[i] - kit_road_cam.frac;
        /* overtaken, or hit */
        if (c_rel[i] < AHEAD && c_was[i]) {
            c_was[i] = 0;
            if (i < RIVALS) {
                add_points(20);
                say("OVERTOOK A RIVAL COURIER        ");
            }
        }
        if (c_rel[i] > AHEAD + 64)
            c_was[i] = 1;
        if (c_rel[i] > AHEAD - 90 && c_rel[i] < AHEAD + 90 && c_x[i] - px < 24 && px - c_x[i] < 24 && spd >> 8 > c_spd[i]) {
            spd = (uint16_t)c_spd[i] << 8;
            px += px < c_x[i] ? -6 : 6;
            total_bumps++;
            effect(BUMP);
            beep(6, 90);
        }
    }
    ticks++;
}

/* One update (el: the frames since the last): the moves first (the
   steering shows in this update's picture), then the picture on the
   hidden screen. */
static uint8_t rate;    /* RATE or RATE48 */
static uint8_t done_at; /* 48K: kit_frames when the last update ended */
static uint8_t began;   /* kit_frames when the last update began */

void frame(uint8_t el)
{
    uint8_t now, late, top = FAR;
    /* 48K: the last picture from the shadow to the screen, behind the
       beam, so it starts just after an interrupt. When no interrupt
       came since the last update ended (it ran late, by any part of a
       frame), wait for the next. */
    if (!kit_machine) {
        if ((uint8_t)kit_frames == done_at)
            while ((uint8_t)kit_frames == done_at)
                ;
        now = (uint8_t)kit_frames;
        kit_road_copy();
    } else {
        now = (uint8_t)kit_frames;
    }
    /* late: more than the rate's frames since the last update began (el
       is capped by the front end's FE_CAP, 3, so it cannot tell) */
    late = (uint8_t)(now - began) > rate;
    began = now;
    /* a fork in view (under the van or at the far end): two roads, 2
       boundaries fewer */
    if (under()->fork || kit_road_ring[(uint8_t)(kit_road_cam.slot + FAR) & 31].fork)
        top = FAR - 2;
    /* the detail ladder: fewer boundaries after a late update, back
       to FAR while they keep time (2 fewer at a fork: two roads) */
    if (late) {
        if (kit_road_far > FAR - 6)
            kit_road_far -= 2;
        calm = 0;
    } else if (kit_road_far < top && ++calm >= 12) {
        kit_road_far++;
        calm = 0;
    }
    if (kit_road_far > top)
        kit_road_far = top;
    if (!game_over)
        move(el);
    sound();
    kit_fr_begin();
    kit_road_project();
    kit_road_draw();
    kit_road_sky();
    kit_road_attrs();
    draw_objects();
    draw_panel();
    kit_db_end();
    done_at = (uint8_t)kit_frames;
}

void title(void)
{
    kit_print_str("T  I  D  E  W  A  Y", 6, 2, KIT_BRIGHT | KIT_INK_CYAN, 0, 0);
    kit_print_str("THE ISLAND POST, BY ROAD", 4, 4, KIT_INK_WHITE, 0, 0);
    kit_print_str("BEAT THE TIDE ON THE CAUSEWAYS", 1, 5, KIT_INK_WHITE, 0, 0);
}

static const char ticker[] = "TIDEWAY  -  DRIVE THE POST VAN ROUND NESS, HOLM, SULE AND VARDE BEFORE THE TIDE CLOSES THE CAUSEWAYS. "
                             "EVERY POST BOX REACHED HOLDS THE WATER BACK.  O P STEER, Q OR SPACE DRIVES, A BRAKES.        ";

static kit_fe_game tideway_game = {
    start, frame, auto_keys, title, &game_over, score, (uint8_t *)REC_BUF, REC_SIZE, ticker, "TIDEWAY",
    KIT_BRIGHT | KIT_INK_CYAN, KIT_BRIGHT | KIT_PAPER_CYAN, 150
};

/* Everything before the first page. */
void tideway_init(void)
{
    kit_init();
    kit_sav_init();
    kit_mirror();
    kit_input_init();
    kit_mx_init();
    kit_db_enable(1);           /* (128K only) */
    if (kit_machine)
        tw_snd_init();          /* (before fr_init, which chains it) */
    rate = kit_machine ? RATE : RATE48;
    kit_fr_init(rate);
    if (!kit_machine) {
        kit_road_shadow = 0xC0;
        tideway_game.rec = (uint8_t *)REC48;
        tideway_game.rec_size = REC48_SIZE;
    }
    kit_hs_init(tideway_best);
    me.x = 128;
    me.y = 174;
    me.s = 1023;
    me.clip = 176;
}

int main(void)
{
    tideway_init();
    kit_fe_run(&tideway_game);
}
