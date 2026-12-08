' Lesson 8: double buffering on the 128K (with the Game Kit).
#include "kit.bas"
#include "asm.bas"

CONST SHIP AS UByte = 0                   ' the ship's sprite slot
DIM shipX AS UByte
DIM k AS UByte

kit_setup()                               ' the Kit: machine, input, sound, background, sprites
kit_cls(0)
kit_print_str("DOUBLE BUFFERING", 8, 0, KIT_BRIGHT + KIT_INK_YELLOW)
kit_copy_screen()                         ' the same picture on both screens
kit_db_enable(1)                          ' draw in the hidden one, show it next frame

kit_spr_set(SHIP, shipX, 96, gfx_ship, KIT_SPR_OWN_INK, KIT_BRIGHT + KIT_INK_WHITE)
DO
    kit_frame_begin()                     ' wait for the frame, draw the sprites
    k = kit_frame_end()                   ' finish the screen, read the keys
    shipX = shipX + 3                     ' fast, across and round again
    kit_spr(SHIP).x = shipX
LOOP
