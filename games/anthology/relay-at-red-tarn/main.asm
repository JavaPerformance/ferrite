; Relay at Red Tarn. Native 128K Z80 game.
USE_KIT equ 1
KIT_VARS equ $5b00
IM2_PAGE equ $be
STACK_TOP equ $bdf0
MIRROR_START equ $db00
MIRROR_BUF equ $7800
FRAME_DIV equ 2
TEXT_COLOUR equ 71
        include "../asm-common/runtime.asm"
        include "game.asm"
        include "art.asm"
        include "../../kit/core.asm"
        include "../../kit/input.asm"
