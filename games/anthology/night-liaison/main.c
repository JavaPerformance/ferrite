/* A junction exchange has six sockets. Each caller rings a train's signal.
   Crossed lines ring the neighbouring socket. Listen or read the same pulse code. */
#include "../bare48/play.h"

static const uint8_t phone[8]={60,126,231,195,0,24,60,126};
static const uint8_t engine[8]={6,6,62,102,255,255,90,36};
static const uint8_t rails[8]={0,0,0,0,0,0,255,36};
static const uint8_t codes[3]={1,2,3};
static const uint8_t callers[8]={0,4,2,5,1,3,4,0};
static const uint8_t orders[8]={2,0,1,2,1,0,2,1};
uint8_t socket,train,delivered,misses,state,ticks,turn;
uint8_t x[3],active[2],target[2],age[2],crossed[2];
static uint8_t line[6],last,phases;

static uint8_t patch(uint8_t i) {return active[i]^crossed[i];}
static void ring(uint8_t i) {
    active[i]=callers[turn&7]; target[i]=orders[turn&7];
    crossed[i]=(turn>>1)&1; age[i]=0; ++turn;
    if(i==1 && active[1]==active[0]) active[1]=(active[1]+2)%6;
    if(patch(i)==patch(1-i)) active[i]=(active[i]+2)%6;
}
static void meter(void) {
    words(1,16,"MAIL",WHITE); letter(6,16,'0'+delivered,GREEN);
    words(11,16,"FAULTS",WHITE); letter(18,16,'0'+misses,RED);
}
static void msg(const char *s,uint8_t ink) {words(1,22,"                              ",WHITE);words(1,22,s,ink);}
void connect_call(void) {
    uint8_t i;
    for(i=0;i<2;i++) if(socket==patch(i) && train==target[i]) {
        if(x[train]<10 || x[train]>20) { msg("TRAIN OUTSIDE THE PLATFORM",YELLOW); return; }
        ++delivered; cue(17); msg("MAIL PASSED TO THE GUARD",GREEN);
        if(delivered==8) state=1; else ring(i);
        return;
    }
    ++misses; cue(76); msg("WRONG CONNECTION",RED);
    if(misses>=3) state=2;
}
static void lamps(void) {
    uint8_t i,j;
    for(j=0;j<6;j++) line[j]=0;
    for(i=0;i<2;i++) line[active[i]]=i+1;
    for(j=0;j<6;j++) {
        uint8_t row=3+j*2;
        letter(1,row,socket==j?'>':' ',CYAN);
        letter(3,row,'A'+j,WHITE);
        if(line[j]) {
            i=line[j]-1;
            paint_tile(phone,5,row,(phases&1)?YELLOW:WHITE);
            letter(7,row,'1'+target[i],YELLOW);
            letter(9,row,crossed[i]?'X':'=',crossed[i]?PINK:CYAN);
        } else {
            letter(5,row,'-',1); letter(7,row,' ',7); letter(9,row,' ',7);
        }
    }
}
static void trains(void) {
    uint8_t i,j;
    for(i=0;i<3;i++) {
        uint8_t row=4+i*4;
        letter(12,row-1,train==i?'>':' ',CYAN);
        words(14,row-1,"TRAIN",WHITE); letter(20,row-1,'1'+i,YELLOW);
        for(j=0;j<15;j++) paint_tile(rails,13+j,row,(j>=5 && j<=10)?GREEN:1);
        paint_tile(engine,13+(x[i]>>1),row,CYAN);
    }
}
static void restart(void) {
    socket=train=turn=delivered=misses=state=ticks=phases=0;
    active[1]=5; crossed[1]=0;
    x[0]=8; x[1]=14; x[2]=20;
    ring(0); ring(1); wipe(7);
    words(3,0,"N I G H T   L I A I S O N",CYAN);
    words(1,1,"EXCHANGE    NIGHT MAIL DEPOT",WHITE);
    lamps(); trains(); meter();
    words(1,18,"Q/A LINE   O/P TRAIN   SPACE",WHITE);
    words(1,19,"= SAME PORT   X SWAPS A/B ETC",YELLOW);
    words(1,20,"PATCH ON GREEN RAIL   M FX  R",WHITE);
    msg("MATCH THE CALL TO A TRAIN",CYAN);
}
int main(void) {
    restart();
    for(;;) {
        uint8_t keys,edge,i;
        next_beat(); keys=read_keys(); edge=keys&~last; last=keys;
        if(edge&MUTE) muted=!muted;
        if(edge&RESTART) {restart();continue;}
        if(state) continue;
        ++ticks;
        if(edge&UP) socket=socket?socket-1:5;
        if(edge&DOWN) socket=socket==5?0:socket+1;
        if(edge&LEFT) train=train?train-1:2;
        if(edge&RIGHT) train=train==2?0:train+1;
        if(edge&FIRE) {connect_call();meter();}
        if((ticks&7)==0 && !state) {
            ++phases;
            for(i=0;i<3;i++) { x[i]+=i==1?2:1; if(x[i]>28) x[i]=0; }
            for(i=0;i<2;i++) {
                if(++age[i]==192) { ++misses; ring(i); meter(); if(misses>=3) state=2; }
            }
            /* Every train has an audible and visible one-, two- or three-pulse call. */
            i=(phases>>3)&1;
            if((phases&7)<codes[target[i]]) cue(24+target[i]*9);
        }
        if((edge&15)||(edge&FIRE)||(ticks&7)==0) {lamps();trains();}
        if(state==1) msg("DAWN TRAIN CLEARED. R AGAIN",GREEN);
        if(state==2) msg("EXCHANGE CLOSED. R TO RETRY",RED);
    }
}
