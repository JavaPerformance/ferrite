// expect: 1
// host: yes
#include <stdint.h>
/* CRC-16/CCITT-FALSE of "123456789" is 0x29B1. */
uint16_t crc16(const uint8_t *p, int n)
{
    uint16_t crc = 0xFFFF;
    int i;
    while (n--) {
        crc ^= (uint16_t)(*p++ << 8);
        for (i = 0; i < 8; i++)
            crc = (crc & 0x8000u) ? (uint16_t)((crc << 1) ^ 0x1021u) : (uint16_t)(crc << 1);
    }
    return crc;
}

int main(void)
{
    static const uint8_t msg[] = "123456789";
    return crc16(msg, 9) == 0x29B1 ? 1 : 0;
}
