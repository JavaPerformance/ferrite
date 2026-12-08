// Eight entities moved, bounced off the walls and tested pairwise for
// overlap for 100 frames: struct fields, signed bytes, calls.
// expect: 3164
#define MARK(n) (*(volatile unsigned char *)23728 = (n))

struct ent {
    unsigned char x, y;
    signed char dx, dy;
    unsigned char w, h;
    unsigned char hits;
};

struct ent e[8];

static void move(struct ent *p)
{
    int nx = p->x + p->dx, ny = p->y + p->dy;
    if (nx < 0 || nx + p->w > 255) {
        p->dx = -p->dx;
        nx = p->x + p->dx;
    }
    if (ny < 0 || ny + p->h > 191) {
        p->dy = -p->dy;
        ny = p->y + p->dy;
    }
    p->x = nx;
    p->y = ny;
}

static int overlap(const struct ent *a, const struct ent *b)
{
    return a->x < b->x + b->w && b->x < a->x + a->w && a->y < b->y + b->h && b->y < a->y + a->h;
}

int main(void)
{
    unsigned char i, j;
    unsigned f, sum = 0;
    for (i = 0; i < 8; i++) {
        e[i].x = i * 29 + 3;
        e[i].y = i * 21 + 5;
        e[i].dx = (i & 1) ? 3 : -2;
        e[i].dy = (i & 2) ? 2 : -3;
        e[i].w = 8 + (i & 3) * 4;
        e[i].h = 8 + (i & 1) * 8;
    }
    MARK(1);
    for (f = 0; f < 100; f++) {
        for (i = 0; i < 8; i++)
            move(&e[i]);
        for (i = 0; i < 8; i++)
            for (j = i + 1; j < 8; j++)
                if (overlap(&e[i], &e[j])) {
                    e[i].hits++;
                    e[j].hits++;
                }
    }
    MARK(2);
    for (i = 0; i < 8; i++)
        sum += e[i].x + e[i].y * 3 + e[i].hits * 7;
    return sum;
}
