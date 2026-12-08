' An arcade shooter on the Ferrite Game Kit (Kit 3) in compiled BASIC:
' the same game as the C version of this template, built the way Swarm
' is (games/swarm). The game's rules are BASIC; the Kit draws (Sprites 2:
' clipped, animated sprites, XOR shots, particles), flies the bugs along
' their paths (actor), finds the hits (collide) and keeps the 50 fps pace
' (frame). Keys: O P move, SPACE fires (or a joystick).
' The graphics are gfx/shooter.anim (Tools > Graphics studio); every kit_
' name is the Kit's (kit.bas is made from kit/*.asm's ;@ lines), the gfx_
' names are data.asm's and mirror.asm's (asm.bas).
#include "kit.bas"
#include "asm.bas"

CONST SHIP AS UByte = 0         ' sprite slot 0; the bugs (actors) use slots 1-KIT_ACT_MAX
CONST SHOT AS UByte = 0         ' XOR object 0: the ship's shot
CONST BOMB0 AS UByte = 1        ' XOR objects 1-2: the bugs' bombs
CONST BOMBS AS UByte = 2
CONST TBUG AS UByte = 1         ' the actors' type
CONST EVBOMB AS UByte = 16      ' a path event: drop a bomb
CONST TSTAR AS UByte = 136      ' the star tiles

DIM lives AS UByte
DIM gameOver AS UByte
DIM ticks AS UInteger           ' main loop iterations (the tests read it)
DIM autoplay AS UByte = 1       ' until a key is pressed, the ship plays itself
DIM score(2) AS UByte           ' BCD, 6 digits
DIM hudDirty AS UByte           ' parts of the status line still to draw
DIM flying AS UByte             ' bugs in the air
DIM waveNo AS UByte
DIM hurt AS UByte               ' frames the ship is safe after a hit
DIM shipX AS Integer = 128
DIM shotX, shotY AS UByte       ' shotY 0: no shot
DIM bombX(BOMBS - 1) AS UByte
DIM bombY(BOMBS - 1) AS UByte

' Sound effects: frames, period, sweep, volume and flags.
DIM sfxShot(1) AS kit_sfx_step => {{4, 20, 8, 12 * KIT_SFX_VOL}, {KIT_SFX_END}}
DIM sfxBoom(1) AS kit_sfx_step => {{10, 200, -12, 15 * KIT_SFX_VOL + KIT_SFX_NOISE}, {KIT_SFX_END}}
DIM sfxHurt(1) AS kit_sfx_step => {{30, 250, -4, 15 * KIT_SFX_VOL + KIT_SFX_NOISE}, {KIT_SFX_END}}

' Paths (the actor module's steps: command, a, b, frames). Velocities
' are in 1/16 pixel a frame; a turn turns the velocity a little each
' frame.
DIM swoopLeft(6) AS kit_path_step => { _
    {KIT_PATH_VEL, 40, 24, 24}, _
    {KIT_PATH_TURN, 10, 0, 40}, _
    {KIT_PATH_EVENT, EVBOMB, 0, 0}, _
    {KIT_PATH_TURN, -10, 0, 40}, _
    {KIT_PATH_EVENT, EVBOMB, 0, 0}, _
    {KIT_PATH_VEL, -8, 40, 120}, _
    {KIT_PATH_END, 0, 0, 0}}
DIM swoopRight(6) AS kit_path_step => { _
    {KIT_PATH_VEL, -40, 24, 24}, _
    {KIT_PATH_TURN, -10, 0, 40}, _
    {KIT_PATH_EVENT, EVBOMB, 0, 0}, _
    {KIT_PATH_TURN, 10, 0, 40}, _
    {KIT_PATH_EVENT, EVBOMB, 0, 0}, _
    {KIT_PATH_VEL, 8, 40, 120}, _
    {KIT_PATH_END, 0, 0, 0}}

' A wave: a bug every 20 frames, from the left and the right in turn
' (frames to wait, type, path, x, y).
DIM wave(8) AS kit_wave_step => { _
    {20, TBUG, @swoopLeft, 24, 12}, {20, TBUG, @swoopRight, 232, 12}, _
    {20, TBUG, @swoopLeft, 24, 12}, {20, TBUG, @swoopRight, 232, 12}, _
    {20, TBUG, @swoopLeft, 24, 12}, {20, TBUG, @swoopRight, 232, 12}, _
    {20, TBUG, @swoopLeft, 24, 12}, {20, TBUG, @swoopRight, 232, 12}, _
    {KIT_WAVE_END, 0, 0, 0, 0}}

' The status line, one part a frame, on each screen.
SUB drawHud(part AS UByte)
    IF part = 0 THEN
        kit_print_bcd(score, 3, 6, 0, KIT_BRIGHT + KIT_INK_WHITE)
    ELSE
        kit_print_u8(lives, 29, 0, KIT_BRIGHT + KIT_INK_CYAN)
    END IF
END SUB

SUB hudChanged()
    hudDirty = 2 + 2 * kit_machine          ' 2 parts, twice on the 128K
END SUB

' Points in tens, up to 9 (as packed BCD, the last digit always 0).
SUB addScore(tens AS UByte)
    DIM v(2) AS UByte
    v(2) = tens * 16
    kit_bcd_add(@score(2), @v(2), 3)
    hudChanged()
END SUB

SUB dropBomb(x AS Integer, y AS Integer)
    DIM b AS UByte
    IF x < 4 OR x > 251 OR y < 8 OR y > 170 THEN RETURN
    FOR b = 0 TO BOMBS - 1
        IF bombY(b) = 0 THEN
            bombX(b) = x - 4
            bombY(b) = y
            kit_spr_move_xor(BOMB0 + b, bombX(b), bombY(b))
            RETURN
        END IF
    NEXT b
END SUB

' What happens to the bugs (the Kit calls this for each event; a is the
' bug, its event field says what happened).
SUB onActor(a AS kit_actor PTR)
    DIM n AS UByte
    n = (a - KIT_ACT_TAB) / KIT_ACT_SIZE    ' which actor (its sprite is slot n + 1)
    IF a.event = KIT_ACT_EV_SPAWN THEN      ' a new bug from the wave
        flying = flying + 1
        kit_anim_play(n + 1, gfx_bug_flap)
        IF n bAND 1 THEN
            kit_spr_ink(n + 1, KIT_INK_GREEN + KIT_BRIGHT)
        ELSE
            kit_spr_ink(n + 1, KIT_INK_MAGENTA + KIT_BRIGHT)
        END IF
    ELSEIF a.event = KIT_ACT_EV_END THEN    ' flew off the bottom
        flying = flying - 1
        kit_act_kill(n)
    ELSEIF a.event = EVBOMB THEN
        dropBomb(a.x, a.y + 6)
    END IF
END SUB

' Something was hit at x, y: a burst of particles and a bang.
SUB burst(x AS Integer, y AS Integer)
    IF x >= 0 AND x < 256 AND y >= 8 AND y < 192 THEN kit_pt_burst(x, y, 4)
    kit_sfx_play(sfxBoom, 2)
END SUB

' The shot: up 6 pixels a frame; a bug it touches is gone.
SUB moveShot(el AS UByte)
    DIM d, slot AS UByte
    IF shotY = 0 THEN RETURN
    d = el * 6
    IF shotY < 10 + d THEN
        shotY = 0
        kit_spr_hide_xor(SHOT)
        RETURN
    END IF
    shotY = shotY - d
    slot = $FF
    IF flying THEN slot = kit_col_find(shotX + 3, shotY)
    IF slot <> $FF THEN
        burst(kit_act(slot - 1).x, kit_act(slot - 1).y)
        kit_act_kill(slot - 1)
        flying = flying - 1
        addScore(1)
        shotY = 0
        kit_spr_hide_xor(SHOT)
        RETURN
    END IF
    kit_spr_move_xor(SHOT, shotX, shotY)
END SUB

SUB shipHit()
    IF hurt THEN RETURN
    burst(shipX, 180)
    kit_sfx_play(sfxHurt, 3)
    hurt = 120
    IF lives THEN lives = lives - 1
    hudChanged()
    IF lives = 0 THEN gameOver = 1
END SUB

SUB moveBombs(el AS UByte)
    DIM b AS UByte
    FOR b = 0 TO BOMBS - 1
        IF bombY(b) THEN
            bombY(b) = bombY(b) + el * 3
            IF bombY(b) > 186 THEN
                bombY(b) = 0
                kit_spr_hide_xor(BOMB0 + b)
            ELSEIF kit_col_point(SHIP, bombX(b) + 3, bombY(b) + 2) THEN
                bombY(b) = 0
                kit_spr_hide_xor(BOMB0 + b)
                shipHit()
            ELSE
                kit_spr_move_xor(BOMB0 + b, bombX(b), bombY(b))
            END IF
        END IF
    NEXT b
END SUB

' The attract mode: follow the first bug and fire every 16 frames.
FUNCTION autoKeys() AS UByte
    DIM want AS Integer = 128
    DIM n, k AS UByte
    FOR n = 0 TO KIT_ACT_MAX - 1
        IF kit_act(n).type = TBUG THEN
            want = kit_act(n).x
            EXIT FOR
        END IF
    NEXT n
    IF want < shipX - 4 THEN k = k bOR KIT_IN_LEFT
    IF want > shipX + 4 THEN k = k bOR KIT_IN_RIGHT
    IF (ticks bAND 15) = 0 THEN k = k bOR KIT_IN_FIRE
    RETURN k
END FUNCTION

SUB moveShip(el AS UByte)
    DIM k, fire, d AS UByte
    k = kit_read_input()
    fire = kit_in_new bAND KIT_IN_FIRE
    IF k THEN autoplay = 0
    IF autoplay THEN
        k = autoKeys()
        fire = k bAND KIT_IN_FIRE
    END IF
    d = el * 2
    IF (k bAND KIT_IN_RIGHT) AND shipX < 246 THEN shipX = shipX + d
    IF (k bAND KIT_IN_LEFT) AND shipX > 10 THEN shipX = shipX - d
    IF fire AND shotY = 0 THEN
        shotX = shipX - 4
        shotY = 168
        kit_spr_move_xor(SHOT, shotX, shotY)
        kit_sfx_play(sfxShot, 0)
    END IF
    kit_spr_move(SHIP, shipX, 180)
    kit_act_target_x = shipX                ' (paths can aim at the ship)
    kit_act_target_y = 180
    IF hurt THEN
        IF hurt > el THEN
            hurt = hurt - el
        ELSE
            hurt = 0
        END IF
        IF hurt bAND 4 THEN
            kit_spr_ink(SHIP, KIT_INK_RED + KIT_BRIGHT)
        ELSE
            kit_spr_ink(SHIP, KIT_INK_WHITE + KIT_BRIGHT)
        END IF
    END IF
    IF hurt = 0 AND flying THEN
        IF kit_col_scan(SHIP, 1, KIT_ACT_MAX) <> $FF THEN shipHit()
    END IF
END SUB

SUB drawStars()
    DIM row, col, r AS UByte
    FOR row = 0 TO 23
        FOR col = 0 TO 31
            r = kit_rand()
            kit_bg_map(row, col) = 0
            IF row > 0 AND r < 10 THEN kit_bg_map(row, col) = TSTAR + (r bAND 1)
            IF row = 0 THEN
                kit_bg_attr(row, col) = KIT_INK_WHITE
            ELSEIF r bAND 1 THEN
                kit_bg_attr(row, col) = KIT_INK_BLUE + KIT_BRIGHT
            ELSE
                kit_bg_attr(row, col) = KIT_INK_WHITE
            END IF
        NEXT col
    NEXT row
END SUB

SUB newGame()
    DIM b, n AS UByte
    lives = 3
    score(0) = 0: score(1) = 0: score(2) = 0
    gameOver = 0
    hurt = 0
    waveNo = 0
    shipX = 128
    shotY = 0
    kit_spr_hide_xor(SHOT)
    FOR b = 0 TO BOMBS - 1
        bombY(b) = 0
        kit_spr_hide_xor(BOMB0 + b)
    NEXT b
    FOR n = 0 TO KIT_ACT_MAX - 1
        IF kit_act(n).type THEN kit_act_kill(n)
    NEXT n
    flying = 0
    kit_act_wave(wave)
    hudChanged()
END SUB

' Everything before the first game: the Kit, the screen, the sprites,
' the actors' handler.
SUB gameInit()
    DIM b AS UByte
    kit_init()
    kit_mirror()
    kit_input_init()
    kit_snd_init()
    kit_bg_init()
    kit_spr_clear()
    kit_srand($3A7C)
    drawStars()
    kit_cls(0)
    kit_bg_draw_rows(0, 24)
    kit_print_str("SCORE", 0, 0, KIT_INK_WHITE)
    kit_print_str("SHIPS", 23, 0, KIT_INK_WHITE)
    kit_copy_screen()
    kit_db_enable(1)                        ' double buffering on the 128K
    kit_fr_init(1)                          ' 50 frames a second
    kit_spr_view(0, 32, 8, 192)
    kit_spr_image_xor(SHOT, gfx_shot)
    FOR b = 0 TO BOMBS - 1
        kit_spr_image_xor(BOMB0 + b, gfx_bomb)
    NEXT b
    kit_spr_image(SHIP, gfx_ship)
    kit_spr_ink(SHIP, KIT_BRIGHT + KIT_INK_WHITE)
    kit_col_range(1, KIT_ACT_MAX)
    kit_act_init(@onActor)
END SUB

DIM el AS UByte

gameInit()
newGame()
DO
    el = kit_fr_update(3)                   ' frames since the last loop (1 when on time)
    kit_fr_begin()
    kit_spr_frame()                         ' draw the sprites
    IF hudDirty THEN
        hudDirty = hudDirty - 1
        drawHud(hudDirty bAND 1)
    END IF
    kit_db_end()
    IF flying THEN kit_col_update()         ' the hitboxes as drawn
    moveShip(el)
    moveShot(el)
    moveBombs(el)
    kit_act_update(el)                      ' the bugs fly
    kit_anim_tick(el)
    kit_pt_tick(el)
    IF flying = 0 AND kit_act_wave_at = 0 THEN
        waveNo = waveNo + 1
        kit_act_wave(wave)
    END IF
    IF gameOver AND (autoplay OR (kit_in_new bAND KIT_IN_FIRE)) THEN newGame()
    ticks = ticks + 1
LOOP
