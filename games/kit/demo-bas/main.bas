' Ferrite Game Kit demo in BASIC: ../demo/main.asm (and ../demo-c/main.c)
' ported. A tile map, text, five bouncing sprites over it and one you move
' (keys O P Q A, SPACE: a sound), all at 50 fps; double buffered on the
' 128K, racing the beam on the 48K. Every call goes straight to the Kit
' routine in the registers its contract names (kit.bas is generated from
' the Kit's ;@ lines); kit_spr(i) is a sprite slot, kit_bg_map the map.
' (kit.bas and its extensions are zxc's: zxc check --compat lists them.)
#include "kit.bas"
#include "asm.bas"

CONST NBALLS AS UByte = 5
CONST SHIP AS UByte = NBALLS              ' the ship's sprite slot

DIM balls(NBALLS - 1, 1) AS Byte          ' dx, dy of each ball
DIM ticks AS UInteger                     ' main loop iterations (read by the tests)

' The sound of SPACE: 12 frames of a rising tone, then a noisy tail.
' Each step: frames, period, sweep (246 = -10), flags.
DIM sfxZap(8) AS UByte => {12, 40, 6, 15 * KIT_SFX_VOL, _
                           6, 120, 246, 10 * KIT_SFX_VOL + KIT_SFX_NOISE, _
                           KIT_SFX_END}

SUB drawMap
    DIM row, col, pen AS UByte
    FOR row = 0 TO 23
        FOR col = 0 TO 31
            IF row < 2 THEN
                ' the HUD: blank
                kit_bg_map(row, col) = 0
                kit_bg_attr(row, col) = KIT_BRIGHT + KIT_INK_WHITE
            ELSE
                kit_bg_map(row, col) = ((col bXOR row) bAND 3) + 128  ' tiles 128-131
                pen = row bAND 7                                      ' the ink
                IF pen = 0 THEN pen = KIT_INK_BLUE
                kit_bg_attr(row, col) = pen
            END IF
        NEXT col
    NEXT row
END SUB

FUNCTION randomDir() AS Byte
    IF kit_rand() bAND 1 THEN RETURN 1
    RETURN -1
END FUNCTION

SUB moveBalls
    DIM i, x, y AS UByte
    FOR i = 0 TO NBALLS - 1
        x = kit_spr(i).x + balls(i, 0)
        IF x >= 238 THEN
            balls(i, 0) = -balls(i, 0)
            x = kit_spr(i).x + balls(i, 0)
        END IF
        kit_spr(i).x = x
        y = kit_spr(i).y + balls(i, 1)
        IF y < 16 OR y >= 176 THEN
            balls(i, 1) = -balls(i, 1)
            y = kit_spr(i).y + balls(i, 1)
        END IF
        kit_spr(i).y = y
    NEXT i
END SUB

SUB moveShip(BYREF s AS kit_sprite, k AS UByte)
    IF (k bAND KIT_IN_RIGHT) AND s.x < 238 THEN s.x = s.x + 2
    IF (k bAND KIT_IN_LEFT) AND s.x >= 2 THEN s.x = s.x - 2
    IF (k bAND KIT_IN_DOWN) AND s.y < 175 THEN s.y = s.y + 2
    IF (k bAND KIT_IN_UP) AND s.y >= 18 THEN s.y = s.y - 2
    IF kit_in_new bAND KIT_IN_FIRE THEN kit_sfx_play(sfxZap, 1)
END SUB

DIM b, slot, k AS UByte

kit_setup()
kit_srand($1234)
drawMap()
kit_cls(0)
kit_bg_draw_rows(0, 24)
kit_print_str("FERRITE GAME KIT DEMO" + CHR$(KIT_TXT_NL) + "48K: BEAM RACE  128K: DOUBLE BUF", _
              0, 0, KIT_BRIGHT + KIT_INK_YELLOW)
kit_start()
FOR b = NBALLS TO 1 STEP -1
    slot = b - 1
    kit_spr_set(slot, (kit_rand() bAND 127) + 40, (kit_rand() bAND 127) + 20, _
                gfx_ball, KIT_SPR_OWN_INK, KIT_BRIGHT + KIT_INK_RED)
    balls(slot, 0) = randomDir()
    balls(slot, 1) = randomDir()
NEXT b
kit_spr_set(SHIP, 120, 100, gfx_ship, KIT_SPR_OWN_INK, KIT_BRIGHT + KIT_INK_WHITE)
DO
    kit_frame_begin()
    k = kit_frame_end()
    moveBalls()
    moveShip(kit_spr(SHIP), k)
    ticks = ticks + 1
LOOP
