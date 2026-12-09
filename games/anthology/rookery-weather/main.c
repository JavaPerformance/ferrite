/* Twelve rooks follow the wind toward a three-storey pine. Each perch
   already holds one bird. Landing birds change the wake for the next flock. */
#include "../bare48/play.h"

static const uint8_t rook[8]={0,128,196,110,63,30,12,0};
static const uint8_t perch[8]={8,12,14,255,127,30,12,8};
static const uint8_t vane[3][8]={
    {64,96,112,126,112,96,64,0}, {8,8,8,8,8,8,8,0}, {2,6,14,126,14,6,2,0}
};
uint8_t lane[12],dist[12],occupants[3],breaks[4];
uint8_t reserved,tool,home,lost,state,ticks,wind;
static uint8_t last,arrived;
/* Copied to the screen from lane 0 down, once each cell’s final contents are known. */
static uint8_t field[3][25],shown[3][25];
static const uint8_t start[12]={21,19,17,15,13,11,9,7,5,3,1,0};
static const uint8_t bands[3]={4,8,12};
static void hud(void) {
    uint8_t i;
    for(i=0;i<3;i++) {
        letter(28,bands[i],reserved==i?'<':' ',GREEN);
        letter(30,bands[i],'0'+occupants[i],YELLOW);
    }
    for(i=0;i<4;i++) {
        uint8_t x=3+i*6;
        paint_tile(vane[breaks[i]],x,15,YELLOW);
        letter(x,16,i==tool?'^':' ',CYAN);
    }
    words(1,18,"HOME",WHITE); letter(6,18,'0'+home/10,GREEN);letter(7,18,'0'+home%10,GREEN);
    words(10,18,"LOST",WHITE); letter(15,18,'0'+lost,RED);
    words(19,18,"WIND",WHITE); letter(24,18,wind?'>':'<',YELLOW);
}
static void draw_airspace(void) {
    uint8_t l,d;
    for(l=0;l<3;l++) {
        uint8_t *birds=field[l], *previous=shown[l];
        for(d=0;d<25;d++) {
            uint8_t occupied=birds[d]!=0;
            if(occupied!=previous[d]) {
                if(occupied) paint_tile(rook,2+d,bands[l],CYAN);
                else paint_tile(blank_tile,2+d,bands[l],7);
                previous[d]=occupied;
            }
        }
    }
}
void touch_down(uint8_t i) {
    if(lane[i]==reserved) {
        ++home; ++occupants[reserved]; cue(20);
    } else {++lost; cue(51);}
    ++arrived; dist[i]=255;
    if(lost==4) state=2;
    else if(arrived==12) state=1;
}
static void flock(void) {
    uint8_t i;
    for(i=0;i<12 && !state;i++) if(dist[i]!=255) {
        uint8_t old=dist[i], old_lane=lane[i];
        --field[old_lane][old];
        ++dist[i];
        if(dist[i]==25) {touch_down(i);}
        else {
            /* Fly through the four windsocks (columns 2, 8, 14, 20). */
            uint8_t j;
            for(j=0;j<4;j++) if(dist[i]==2+j*6) {
                uint8_t dir=breaks[j];
                if(dir==1) dir=((wind+occupants[old_lane])&1)?2:0;
                if(dir==0 && lane[i]) --lane[i];
                if(dir==2 && lane[i]<2) ++lane[i];
            }
        }
        if(dist[i]!=255) ++field[lane[i]][dist[i]];
    }
    draw_airspace();
    hud();
}
static void restart(void) {
    uint8_t i;
    reserved=0; tool=0; home=0; lost=0; arrived=0; state=0; ticks=0; wind=1;
    wipe(7);
    words(3,0,"R O O K E R Y  W E A T H E R",GREEN);
    words(1,2,"WEST FIELD               PINE",WHITE);
    for(i=0;i<3;i++) {occupants[i]=1; paint_tile(perch,27,bands[i],GREEN);}
    for(i=0;i<4;i++) breaks[i]=1;
    for(i=0;i<3;i++) {
        uint8_t d;
        for(d=0;d<25;d++) {field[i][d]=0;shown[i][d]=0;}
    }
    for(i=0;i<12;i++) {
        lane[i]=i%3;dist[i]=start[i];++field[lane[i]][dist[i]];
    }
    draw_airspace();
    hud();
    words(1,20,"Q/A RESERVE A LANDING LANE",WHITE);
    words(1,21,"O/P SELECT VANE  SPACE TURN",WHITE);
    words(1,23,"LAND 9 OF 12.    M SOUND R NEW",YELLOW);
}
int main(void) {
    restart();
    for(;;) {
        uint8_t keys,edge;
        next_beat(); keys=read_keys(); edge=keys&~last; last=keys;
        if(edge&MUTE) muted=!muted;
        if(edge&RESTART) {restart();continue;}
        if(state) continue;
        if((edge&UP) && reserved) --reserved;
        if((edge&DOWN) && reserved<2) ++reserved;
        if(edge&LEFT) tool=(tool+3)&3;
        if(edge&RIGHT) tool=(tool+1)&3;
        if(edge&FIRE) {if(++breaks[tool]==3) breaks[tool]=0;cue(37);}
        if(edge&31) hud();
        ++ticks;
        if((ticks&63)==0) wind=!wind;
        if((ticks&15)==0) flock();
        if(state==1) words(1,23,"THE ROOKS ARE HOME. R TO FLY  ",GREEN);
        if(state==2) words(1,23,"FOUR LOST IN THE FOG. R AGAIN ",RED);
    }
}
