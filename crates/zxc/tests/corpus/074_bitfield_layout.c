// expect: 0
// host: no
/* M6: zxc's bit-field layout (SDCC's for the Z80): from the lowest bit;
   a field of up to 8 bits never crosses a byte; a wider one starts a
   new byte and takes 2 bytes (9-16 bits) or 4 (17-32, long); a narrow
   field may share the last byte of a wide one; ':0' ends a byte; the
   declared type does not matter for the placement. Not portable. */
struct A { unsigned a:3; unsigned b:5; int c:4; unsigned d:12; _Bool e:1; signed int f:7; };
struct B { unsigned char x:2; unsigned :3; unsigned char y:3; unsigned :0; unsigned z:4; long w:20; unsigned v:2; };
struct C { unsigned a:10; unsigned b:3; };   /* b shares a's last byte */
struct D { unsigned a:3; unsigned b:7; };    /* b starts a new byte */
struct E { char x; unsigned a:1; int y; unsigned b:1; };
union U { unsigned a:4; unsigned char b; unsigned c:12; };
struct A ga = { 5, 17, -3, 0xABC, 1, -60 };
struct C gc = { 1000, 5 };
struct D gd = { 5, 100 };

int main(void) {
    unsigned char *p;
    struct B b;
    union U u;
    long w;
    if (sizeof(struct A) != 5 || sizeof(struct B) != 7 || sizeof(struct C) != 2 || sizeof(struct D) != 2) return 1;
    if (sizeof(struct E) != 5 || sizeof(union U) != 2) return 2;
    p = (unsigned char *)&ga;
    if (p[0] != (5 | 17 << 3)) return 3;
    if (p[1] != 0x0D) return 4;                    /* c:4 = 1101 */
    if (p[2] != 0xBC || p[3] != 0x1A) return 5;    /* d:12, e at bit 4 */
    if (p[4] != (-60 & 0x7F)) return 6;
    p = (unsigned char *)&gc;
    if (p[0] != (1000 & 0xFF) || p[1] != ((1000 >> 8) | 5 << 2)) return 7;
    p = (unsigned char *)&gd;
    if (p[0] != 5 || p[1] != 100) return 8;
    b.x = 1; b.y = 2; b.z = 3; b.w = 4; b.v = 1;
    p = (unsigned char *)&b;
    if ((p[0] & 0xE3) != (1 | 2 << 5) || p[1] != 3 || p[2] != 4 || p[3] || p[4] || p[6] != 1) return 9;
    b.w = -1;
    w = b.w;
    if (w != -1L || p[2] != 0xFF || p[3] != 0xFF || (p[4] & 0x0F) != 0x0F) return 10;
    b.w = 0x7FFFF; b.w++;
    if (b.w != -0x80000L || b.v != 1 || b.z != 3) return 11;
    u.b = 0xFF; u.a = 0;
    if (u.b != 0xF0) return 12;
    u.c = 0xABC;
    if (u.a != 0xC || u.b != 0xBC) return 13;
    return 0;
}
