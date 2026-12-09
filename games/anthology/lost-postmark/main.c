/* Use station stamps and handwritten directions to reconstruct three letters.
   The ticket is handed over only after all six stops have been pencilled in. */
#include <stdint.h>
#include "kit.h"
#include "asm.h"
#define WHITE 71
#define CYAN 69
#define GOLD 70
#define GREEN 68
#define PINK 67
static const uint8_t chain[3][7]={
    {0,1,5,7,11,10,14},
    {15,11,9,5,4,8,10},
    {3,2,6,5,13,14,10}
};
static const char *station[16]={
    "ANCHOR","BROOM","CRANE","DUNES","ELM","FIRTH","GABLE","HEATH",
    "INK","JETTY","KILN","LOAM","MILL","NORTH","OAK","PIER"
};
uint8_t route[6],cursor,leg,letters,state;
static uint8_t quiet,last_extra;
static void say(uint8_t x,uint8_t y,const char *s,uint8_t ink) {kit_print_str(s,x,y,ink);}
static void mark(uint8_t x,uint8_t y,uint8_t ch,uint8_t ink) {kit_print_glyph(ch,x,y,ink);}
static void tone(uint8_t p) {if(!quiet) stamp_sound(p);}
static void station_cell(uint8_t n) {
    uint8_t x=1+(n&3)*4,y=4+(n>>2)*3;
    uint8_t ink=cursor==n?111:WHITE;
    mark(x,y,128+(n&3),ink);
    mark(x+1,y,'A'+n,ink);
}
static void clue(uint8_t i) {
    uint8_t from=chain[letters][i], to=chain[letters][i+1], distance;
    char direction;
    if((from>>2)==(to>>2)) {
        direction=from<to?'E':'W'; distance=from<to?to-from:from-to;
    } else {direction=from<to?'S':'N';distance=from<to?(to-from)>>2:(from-to)>>2;}
    mark(18,4+i*2,'1'+i,CYAN);
    mark(21,4+i*2,direction,GOLD); mark(22,4+i*2,'0'+distance,GOLD);
    mark(26,4+i*2,128+(to&3),GREEN);
    mark(28,4+i*2,i<leg?'A'+route[i]:'.',WHITE);
}
static void panel(void) {
    say(1,16,"AT                       ",WHITE);
    say(4,16,station[cursor],CYAN);
    say(1,18,"LETTER",WHITE);mark(8,18,'1'+letters,GOLD);
    say(12,18,"START",WHITE);mark(18,18,'A'+chain[letters][0],GOLD);
    if(leg==6) say(1,23,"SPACE USES YOUR LAST TICKET    ",GOLD);
    else say(1,23,"FOLLOW CLUES FROM START        ",GREEN);
}
static void board(void) {
    uint8_t i;
    cursor=chain[letters][0];leg=0;
    kit_cls(7);
    say(2,0,"THE  L O S T  P O S T M A R K",GOLD);
    say(1,2,"STATION DIRECTORY ROUTE / SEAL",WHITE);
    for(i=0;i<16;i++) station_cell(i);
    for(i=0;i<6;i++) clue(i);
    panel();
    say(1,20,"Q/A/O/P MOVE    SPACE STAMP",WHITE);
    say(1,21,"R RESTART   M SOUND   U UNDO",WHITE);
}
/* One ticket tests the whole route. Each letter introduces a new route. */
void submit(void) {
    uint8_t i;
    for(i=0;i<6;i++) if(route[i]!=chain[letters][i+1]) {
        state=2; tone(62);
        say(1,23,"TICKET SPENT. R FOR NEW ROUTE  ",PINK);
        return;
    }
    ++letters; tone(17);
    if(letters==3) {state=1;say(1,23,"THREE LETTERS DELIVERED! R NEW ",GREEN);}
    else board();
}
int main(void) {
    uint8_t previous=0;
    kit_setup();post_font();board();
    for(;;) {
        uint8_t keys,edge,extra,old;
        kit_wait_frames(1);
        keys=kit_read_input();edge=keys&~previous;previous=keys;
        extra=extra_keys();
        if((extra&4)&&!(last_extra&4)) quiet=!quiet;
        if((extra&8)&&!(last_extra&8)) {letters=0;state=0;board();}
        if((extra&16)&&!(last_extra&16) && !state && leg) {--leg;clue(leg);panel();}
        last_extra=extra;
        if(state || !edge) continue;
        old=cursor;
        if((edge&KIT_IN_LEFT) && (cursor&3)) --cursor;
        if((edge&KIT_IN_RIGHT) && (cursor&3)!=3) ++cursor;
        if((edge&KIT_IN_UP) && cursor>=4) cursor-=4;
        if((edge&KIT_IN_DOWN) && cursor<12) cursor+=4;
        if(old!=cursor) {station_cell(old);station_cell(cursor);panel();}
        if(edge&KIT_IN_FIRE) {
            if(leg==6) submit();
            else {route[leg]=cursor;++leg;clue(leg-1);tone(29);panel();}
        }
    }
}
