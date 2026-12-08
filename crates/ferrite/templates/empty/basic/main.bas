' A new game on the Ferrite Game Kit: a starry sky and a ship you move
' with the keys (O P Q A, SPACE beeps) or a joystick, at 50 frames a
' second; double buffered on the 128K, racing the beam on the 48K.
' Change it and save: live reload puts the change into the running game.
' Every kit_ routine is the Kit's (kit/*.asm; kit.bas is made from their
' ;@ lines), gfx_ship is gfx/sprites.art.
#include "kit.bas"
#include "asm.bas"

CONST SHIP AS UByte = 0                   ' the ship's sprite slot

DIM shipX AS UByte = 120                  ' where the ship is (pixels)
DIM shipY AS UByte = 100
DIM ticks AS UInteger                     ' frames of the main loop

' SPACE: a short beep. Each step: frames, period, sweep, volume and flags.
DIM sfxBeep(4) AS UByte => {6, 60, 4, 12 * KIT_SFX_VOL, KIT_SFX_END}

' The background: a few stars (tile 128) on black.
SUB drawSky
    DIM row, col, r AS UByte
    FOR row = 0 TO 23
        FOR col = 0 TO 31
            r = kit_rand()
            kit_bg_map(row, col) = 0
            IF row >= 2 AND r < 12 THEN kit_bg_map(row, col) = 128
            IF r bAND 1 THEN
                kit_bg_attr(row, col) = KIT_INK_CYAN
            ELSE
                kit_bg_attr(row, col) = KIT_BRIGHT + KIT_INK_WHITE
            END IF
        NEXT col
    NEXT row
END SUB

' One frame of the game: move the ship with what is held (k).
SUB moveShip(k AS UByte)
    IF (k bAND KIT_IN_RIGHT) AND shipX < 238 THEN shipX = shipX + 2
    IF (k bAND KIT_IN_LEFT) AND shipX >= 2 THEN shipX = shipX - 2
    IF (k bAND KIT_IN_DOWN) AND shipY < 175 THEN shipY = shipY + 2
    IF (k bAND KIT_IN_UP) AND shipY >= 18 THEN shipY = shipY - 2
    IF kit_in_new bAND KIT_IN_FIRE THEN kit_sfx_play(sfxBeep, 1)
    kit_spr(SHIP).x = shipX
    kit_spr(SHIP).y = shipY
END SUB

DIM k AS UByte

kit_setup()                               ' the Kit: machine, input, sound, background, sprites
kit_srand($2026)
drawSky()
kit_cls(0)
kit_bg_draw_rows(0, 24)
kit_print_str("MY NEW GAME" + CHR$(KIT_TXT_NL) + "O P Q A MOVE  SPACE BEEPS", 0, 0, KIT_BRIGHT + KIT_INK_YELLOW)
kit_start()                               ' double buffering on the 128K
kit_spr_set(SHIP, shipX, shipY, gfx_ship, KIT_SPR_OWN_INK, KIT_BRIGHT + KIT_INK_WHITE)
DO
    kit_frame_begin()                     ' wait for the frame, draw the sprites
    k = kit_frame_end()                   ' finish the screen, read the keys
    moveShip(k)
    ticks = ticks + 1
LOOP
