// expect: 501
// host: yes
struct point { int x, y; };
struct rect { struct point a, b; char tag; };

int area(struct rect *r) { return (r->b.x - r->a.x) * (r->b.y - r->a.y); }

int main(void)
{
    struct rect r;
    struct point *p = &r.b;
    r.a.x = 1; r.a.y = 2;
    p->x = 11; p->y = 7;
    r.tag = 'R';
    return area(&r) * 10 + (r.tag == 'R');
}
