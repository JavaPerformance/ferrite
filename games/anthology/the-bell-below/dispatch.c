#include <stdint.h>

/* A worker has a birth ticket. The lower ticket boards first when a double
   bell summons two people on the same landing. The cage seats one. */
uint8_t bell_dispatch(uint8_t waiting, uint8_t second, uint8_t occupied) {
    if (occupied || waiting == 0)
        return 0;
    return (second && second < waiting) ? second : waiting;
}
