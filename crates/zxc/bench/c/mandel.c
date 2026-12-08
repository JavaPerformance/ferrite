// A 16x12 Mandelbrot set in 32-bit fixed point (12 fractional bits), at
// most 12 iterations a point: 32-bit multiply, shifts, add, compare.
// expect: 47281
#define MARK(n) (*(volatile unsigned char *)23728 = (n))
#define ONE 4096L

unsigned char img[12][16];

int main(void)
{
    unsigned char px, py, it;
    unsigned sum = 0;
    MARK(1);
    for (py = 0; py < 12; py++) {
        long ci = -ONE + (long)py * (2 * ONE / 12);
        for (px = 0; px < 16; px++) {
            long cr = -2 * ONE + (long)px * (3 * ONE / 16);
            long zr = 0, zi = 0;
            for (it = 0; it < 12; it++) {
                long zr2 = (zr * zr) >> 12, zi2 = (zi * zi) >> 12;
                if (zr2 + zi2 > 4 * ONE)
                    break;
                zi = ((zr * zi) >> 11) + ci;
                zr = zr2 - zi2 + cr;
            }
            img[py][px] = it;
        }
    }
    MARK(2);
    for (py = 0; py < 12; py++)
        for (px = 0; px < 16; px++)
            sum = sum * 3 + img[py][px];
    return sum;
}
