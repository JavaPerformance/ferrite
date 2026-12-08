' A flick-screen platformer from Kit 4's demo, Rooms (games/rooms), in
' compiled BASIC: the same game as the C version of this template.
'
' Pip climbs an old observatory looking for the sparks that went out:
' 24 rooms on the 128K (12 of them packed in RAM bank 1), the 12 rooms
' of the 48K's world in main memory. The world is gfx/world.zxa (the
' graphics studio's map editor); the Kit does the rest:
'
'   map.asm   rooms (kit_room_load unpacks one, kit_room_show draws it at
'             one flip), exits per machine, spawns, items that stay
'             taken, tile flags (kit_map_at), animated tiles (kit_map_anim)
'   plat.asm  the physics: variable jump, coyote time, slopes, ladders,
'             moving platforms that carry (kit_pf_step, kit_pf_plats_move)
'   bank.asm  the rooms as resources (kit_bk_table: ZX0 from a bank or
'             from main memory)
'
' The game here: leaving the room by an edge, the sparks, the enemies
' (crawlers walk, bats fly up and down), lives, the HUD, the attract
' mode's player (auto_input). The front end is Kit 5's (front.asm: the
' title, menus, hi-scores, the attract mode replaying the last game);
' its record, rooms_game in cold.asm, names start, frame, auto_input,
' title, game_over and score below.
#include "kit.bas"
#include "asm.bas"

' Sprite slots.
CONST PIP AS UByte = 0
CONST ENEMY0 AS UByte = 1
CONST ENEMIES AS UByte = 3
CONST LIFT0 AS UByte = 4
CONST LIFTS AS UByte = 2

' Entity types (world.zxa's `type` lines); bit 7: an item.
CONST TSPARK AS UByte = 1
CONST TCRAWLER AS UByte = 2
CONST TBAT AS UByte = 3
CONST TLIFT AS UByte = 4
CONST TELEV AS UByte = 5
CONST ITEM AS UByte = $80

' The spark's tile (world.zxa's tile 13) as a glyph.
CONST SPARKTILE AS UByte = 13
CONST SPARKATTR AS UByte = KIT_BRIGHT + KIT_INK_YELLOW
CONST SPARKSMAX AS UByte = 6

CONST HUDATTR AS UByte = KIT_BRIGHT + KIT_INK_WHITE
CONST TOP AS UByte = KIT_MAP_TOP * 8      ' the map's first pixel row
CONST HEIGHT AS UByte = 192 - TOP

DIM pip AS kit_pf_body
DIM roomIn AS UByte             ' the room Pip came into, and where: a life lost
DIM inX, inY AS Integer         ' starts there again
DIM lives, got, total, dead, won AS UByte
DIM game_over AS UByte          ' the front end waits, then the hi-scores
DIM score(0) AS UByte           ' the sparks taken, packed BCD (the hi-scores)
DIM tick AS UByte               ' frames played (the enemies' and autopilot's beat)
DIM facing AS UByte             ' 0 right, 1 left
DIM pose AS UByte               ' the frame shown
DIM autoplay, autoLeft, autoBits, autoDir AS UByte
DIM hudParts AS UByte           ' parts of the HUD to draw (1 counts, 2 the name)
DIM hudLeft AS UByte            ' frames to draw them on (both screens: 2)
DIM roomChanges AS UInteger
DIM lastChange AS UByte         ' frames the last room change took

' The sparks in this room: their cell, item bit and what they cover.
DIM spN AS UByte
DIM spCol(SPARKSMAX - 1), spRow(SPARKSMAX - 1), spBit(SPARKSMAX - 1) AS UByte
DIM spGlyph(SPARKSMAX - 1), spAttr(SPARKSMAX - 1) AS UByte

' Enemies: crawlers patrol left and right, bats up and down. enV is the
' place that changes (x for a crawler, y for a bat).
DIM enType(ENEMIES - 1) AS UByte
DIM enX(ENEMIES - 1), enY(ENEMIES - 1) AS Integer
DIM enLo(ENEMIES - 1), enHi(ENEMIES - 1) AS Integer
DIM enDir(ENEMIES - 1) AS Byte

DIM one(0) AS UByte => {1}

SUB hud(parts AS UByte)
    hudParts = hudParts bOR parts
    hudLeft = 2
END SUB

SUB placeSparks()
    DIM i, col, row AS UByte
    spN = 0
    FOR i = 0 TO kit_room_nspawn - 1
        IF kit_room_spawns(i).type = (ITEM bOR TSPARK) AND spN < SPARKSMAX THEN
            col = kit_room_spawns(i).x / 8
            row = kit_room_spawns(i).y / 8
            spCol(spN) = col
            spRow(spN) = row
            spBit(spN) = kit_room_spawns(i).param
            spGlyph(spN) = kit_bg_map(row, col)
            spAttr(spN) = kit_bg_attr(row, col)
            kit_bg_map(row, col) = map_world.glyph0 + SPARKTILE
            kit_bg_attr(row, col) = SPARKATTR
            spN = spN + 1
        END IF
    NEXT i
END SUB

SUB placeThings()
    DIM i, t, e, l AS UByte
    FOR i = 0 TO kit_room_nspawn - 1
        t = kit_room_spawns(i).type
        IF (t = TCRAWLER OR t = TBAT) AND e < ENEMIES THEN
            enType(e) = t
            enX(e) = kit_room_spawns(i).x
            enY(e) = kit_room_spawns(i).y
            IF t = TCRAWLER THEN
                enLo(e) = enX(e)
                kit_spr_image(ENEMY0 + e, gfx_crawler_a)
                kit_spr_ink(ENEMY0 + e, KIT_BRIGHT + KIT_INK_GREEN)
            ELSE
                enLo(e) = enY(e)
                kit_spr_image(ENEMY0 + e, gfx_bat_a)
                kit_spr_ink(ENEMY0 + e, KIT_BRIGHT + KIT_INK_MAGENTA)
            END IF
            enHi(e) = enLo(e) + kit_room_spawns(i).param
            enDir(e) = 1
            e = e + 1
        ELSEIF (t = TLIFT OR t = TELEV) AND l < LIFTS THEN
            kit_pf_plats(l).x = kit_room_spawns(i).x
            kit_pf_plats(l).y = kit_room_spawns(i).y
            kit_pf_plats(l).w = 16
            kit_pf_plats(l).dx = 0
            kit_pf_plats(l).dy = 0
            IF t = TLIFT THEN
                kit_pf_plats(l).dx = 1          ' a lift goes left and right
                kit_pf_plats(l).lo = kit_room_spawns(i).x
            ELSE
                kit_pf_plats(l).dy = 1          ' an elevator up and down
                kit_pf_plats(l).lo = kit_room_spawns(i).y
            END IF
            kit_pf_plats(l).hi = kit_pf_plats(l).lo + kit_room_spawns(i).param
            kit_pf_plats(l).rate = 2
            kit_pf_plats(l).time = 1
            kit_pf_plats(l).moved = 0
            kit_spr_image(LIFT0 + l, gfx_lift)
            kit_spr_ink(LIFT0 + l, KIT_BRIGHT + KIT_INK_YELLOW)
            kit_spr_move(LIFT0 + l, kit_pf_plats(l).x, kit_pf_plats(l).y)
            l = l + 1
        END IF
    NEXT i
    FOR i = e TO ENEMIES - 1
        enType(i) = 0
        kit_spr_hide(ENEMY0 + i)
    NEXT i
    FOR i = l TO LIFTS - 1
        kit_spr_hide(LIFT0 + i)
    NEXT i
    kit_pf_nplat = l
END SUB

' Into room r (Pip already where it comes in).
SUB enter(r AS UByte)
    DIM t0 AS UInteger
    t0 = kit_frames
    IF kit_room_load(r) = 0 THEN RETURN
    placeSparks()
    placeThings()
    kit_border = kit_room_border
    kit_room_show()
    lastChange = kit_frames - t0
    roomChanges = roomChanges + 1
    roomIn = r
    inX = pip.x
    inY = pip.y
    pip.ride = 0
    hud(3)
END SUB

' Leaving by an edge: the room that way, Pip at the other side of it
' (as the studio's reachability check does it: the body's centre).
SUB edges()
    DIM cx, cy AS Integer
    DIM dir, toRoom AS UByte
    cx = pip.x + 4
    cy = pip.y + 7
    IF cx < 0 THEN
        dir = KIT_MAP_LEFT
    ELSEIF cx >= 256 THEN
        dir = KIT_MAP_RIGHT
    ELSEIF cy < TOP THEN
        dir = KIT_MAP_UP
    ELSEIF cy >= 192 THEN
        dir = KIT_MAP_DOWN
    ELSE
        RETURN
    END IF
    toRoom = kit_room_exits(dir)
    IF toRoom = KIT_MAP_NONE THEN
        ' A closed way out: a wall.
        IF dir = KIT_MAP_LEFT THEN
            pip.x = -4
            pip.vx = 0
        ELSEIF dir = KIT_MAP_RIGHT THEN
            pip.x = 251
            pip.vx = 0
        ELSEIF dir = KIT_MAP_UP THEN
            pip.y = TOP - 7
            pip.vy = 0
        ELSE
            pip.y = 184
            pip.vy = 0
        END IF
        RETURN
    END IF
    IF dir = KIT_MAP_LEFT THEN
        pip.x = pip.x + 256
    ELSEIF dir = KIT_MAP_RIGHT THEN
        pip.x = pip.x - 256
    ELSEIF dir = KIT_MAP_UP THEN
        pip.y = pip.y + HEIGHT
    ELSE
        pip.y = pip.y - HEIGHT
    END IF
    enter(toRoom)
END SUB

SUB putPip(x AS Integer, y AS Integer)
    pip.x = x
    pip.y = y
    pip.vx = 0
    pip.vy = 0
    pip.flags = 0
    pip.coyote = 0
    pip.ride = 0
    pip.hit = 0
    pip.w = 8
    pip.h = 14
END SUB

SUB newGame()
    kit_map_init(map_world)     ' (the tile animations from their start)
    kit_map_clear()
    lives = 3
    got = 0
    score(0) = 0
    dead = 0
    won = 0
    game_over = 0
    tick = 0
    autoLeft = 0
    autoBits = 0
    autoDir = 0
    IF kit_machine THEN
        total = map_world.items
    ELSE
        total = map_world.items48
    END IF
    facing = 0
    ' (all of Pip's body, its sub-pixel parts too, which putPip leaves:
    ' a replay starts as its game did)
    pip._pad0 = 0
    pip._pad3 = 0
    putPip(map_world.start_x, map_world.start_y)
    enter(map_world.start_room)
    hud(3)
END SUB

' The attract mode's player (the front end's pilot: its bits go in
' through in_force): a way to go, held a while; jumps, and up or down
' ladders it meets; turns round at walls now and then.
FUNCTION auto_input() AS UByte
    DIM r AS UByte
    IF (pip.flags bAND KIT_PF_WALL) AND (tick bAND 7) = 0 THEN
        autoDir = autoDir bXOR (KIT_IN_LEFT bOR KIT_IN_RIGHT)
        autoLeft = 0
    END IF
    IF autoLeft = 0 THEN
        r = kit_rand()
        autoLeft = 16 + (r bAND 63)
        IF (r bAND $E0) = $E0 OR autoDir = 0 THEN
            IF r bAND $10 THEN
                autoDir = KIT_IN_LEFT
            ELSE
                autoDir = KIT_IN_RIGHT
            END IF
        END IF
        autoBits = autoDir
        r = kit_rand() bAND 7
        IF r < 4 THEN autoBits = autoBits bOR KIT_IN_FIRE
        IF (kit_map_at(pip.x + 4, pip.y + 7) bAND KIT_MAP_LADDER) OR (kit_map_at(pip.x + 4, pip.y + 14) bAND KIT_MAP_LADDER) THEN
            IF r bAND 4 THEN
                IF r bAND 1 THEN
                    autoBits = KIT_IN_UP
                ELSE
                    autoBits = KIT_IN_DOWN
                END IF
            END IF
        END IF
    END IF
    autoLeft = autoLeft - 1
    ' (a climb goes on to the ladder's end)
    IF (pip.flags bAND KIT_PF_CLIMB) AND (autoBits bAND (KIT_IN_UP bOR KIT_IN_DOWN)) THEN autoLeft = autoLeft + 1
    RETURN autoBits
END FUNCTION

FUNCTION touches(x AS Integer, y AS Integer, w AS UByte, h AS UByte) AS UByte
    RETURN pip.x < x + w AND pip.x + 8 > x AND pip.y < y + h AND pip.y + 14 > y
END FUNCTION

SUB takeSparks()
    DIM i AS UByte
    FOR i = 0 TO spN - 1
        IF spBit(i) <> $FF THEN
            IF touches(spCol(i) * 8, spRow(i) * 8, 8, 8) THEN
                kit_map_take(spBit(i))
                spBit(i) = $FF
                kit_bg_set_glyph(spGlyph(i), spCol(i), spRow(i))
                kit_bg_set_attr(spAttr(i), spCol(i), spRow(i))
                got = got + 1
                kit_bcd_add(score, one, 1)
                hud(1)
                IF got = total THEN
                    won = 1
                    game_over = 1
                    hud(2)
                END IF
            END IF
        END IF
    NEXT i
END SUB

SUB moveEnemies(el AS UByte)
    DIM i, k, odd AS UByte
    DIM v AS Integer
    FOR i = 0 TO ENEMIES - 1
        IF enType(i) THEN
            IF enType(i) = TCRAWLER THEN v = enX(i) ELSE v = enY(i)
            FOR k = 1 TO el
                IF (tick bAND 1) = 0 OR enType(i) = TBAT THEN v = v + enDir(i)
                IF v <= enLo(i) THEN
                    enDir(i) = 1
                ELSEIF v >= enHi(i) THEN
                    enDir(i) = -1
                END IF
            NEXT k
            odd = (v >> 2) bAND 1
            IF enType(i) = TCRAWLER THEN
                enX(i) = v
                IF enDir(i) > 0 THEN
                    IF odd THEN kit_spr_image(ENEMY0 + i, gfx_crawler_b) ELSE kit_spr_image(ENEMY0 + i, gfx_crawler_a)
                ELSE
                    IF odd THEN kit_spr_image(ENEMY0 + i, gfx_crawler_b_l) ELSE kit_spr_image(ENEMY0 + i, gfx_crawler_a_l)
                END IF
            ELSE
                enY(i) = v
                IF odd THEN kit_spr_image(ENEMY0 + i, gfx_bat_b) ELSE kit_spr_image(ENEMY0 + i, gfx_bat_a)
            END IF
            kit_spr_move(ENEMY0 + i, enX(i), enY(i))
            IF dead = 0 AND touches(enX(i), enY(i) + 2, 8, 6) THEN dead = 1
        END IF
    NEXT i
END SUB

' Pip's frame p (0-4 facing right, 5-9 the same facing left).
SUB pipImage(p AS UByte)
    IF p = 0 THEN kit_spr_image(PIP, gfx_pip_stand)
    IF p = 1 THEN kit_spr_image(PIP, gfx_pip_walk1)
    IF p = 2 THEN kit_spr_image(PIP, gfx_pip_walk2)
    IF p = 3 THEN kit_spr_image(PIP, gfx_pip_jump)
    IF p = 4 THEN kit_spr_image(PIP, gfx_pip_climb)
    IF p = 5 THEN kit_spr_image(PIP, gfx_pip_stand_l)
    IF p = 6 THEN kit_spr_image(PIP, gfx_pip_walk1_l)
    IF p = 7 THEN kit_spr_image(PIP, gfx_pip_walk2_l)
    IF p = 8 THEN kit_spr_image(PIP, gfx_pip_jump_l)
    IF p = 9 THEN kit_spr_image(PIP, gfx_pip_climb_l)
END SUB

SUB showPip()
    DIM p, s AS UByte
    IF pip.flags bAND KIT_PF_CLIMB THEN
        p = 4
        facing = (pip.y >> 3) bAND 1
    ELSEIF (pip.flags bAND KIT_PF_GROUND) = 0 THEN
        p = 3
    ELSEIF pip.vx <> 0 THEN
        s = (pip.x >> 3) bAND 3
        IF s = 1 THEN
            p = 1
        ELSEIF s = 3 THEN
            p = 2
        END IF
    END IF
    IF pip.vx > 0 THEN
        facing = 0
    ELSEIF pip.vx < 0 THEN
        facing = 1
    END IF
    IF facing THEN p = p + 5
    IF p <> pose THEN
        pose = p
        pipImage(p)
    END IF
    kit_spr_move(PIP, pip.x, pip.y)
END SUB

' The HUD: row 0 the sparks and lives, row 1 the room's name. Each part
' is drawn on two frames running (both screens of the 128K's double
' buffer).
SUB drawHud(part AS UByte)
    IF part bAND 1 THEN
        kit_print_u8(got, 7, 0, SPARKATTR)
        kit_print_str("/", 10, 0, HUDATTR)
        kit_print_u8(total, 11, 0, HUDATTR)
        kit_print_glyph(48 + lives, 30, 0, HUDATTR)
    END IF
    IF part bAND 2 THEN
        kit_clear_rect(0, 1, 32, 1)
        kit_print_str(map_world_names(kit_room_cur), 1, 1, KIT_BRIGHT + KIT_INK_CYAN)
        IF autoplay THEN kit_print_str("PRESS A KEY", 20, 1, KIT_INK_YELLOW)
        IF dead AND lives = 0 THEN kit_print_str("GAME OVER  ", 20, 1, KIT_BRIGHT + KIT_INK_RED)
        IF won THEN kit_print_str("ALL SPARKS!", 20, 1, KIT_BRIGHT + KIT_INK_YELLOW)
    END IF
END SUB

SUB loseLife()
    kit_border = KIT_INK_RED
    IF lives THEN lives = lives - 1
    hud(3)
    IF lives = 0 THEN
        game_over = 1
        RETURN
    END IF
    putPip(inX, inY)
    dead = 0
    kit_border = kit_room_border
END SUB

' A game's screen: the HUD's labels on both screens, the sprites.
SUB setup()
    kit_spr_clear()
    kit_cls(0)
    kit_print_str("SPARKS", 0, 0, HUDATTR)
    kit_print_str("LIVES", 24, 0, HUDATTR)
    kit_copy_screen()
    kit_spr_image(PIP, gfx_pip_stand)
    kit_spr_ink(PIP, KIT_BRIGHT + KIT_INK_WHITE)
    pose = 0
END SUB

' The front end calls these (its record, rooms_game, is in cold.asm).
' A new game: mode 1 the attract mode's (the autopilot plays, always
' from the same seed), 0 a player's.
SUB start(mode AS UByte)
    autoplay = mode
    IF mode THEN kit_srand($2B7D)
    setup()
    newGame()
END SUB

' The title page's top: the name, Pip and a spark.
SUB title()
    kit_print_str("R  O  O  M  S", 9, 2, KIT_BRIGHT + KIT_INK_CYAN)
    kit_print_str("PIP LOOKS FOR THE SPARKS", 4, 5, KIT_INK_WHITE)
    kit_print_str("THAT WENT OUT", 9, 6, KIT_INK_WHITE)
END SUB

' One update of the game (el: the frames since the last).
SUB frame(el AS UByte)
    DIM k, i, keys AS UByte
    kit_fr_begin()
    kit_spr_frame()
    IF hudLeft THEN
        drawHud(hudParts)
        hudLeft = hudLeft - 1
        IF hudLeft = 0 THEN hudParts = 0
    END IF
    kit_db_end()
    IF game_over THEN RETURN    ' (the front end goes on a while: GAME OVER shown)
    keys = kit_in_now
    FOR k = 1 TO el
        kit_pf_plats_move()
        kit_pf_step(pip, keys)
    NEXT k
    FOR i = 1 TO kit_pf_nplat
        kit_spr_move(LIFT0 + i - 1, kit_pf_plats(i - 1).x, kit_pf_plats(i - 1).y)
    NEXT i
    IF pip.hit bAND KIT_MAP_HAZARD THEN dead = 1
    takeSparks()
    moveEnemies(el)
    showPip()
    kit_map_anim(el)
    tick = tick + el
    IF dead THEN
        loseLife()
        RETURN
    END IF
    edges()
END SUB

' Everything before the first page; then the front end, for ever.
kit_init()
kit_sav_init()
kit_mirror()
kit_input_init()
kit_bg_init()
kit_srand($2B7D)
kit_bk_table(BK_RES)
kit_map_init(map_world)
kit_pf_init(map_world_phys)
setup()
kit_db_enable(1)
kit_fr_init(1)
kit_spr_view(0, 32, TOP, 192)
kit_hs_init(rooms_best)
kit_fe_run(rooms_game)
