// expect: 252
// host: yes
struct v3 { int x, y, z; };

struct v3 add(struct v3 a, struct v3 b) { struct v3 r; r.x = a.x + b.x; r.y = a.y + b.y; r.z = a.z + b.z; return r; }
struct v3 scale(struct v3 a, int k) { a.x *= k; a.y *= k; a.z *= k; return a; }
int dot(struct v3 a, struct v3 b) { return a.x * b.x + a.y * b.y + a.z * b.z; }

int main(void)
{
    struct v3 a = { 1, 2, 3 }, b = { 4, 5, 6 }, c;
    c = add(a, scale(b, 2));    /* 9 12 15 */
    a = c;
    c.x = 0;                    /* a is a copy */
    return dot(a, b) + add(a, a).z + c.x + scale(a, 3).y;
}
