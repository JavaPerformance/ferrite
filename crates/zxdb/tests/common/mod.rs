//! Programs shared by the engine tests.
#![allow(dead_code)]

pub const GAME_C: &str = "\
struct pt { int x; int y; };
struct pt pts[4];
int total;

int add(int a, int b)
{
    int s = a + b;
    return s;
}

void move(struct pt *p, int dx)
{
    p->x = p->x + dx;
    p->y = add(p->y, 1);
}

int main(void)
{
    int i;
    for (i = 0; i < 4; i++) {
        pts[i].x = i * 10;
        pts[i].y = i;
    }
    for (i = 0; i < 40; i++) {
        move(&pts[i & 3], i);
        total = total + pts[i & 3].x;
    }
    return total;
}
";

pub const HERO_ASM: &str = "\
; The hero's record, read by the debugger as typed data.
;@ struct player 5
;@   field x:u8 @0
;@   field y:u8 @1
;@   field lives:u8 @2
;@   field score:u16 @3
;@ var hero:player
hero:   defb 10, 20, 3
        defw 1000

;@ bump()
;@   clobbers F HL
bump:
        ld hl,(hero+3)
        inc hl
        ld (hero+3),hl
        ret
";

pub const MAIN_BAS: &str = "\
#include \"asm.bas\"
DIM n AS UInteger
FOR n = 1 TO 50
    bump()
    BORDER n bAND 7
NEXT n
";
