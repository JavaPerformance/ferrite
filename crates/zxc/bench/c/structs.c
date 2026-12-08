// Saltglass's per-object loops (M7.1): arrays of 10- and 11-byte
// structs walked by index, fields read and written, a pointer to the
// element, 16-bit world coordinates.
// expect: 24079
#include <stdint.h>
#define MARK(n) (*(volatile unsigned char *)23728 = (n))

typedef struct {
    uint16_t x, z;
    uint8_t yaw, alive, hp, reload, timer, kind, shown;
} thing;

typedef struct {
    int16_t x, y, z;
    int8_t vx, vy, vz;
    uint8_t life;
} chip;

thing en[6];
chip chips[8];
uint16_t px = 4000, pz = 3000;

static void move_chips(uint8_t el)
{
    for (uint8_t i = 0; i < 8; i++) {
        chip *c = &chips[i];
        if (!c->life)
            continue;
        c->x += c->vx * el;
        c->z += c->vz * el;
        c->y += c->vy * el;
        c->vy -= el;
        if (c->y < 0) {
            c->y = 0;
            c->vy = 0;
        }
        c->life = c->life > el ? c->life - el : 0;
    }
}

static uint16_t near(void)
{
    uint16_t best = 0xFFFF;
    for (uint8_t i = 0; i < 6; i++) {
        if (!en[i].alive)
            continue;
        int16_t dx = (int16_t)(en[i].x - px), dz = (int16_t)(en[i].z - pz);
        if (dx < 0) dx = -dx;
        if (dz < 0) dz = -dz;
        uint16_t d = dx > dz ? dx + (dz >> 1) : dz + (dx >> 1);
        if (d < best)
            best = d;
        en[i].timer++;
    }
    return best;
}

int main(void)
{
    uint16_t s = 0;
    for (uint8_t i = 0; i < 8; i++) {
        chips[i].x = i * 100; chips[i].y = 50 + i; chips[i].z = -i * 40;
        chips[i].vx = (int8_t)(i * 3 - 10); chips[i].vy = 9; chips[i].vz = (int8_t)(5 - i);
        chips[i].life = 200 + i;
    }
    for (uint8_t i = 0; i < 6; i++) {
        en[i].x = 3000 + i * 400; en[i].z = 2000 + i * 333; en[i].alive = i != 2;
    }
    MARK(1);
    for (uint8_t f = 0; f < 100; f++) {
        move_chips(2);
        s += near();
        px += 7;
    }
    MARK(2);
    for (uint8_t i = 0; i < 8; i++)
        s += chips[i].x + chips[i].y + chips[i].z + chips[i].life;
    return s + en[0].timer;
}
