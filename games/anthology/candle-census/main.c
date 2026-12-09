/* In the cloister, a visitor's outline appears where they cross a lamp.
   The ledger names one silhouette at a time. Approach that light to seal it. */
#include "../bare48/play.h"

static const uint8_t lamp[8]={8,24,28,16,24,24,24,126};
static const uint8_t visitor[6][8]={
    {231,195,129,195,231,195,129,0},  /* broad hat */
    {247,231,195,129,195,231,195,129},/* peaked hood */
    {195,195,231,195,129,129,195,0},  /* square cap */
    {189,153,195,195,231,195,129,0},  /* antlers */
    {219,129,129,195,231,195,195,0},  /* crown */
    {249,243,231,195,195,231,195,129} /* feather */
};
static const char *names[6]={"WIDE BRIM  ","POINTED HOOD","SQUARE CAP ","TWO HORNS  ","CROWN      ","LONG QUILL "};
static const uint8_t order[6]={3,0,4,1,5,2};
static const uint8_t rates[6]={6,8,10,5,7,9};
uint8_t aisle,lantern,seals,mistakes,state,ticks;
uint8_t position[6],kind[6],timer[6],light[8];
static uint8_t last;

/* Compare the outline, allowing a one-lamp reach either side of the player. */
void identify(void) {
    uint8_t gap=position[aisle];
    if(kind[aisle]==order[seals] && gap<=lantern+1 && lantern<=gap+1) {
        ++seals;
        cue(18);
        if(seals==6) state=1;
    } else {
        ++mistakes;
        cue(72);
        if(mistakes==3) state=2;
    }
}

static void ledger(void) {
    words(1,2,"FIND",WHITE);
    if(seals<6) {
        paint_tile(visitor[order[seals]],6,2,YELLOW);
        words(9,2,names[order[seals]],CYAN);
    }
    words(1,18,"SEALED",WHITE);
    letter(8,18,'0'+seals,GREEN);
    words(14,18,"MISREAD",WHITE);
    letter(22,18,'0'+mistakes,RED);
}
static void pointer(uint8_t ink) {
    letter(2,4+aisle*2,'>',ink);
    letter(5+lantern*3,16,'^',ink);
}
static void restart(void) {
    uint8_t i,j;
    aisle=0; lantern=0; seals=0; mistakes=0; state=0; ticks=0;
    wipe(7);
    words(6,0,"C A N D L E  C E N S U S",YELLOW);
    for(i=0;i<6;i++) {
        position[i]=i; kind[i]=(i+2)%6; timer[i]=rates[i];
        for(j=0;j<8;j++) paint_tile(lamp,5+j*3,4+i*2,70);
        paint_tile(visitor[kind[i]],5+position[i]*3,4+i*2,70);
    }
    pointer(CYAN); ledger();
    words(1,20,"Q/A AISLE   O/P MOVE TO LIGHT",WHITE);
    words(1,21,"SPACE IDENTIFY   R AGAIN  M FX",WHITE);
    words(1,23,"MATCH THE GAP TO THE LEDGER",YELLOW);
}
static void move_shadows(void) {
    uint8_t i;
    for(i=0;i<8;i++) light[i]=0;
    for(i=0;i<6;i++) {
        if(--timer[i]==0) {
            uint8_t old=position[i];
            timer[i]=rates[i];
            paint_tile(lamp,5+old*3,4+i*2,YELLOW);
            position[i]=(old+(i&1?7:1))&7;
            paint_tile(visitor[kind[i]],5+position[i]*3,4+i*2,YELLOW);
        }
        ++light[position[i]];
    }
    for(i=0;i<8;i++) letter(5+i*3,17,'0'+light[i],light[i]?CYAN:1);
}
int main(void) {
    restart();
    for(;;) {
        uint8_t keys,edge;
        next_beat(); keys=read_keys(); edge=keys & ~last; last=keys;
        if(edge&MUTE) muted=!muted;
        if(edge&RESTART) {restart(); continue;}
        if(state) continue;
        if(edge&15) {
            pointer(0);
            if(edge&LEFT && lantern) --lantern;
            if(edge&RIGHT && lantern<7) ++lantern;
            if(edge&UP && aisle) --aisle;
            if(edge&DOWN && aisle<5) ++aisle;
            pointer(CYAN);
        }
        if(edge&FIRE) {
            identify(); ledger();
            if(state==1) words(1,23,"ALL SIX SEALED.  R TO RESTART  ",GREEN);
            if(state==2) words(1,23,"THE LEDGER CLOSES.  R TO RETRY ",RED);
        }
        if(!state) {++ticks; move_shadows();}
    }
}
