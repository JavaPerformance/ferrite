// CRC-16/CCITT (polynomial 0x1021, initial 0xFFFF), bit by bit, over
// the first 1024 bytes of the ROM: shifts, bit tests, XOR.
// expect: 4508
#define MARK(n) (*(volatile unsigned char *)23728 = (n))

unsigned crc16(const unsigned char *p, unsigned n)
{
    unsigned crc = 0xFFFF;
    unsigned char b;
    while (n--) {
        crc ^= (unsigned)*p++ << 8;
        for (b = 0; b < 8; b++) {
            if (crc & 0x8000)
                crc = (crc << 1) ^ 0x1021;
            else
                crc <<= 1;
        }
    }
    return crc;
}

int main(void)
{
    unsigned c;
    MARK(1);
    c = crc16((const unsigned char *)0, 1024);
    MARK(2);
    return c;
}
