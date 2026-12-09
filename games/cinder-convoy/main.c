/* Cinder Convoy, a one-sector 48K arcade game. Gameplay runs in C.
   terrain.asm draws the moving freight road; actors.asm draws reversible
   pixel sprites against it. Coordinates are the top left of a 16x12 image. */
#include "../anthology/bare48/play.h"

#define PULSE 32
#define READY 0
#define DRIVING 1
#define DELIVERED 2
#define DISABLED 3
#define ROAD_END 202
#define SHOTS 3
#define ROUND 6
#define BOLT 7
#define NONE 255

uint8_t mode, rover_x, rover_y, hull, pulses, distance, gates;
uint8_t gate_x, gate_y, gate_hp, relay_x, relay_y, relay_phase;
uint8_t sentry_x, sentry_y, laser_x[SHOTS], laser_y[SHOTS], bolt_x, bolt_y;
uint8_t invulnerable, jammed;
uint16_t updates;
uint8_t score_tens, best_tens;
static uint8_t gate_wave, sentry_right, sentry_delay, gun_clock, reload;
static uint8_t relay_clock, bolt_clock, pulse_flash, message_age, last_keys;
static uint8_t previous_meter, previous_hull, previous_pulses, previous_gates, previous_score, drawn_gate;
static const uint8_t entrances[3] = {0, 68, 136};
static const uint8_t barriers[3] = {30, 110, 178};
static const uint8_t gun_sites[3] = {82, 172, 112};
static const uint8_t relay_sites[3] = {170, 64, 180};
static const uint8_t relay_colour[3] = {YELLOW, CYAN, RED};
static const uint8_t meter_on[8] = {0,0,255,189,189,255,0,0};
static const uint8_t meter_off[8] = {0,0,126,66,66,126,0,0};

static void signal(const char *s, uint8_t colour) {
    dash_message((const uint8_t *)s,colour);
    message_age=48;
}

static void add_score(uint8_t tens) {
    if(score_tens>99-tens) score_tens=99;
    else score_tens+=tens;
}

static void score_digits(uint8_t x,uint8_t row,uint8_t tens) {
    uint8_t hundreds=0;
    while(tens>=10) { ++hundreds; tens-=10; }
    letter(x,row,'0'+hundreds,YELLOW);
    letter(x+1,row,'0'+tens,YELLOW);
    letter(x+2,row,'0',YELLOW);
}

static void hud(void) {
    uint8_t i, mark=distance>>4;
    if(mark!=previous_meter) {
        for(i=0;i<13;i++) {
            if(i<mark || distance==ROAD_END) paint_tile(meter_on,17+i,21,CYAN);
            else paint_tile(meter_off,17+i,21,1);
        }
        previous_meter=mark;
    }
    if(hull!=previous_hull) {
        for(i=0;i<4;i++) letter(6+i,21,i<hull?'#':'-',i<hull?GREEN:2);
        previous_hull=hull;
    }
    if(pulses!=previous_pulses) {
        letter(6,22,'0'+pulses,YELLOW); previous_pulses=pulses;
    }
    if(gates!=previous_gates) {
        letter(24,22,'0'+gates,CYAN); previous_gates=gates;
    }
    if(score_tens!=previous_score) {
        score_digits(13,22,score_tens); previous_score=score_tens;
    }
}

static void panel(void) {
    words(1,20,"CINDER CONVOY",YELLOW);
    words(18,20,"01 / ASH CANAL",WHITE);
    words(1,21,"HULL",WHITE); words(12,21,"ROAD",WHITE);
    words(1,22,"EMP",WHITE); words(9,22,"PTS",WHITE);
    words(18,22,"GATES",WHITE); words(25,22,"/3",WHITE);
    previous_meter=previous_hull=previous_pulses=previous_gates=NONE;
    previous_score=NONE;
    hud();
}

/* A two-cell high stencil cut from the Spectrum ROM alphabet. */
static void marquee(uint8_t col,uint8_t row,const char *s) {
    uint8_t tile[8], i, side, half, k, v, pair;
    while(*s) {
        const uint8_t *glyph=(const uint8_t *)(0x3c00+(uint16_t)(uint8_t)(*s++)*8);
        for(half=0;half<2;half++) for(side=0;side<2;side++) {
            for(i=0;i<4;i++) {
                v=glyph[half*4+i];
                if(side) v=v<<4;
                pair=0;
                for(k=0;k<4;k++) {
                    pair=pair<<2;
                    if(v&128) pair|=3;
                    v=v<<1;
                }
                tile[i*2]=tile[i*2+1]=pair;
            }
            paint_tile(tile,col+side,row+half,half?YELLOW:WHITE);
        }
        col+=2;
    }
}

static void card(const char *heading,const char *caption,uint8_t col) {
    uint8_t r;
    for(r=6;r<12;r++) words(3,r,"                          ",WHITE);
    words(6,6,"FREIGHT DIVISION  /  01",CYAN);
    marquee(col,8,heading);
    if(mode==DISABLED || mode==DELIVERED) {
        if(score_tens>best_tens) best_tens=score_tens;
        words(9,10,"RUN BEST",CYAN); score_digits(18,10,best_tens);
    }
    words(4,11,caption,WHITE);
}

static void spawn_gate(uint8_t n) {
    gate_wave=n;
    gate_x=gun_sites[n]; gate_y=n?4:28; gate_hp=n==2?4:3;
    relay_x=relay_sites[n]; relay_y=n?18:46;
    relay_clock=0; relay_phase=0;
    gun_clock=32;
}

static uint8_t near(uint8_t a,uint8_t b,uint8_t gap) {
    if(a>b) return a-b<=gap;
    return b-a<=gap;
}

/* The gate is a persistent XOR layer. Terrain advances by XOR deltas too,
   so an idle gun keeps its barrier visible while the other actors move. */
static void sync_barrier(void) {
    uint8_t y=gate_hp?gate_y+10:NONE;
    if(y==drawn_gate) return;
    if(drawn_gate!=NONE) draw_barrier(drawn_gate);
    if(y!=NONE) draw_barrier(y);
    drawn_gate=y;
}

static void draw_actors(uint8_t show) {
    uint8_t i, ink=0;
    if(gate_y!=NONE) actor(gate_x,gate_y,gate_hp?1:2,show?(gate_hp?PINK:3):0);
    if(relay_y!=NONE) actor(relay_x,relay_y,4,show?relay_colour[relay_phase]:0);
    if(sentry_y!=NONE) actor(sentry_x,sentry_y,3,show?RED:0);
    if(distance>=184) actor(120,8+(distance-184)*2,5,show?CYAN:0);
    for(i=0;i<SHOTS;i++) if(laser_y[i]!=NONE) actor(laser_x[i],laser_y[i],ROUND,0);
    if(bolt_y!=NONE) actor(bolt_x,bolt_y,BOLT,0);
    if(show) {
        ink=WHITE;
        if(invulnerable && (invulnerable&4)) ink=CYAN;
        if(pulse_flash) ink=YELLOW;
    }
    actor(rover_x,rover_y,0,ink);
}

static void start_sector(void) {
    uint8_t i;
    wipe(WHITE); terrain_init(); prepare_actors();
    rover_x=120; rover_y=132; hull=4; pulses=2;
    distance=gates=updates=reload=jammed=invulnerable=pulse_flash=score_tens=0;
    bolt_y=sentry_y=NONE; sentry_delay=52; bolt_clock=0;
    for(i=0;i<SHOTS;i++) laser_y[i]=NONE;
    spawn_gate(0);
    mode=DRIVING;
    drawn_gate=NONE; sync_barrier(); draw_actors(1); panel(); signal("BREAK THREE GATES. Q TO DRIVE",CYAN);
}

static void damage_gate(uint8_t damage) {
    if(!gate_hp) return;
    if(damage<gate_hp) { gate_hp-=damage; return; }
    gate_hp=0; ++gates; add_score(10);
    click_tone(28);
    signal("GATE DOWN  /  ROUTE CLEAR",GREEN);
}

static void hit_rover(void) {
    if(invulnerable || mode!=DRIVING) return;
    if(hull) --hull;
    invulnerable=32;
    click_tone(45);
    if(hull) signal("HULL HIT",RED);
    else mode=DISABLED;
}

static void prize(void) {
    relay_y=NONE;
    if(relay_phase==0) {
        add_score(3);
        if(pulses<3) ++pulses;
        signal("AMBER RELAY  /  EMP CHARGED",YELLOW);
    } else if(relay_phase==1) {
        add_score(3);
        if(hull<4) ++hull;
        invulnerable=32;
        signal("CYAN RELAY  /  ARMOUR ONLINE",CYAN);
    } else {
        jammed=34;
        signal("RED RELAY  /  LASER JAMMED",RED);
    }
}

static void pulse(void) {
    if(!pulses) { signal("EMP EMPTY",RED); return; }
    --pulses; pulse_flash=6; bolt_y=sentry_y=NONE; sentry_delay=44;
    signal("EMP DISCHARGED",YELLOW);
    damage_gate(1); click_tone(19);
}

static void drive(uint8_t keys) {
    if((keys&LEFT) && rover_x>=26) rover_x-=2;
    if((keys&RIGHT) && rover_x<=214) rover_x+=2;
    if(keys&DOWN) { if(rover_y<140) rover_y+=2; }
    else if(keys&UP) {
        if(rover_y>116) { rover_y-=2; return; }
        if(gate_hp && distance==barriers[gate_wave]) {
            if(!message_age) signal("ROAD LOCK  /  SHOOT THE GUN",PINK);
            return;
        }
        terrain_step(); ++distance;
        if(gate_y!=NONE) {
            if(gate_y>146) gate_y=NONE;
            else gate_y+=2;
        }
        if(relay_y!=NONE) {
            if(relay_y>146) relay_y=NONE;
            else relay_y+=2;
        }
        if(gates<3 && distance==entrances[gates]) spawn_gate(gates);
        if(distance==ROAD_END) { add_score(hull*4); mode=DELIVERED; }
    }
}

static void shoot(uint8_t keys) {
    uint8_t i,y;
    if(reload) --reload;
    if(jammed) --jammed;
    if((keys&FIRE) && !reload && !jammed) {
        for(i=0;i<SHOTS;i++) if(laser_y[i]==NONE) {
            laser_x[i]=rover_x; laser_y[i]=rover_y-8; reload=6; click_tone(5);
            break;
        }
    }
    for(i=0;i<SHOTS;i++) {
        y=laser_y[i];
        if(y==NONE) continue;
        if(y<6) { laser_y[i]=NONE; continue; }
        y-=6; laser_y[i]=y;
        if(gate_hp && near(gate_x,laser_x[i],8) && near(gate_y,y,8)) {
            laser_y[i]=NONE; damage_gate(1); continue;
        }
        if(relay_y!=NONE && near(relay_x,laser_x[i],8) && near(relay_y,y,7)) {
            laser_y[i]=NONE; prize(); continue;
        }
        if(sentry_y!=NONE && near(sentry_x,laser_x[i],9) && near(sentry_y,y,7)) {
            laser_y[i]=sentry_y=NONE; sentry_delay=44; add_score(2);
        }
    }
}

static void defences(void) {
    if(invulnerable) --invulnerable;
    if(pulse_flash) --pulse_flash;
    if(++relay_clock==26) {
        relay_clock=0; if(++relay_phase==3) relay_phase=0;
    }
    if(sentry_y==NONE) {
        if(sentry_delay) --sentry_delay;
        else {
            sentry_right=(gate_wave&1)==0;
            sentry_x=sentry_right?30:208; sentry_y=60;
        }
    } else {
        if(sentry_right) {
            if(sentry_x>=214) sentry_right=0;
            else sentry_x+=2;
        } else {
            if(sentry_x<=26) sentry_right=1;
            else sentry_x-=2;
        }
        if(++sentry_y>146) { sentry_y=NONE; sentry_delay=36; }
        else if(near(rover_x,sentry_x,11) && near(rover_y,sentry_y,9)) {
            sentry_y=NONE; sentry_delay=36; hit_rover();
        }
    }
    if(bolt_y!=NONE) {
        if(bolt_y>=144) bolt_y=NONE;
        else {
            bolt_y+=4;
            if(bolt_clock<12) {
                ++bolt_clock;
                if(bolt_x+2<rover_x) bolt_x+=2;
                else if(rover_x+2<bolt_x) bolt_x-=2;
            }
            if(near(bolt_x,rover_x,8) && near(bolt_y,rover_y,8)) {
                bolt_y=NONE; hit_rover();
            }
        }
    }
    if(gun_clock) --gun_clock;
    else if(gate_hp && bolt_y==NONE) {
        bolt_x=gate_x; bolt_y=gate_y+8; bolt_clock=0; gun_clock=32;
    }
}

int main(void) {
    uint8_t keys,edge;
    start_sector(); mode=READY;
    card("CINDER CONVOY","ASH CANAL / BREAK 3 GATES",4);
    words(0,20," Q/A DRIVE      O/P STEER       ",WHITE);
    words(0,21," M   LASER      SPACE EMP       ",WHITE);
    words(0,22," RELAYS: AMBER +EMP  CYAN +HULL ",CYAN);
    words(0,23,"   PRESS FIRE TO DEPLOY         ",YELLOW);
    for(;;) {
        next_beat(); keys=drive_keys(); edge=keys & ~last_keys; last_keys=keys;
        if(mode!=DRIVING) {
            if(edge&FIRE) start_sector();
            continue;
        }
        draw_actors(0);
        ++updates;
        if(message_age && --message_age==0) {
            dash_message((const uint8_t *)"AMBER +EMP  CYAN +HULL  RED JAM",WHITE);
        }
        if(edge&PULSE) pulse();
        drive(keys);
        if(mode==DRIVING) { shoot(keys); defences(); }
        sync_barrier(); draw_actors(1); hud();
        if(mode==DELIVERED) {
            card("DELIVERED","CARGO AT THE FREIGHT LIFT",7);
            signal("FIRE TO RUN THE SECTOR AGAIN",GREEN);
        }
        if(mode==DISABLED) {
            card("DISABLED","RECOVERY SIGNAL ON THE AIR",8);
            signal("FIRE TO REDEPLOY",YELLOW);
        }
    }
}
