' Skerry Post in BASIC: the island mail by air, on the Ferrite Game Kit
' (Kit 7). The same game as ../skerry/main.c, line for line, on the same
' assets: ../skerry/mirror.asm (the Kit's cells, flight and world modules
' and data.asm: the Tern, the view, the world's records), ../skerry/cold.asm
' (Kit 5's front end and its record, which names start, frame, auto_keys,
' game_over and score) and the same [kit] modules. The Kit flies the plane
' (a fixed 25 Hz step whatever the frame rate), draws the view in whole
' cells and the panel; this program is the game's rules. Records are read
' through their TYPEs (kit.bas, asm.bas: plane.v, isles(i).cx), text is
' constant strings. Design: ../skerry/README.md.
#include "kit.bas"
#include "asm.bas"

CONST ISLES AS UByte = 4
CONST PANEL AS UByte = KIT_INK_WHITE
CONST MSG_TIME AS UByte = 50     ' updates a message stays: 4 seconds
CONST HOP AS UByte = 50          ' a touchdown sooner after the lift-off (frames) is a hop
CONST RATE AS UByte = 4          ' frames an update (12.5 fps where it fits)
CONST POSTS AS UByte = 9         ' the landmarks (data.asm's posts)
CONST SEA AS UByte = $49         ' the sea's cells (view_colours)
CONST CREST AS UByte = $4F       ' a wave crest's: white on the sea's blue

' The messages (C's are pointers to the text; here a number, printed by
' showMsg as a constant string).
CONST MSG_NONE AS UByte = 0
CONST MSG_BLANK AS UByte = 1
CONST MSG_ON_BOARD AS UByte = 2
CONST MSG_CRASH_SEA AS UByte = 3
CONST MSG_CRASH AS UByte = 4
CONST MSG_DITCHED AS UByte = 5
CONST MSG_LANDED_ROUGH AS UByte = 6
CONST MSG_LANDED AS UByte = 7
CONST MSG_SMOOTH AS UByte = 8
CONST MSG_HARD AS UByte = 9
CONST MSG_UNTIDY AS UByte = 10
CONST MSG_THROTTLE AS UByte = 11

DIM plane AS kit_fl_state
DIM hz AS kit_sd_hz
DIM game_over AS UByte
DIM score(2) AS UByte
DIM autoplay AS UByte
DIM lives AS UByte
DIM target AS UByte              ' the island the post goes to
DIM landed_on AS UByte           ' the island last landed on ($FF: none)
DIM last_score AS UByte          ' the last landing's points
DIM ticks AS UInteger
DIM leg AS UInteger              ' updates since the post was taken on
DIM dirty AS UByte               ' the panel's text: screens still to print it on
DIM msg AS UByte                 ' the message (MSG_...)
DIM msg_t AS UByte               ' updates the message has left
DIM air AS UByte                 ' frames since the lift-off (at most 255)
DIM near(ISLES - 1) AS UByte     ' each island within 800 m (its bar and landmarks drawn)

' The panel's instruments (pn_inst): kind, col, row, width, ink, off, shown
DIM inst(5) AS kit_pn_inst => { _
    {0, 4, 17, 3, PANEL + KIT_BRIGHT, 0, $FFFF, $FFFF}, _
    {0, 13, 17, 4, PANEL + KIT_BRIGHT, 0, $FFFF, $FFFF}, _
    {0, 23, 17, 3, PANEL + KIT_BRIGHT, 0, $FFFF, $FFFF}, _
    {0, 11, 16, 9, KIT_INK_YELLOW + KIT_BRIGHT, 0, $FFFF, $FFFF}, _
    {0, 4, 19, 8, KIT_PAPER_GREEN + KIT_BRIGHT, KIT_PAPER_BLUE, $FFFF, $FFFF}, _
    {0, 26, 19, 5, KIT_PAPER_RED + KIT_INK_WHITE + KIT_BRIGHT, 0, $FFFF, $FFFF}}
CONST P_SPD AS UByte = 0
CONST P_ALT AS UByte = 1
CONST P_HDG AS UByte = 2
CONST P_TAPE AS UByte = 3
CONST P_THR AS UByte = 4
CONST P_STALL AS UByte = 5

' The plane's height (m: the u16.8's whole metres).
FUNCTION height() AS UInteger
    RETURN plane.h(1) bOR (CAST(UInteger, plane.h(2)) << 8)
END FUNCTION

' On Ness's strip at its threshold, facing north, the engine idle.
SUB spawn()
    kit_fl_init(@plane, @tern)
    plane.x(1) = 8000 bAND 255
    plane.x(2) = 8000 >> 8
    plane.y(1) = 7760 bAND 255
    plane.y(2) = 7760 >> 8
    leg = 0
END SUB

SUB say(m AS UByte)
    msg = m
    msg_t = MSG_TIME
    dirty = 2
END SUB

SUB add_points(p AS UByte)
    DIM v(2) AS UByte
    v(0) = 0
    v(1) = p / 100
    p = p MOD 100
    v(2) = ((p / 10) << 4) bOR (p MOD 10)
    kit_bcd_add(@score(2), @v(2), 3)
    dirty = 2
END SUB

SUB lose(m AS UByte)
    say(m)
    lives = lives - 1
    IF lives = 0 THEN
        game_over = 1
    ELSE
        spawn()
    END IF
END SUB

' A touchdown: on which strip, and how well; the post delivered if it is
' the right one (its points: the landing's and the time's).
SUB touchdown()
    DIM i, reason, isle AS UByte
    isle = $FF
    FOR i = 0 TO ISLES - 1
        IF kit_wd_runway(@plane, @runways(i)) THEN isle = i
    NEXT i
    IF plane.flags bAND KIT_FL_CRASH THEN
        IF isle = $FF THEN
            lose(MSG_CRASH_SEA)
        ELSE
            lose(MSG_CRASH)
        END IF
        RETURN
    END IF
    IF air < HOP THEN RETURN
    landed_on = isle
    IF landed_on = $FF THEN
        lose(MSG_DITCHED)
        RETURN
    END IF
    last_score = kit_fl_judge(@plane, reason)
    IF landed_on <> target THEN
        IF reason THEN
            say(MSG_LANDED_ROUGH)
        ELSE
            say(MSG_LANDED)
        END IF
        RETURN
    END IF
    add_points(last_score)
    IF leg < 1500 THEN
        add_points(100 - leg / 15)
    ELSE
        add_points(0)
    END IF
    IF reason = 0 THEN
        say(MSG_SMOOTH)
    ELSEIF reason = 1 THEN
        say(MSG_HARD)
    ELSE
        say(MSG_UNTIDY)
    END IF
    target = target + 1
    IF target = ISLES THEN target = 0
    leg = 0
END SUB

SUB labels()
    kit_print_str("SPD" + CHR$(KIT_TXT_AT) + CHR$(9) + CHR$(17) + "ALT" + CHR$(KIT_TXT_AT) + CHR$(19) + CHR$(17) + "HDG", 0, 17, PANEL)
    kit_print_str("THR" + CHR$(KIT_TXT_AT) + CHR$(14) + CHR$(19) + "TO" + CHR$(KIT_TXT_AT) + CHR$(26) + CHR$(19) + "STALL", 0, 19, PANEL)
    kit_print_str("SCORE" + CHR$(KIT_TXT_AT) + CHR$(16) + CHR$(21) + "PLANES", 0, 21, PANEL)
END SUB

' The screen: the panel's labels, both screens (sd_cells paints the
' view's cells every update).
SUB setup()
    DIM i AS UByte
    kit_cls(0)
    labels()
    kit_copy_screen()
    FOR i = 0 TO 5
        kit_pn_reset(@inst(i))
    NEXT i
END SUB

SUB showMsg()
    CONST MCOL AS UByte = 0
    CONST MROW AS UByte = 23
    CONST MINK AS UByte = KIT_INK_GREEN + KIT_BRIGHT
    IF msg = MSG_BLANK THEN
        kit_print_str("                               ", MCOL, MROW, MINK)
    ELSEIF msg = MSG_ON_BOARD THEN
        kit_print_str("THE POST IS ON BOARD          ", MCOL, MROW, MINK)
    ELSEIF msg = MSG_CRASH_SEA THEN
        kit_print_str("CRASHED INTO THE SEA        ", MCOL, MROW, MINK)
    ELSEIF msg = MSG_CRASH THEN
        kit_print_str("CRASHED: TOO HARD OR BANKED ", MCOL, MROW, MINK)
    ELSEIF msg = MSG_DITCHED THEN
        kit_print_str("DITCHED IN THE SEA          ", MCOL, MROW, MINK)
    ELSEIF msg = MSG_LANDED_ROUGH THEN
        kit_print_str("LANDED, NOT SMOOTHLY        ", MCOL, MROW, MINK)
    ELSEIF msg = MSG_LANDED THEN
        kit_print_str("LANDED                      ", MCOL, MROW, MINK)
    ELSEIF msg = MSG_SMOOTH THEN
        kit_print_str("POST DELIVERED: SMOOTH       ", MCOL, MROW, MINK)
    ELSEIF msg = MSG_HARD THEN
        kit_print_str("POST DELIVERED: HARD         ", MCOL, MROW, MINK)
    ELSEIF msg = MSG_UNTIDY THEN
        kit_print_str("POST DELIVERED: UNTIDY       ", MCOL, MROW, MINK)
    ELSEIF msg = MSG_THROTTLE THEN
        kit_print_str("FIRE WITH UP: THE THROTTLE   ", MCOL, MROW, MINK)
    END IF
END SUB

SUB draw_panel()
    kit_pn_digits(@inst(P_SPD), plane.v >> 7)
    kit_pn_digits(@inst(P_ALT), height())
    kit_pn_digits(@inst(P_HDG), ((plane.psi >> 8) * 45) >> 5)
    kit_pn_tape(@inst(P_TAPE), plane.psi >> 8, @compass(0))
    kit_pn_bar(@inst(P_THR), plane.thr)
    kit_pn_light(@inst(P_STALL), plane.flags bAND KIT_FL_STALL)
    IF msg_t THEN
        msg_t = msg_t - 1
        IF msg_t = 0 THEN
            msg = MSG_BLANK
            dirty = 2
        END IF
    END IF
    IF dirty THEN
        dirty = dirty - 1
        kit_print_str(@isle_names((target << 2) + (target << 1)), 17, 19, KIT_INK_YELLOW + KIT_BRIGHT)
        kit_print_bcd(@score(0), 3, 6, 21, KIT_INK_WHITE + KIT_BRIGHT)
        kit_print_u8(lives, 23, 21, KIT_INK_CYAN + KIT_BRIGHT)
        IF msg THEN showMsg()
    END IF
END SUB

' The attract mode's pilot (the front end's: its bits go in through
' in_force): the throttle open, the take-off at 30 m/s, a climb to 150 m
' that keeps the speed above 30 m/s, and a lazy circuit; the speed kept
' near 40 m/s.
FUNCTION auto_keys() AS UByte
    DIM vh, k AS UByte
    DIM alt AS UInteger
    vh = plane.v >> 8
    alt = height()
    k = 0
    IF plane.flags bAND KIT_FL_GROUND THEN
        IF plane.thr < 248 THEN RETURN KIT_IN_FIRE bOR KIT_IN_UP
        IF vh >= 30 AND plane.gam < 600 THEN RETURN KIT_IN_DOWN
        RETURN 0
    END IF
    IF vh < 30 THEN
        IF plane.gam > -300 THEN k = KIT_IN_UP
    ELSEIF alt < 120 THEN
        IF plane.gam < 500 THEN k = KIT_IN_DOWN
    ELSEIF alt > 180 THEN
        IF plane.gam > -400 THEN k = KIT_IN_UP
    ELSEIF plane.gam > 200 THEN
        k = KIT_IN_UP
    ELSEIF plane.gam < -200 THEN
        k = KIT_IN_DOWN
    ELSEIF vh > 44 AND plane.thr > 60 THEN
        k = KIT_IN_FIRE bOR KIT_IN_DOWN
    ELSEIF vh < 36 AND plane.thr < 240 THEN
        k = KIT_IN_FIRE bOR KIT_IN_UP
    END IF
    IF alt > 100 AND (ticks bAND 255) < 80 THEN k = k bOR KIT_IN_RIGHT
    RETURN k
END FUNCTION

' The front end (games/kit/front.asm; the record is skerry_game in
' ../skerry/cold.asm) calls these. A new game: mode 1 is the attract mode
' (the pilot flies), 0 a player's.
SUB start(mode AS UByte)
    autoplay = mode
    setup()
    lives = 3
    score(0) = 0
    score(1) = 0
    score(2) = 0
    game_over = 0
    target = 1
    landed_on = $FF
    ticks = 0
    say(MSG_ON_BOARD)
    air = 0
    spawn()
END SUB

' How far island i is (m, the larger of east and north): the detail drawn
' goes by it (the strip within 1500 m, its bar and landmarks within 800 m,
' the island's six sides within 1500 m, else four).
FUNCTION far(i AS UByte) AS UInteger
    DIM x, y, dx, dy AS UInteger
    x = plane.x(1) bOR (CAST(UInteger, plane.x(2)) << 8)
    y = plane.y(1) bOR (CAST(UInteger, plane.y(2)) << 8)
    IF x > isles(i).cx THEN dx = x - isles(i).cx ELSE dx = isles(i).cx - x
    IF y > isles(i).cy THEN dy = y - isles(i).cy ELSE dy = isles(i).cy - y
    IF dx > dy THEN RETURN dx
    RETURN dy
END FUNCTION

' One update (el: the frames since the last): the picture of the last
' step on the hidden screen, then the controls and the steps.
SUB frame(el AS UByte)
    DIM i, ev AS UByte
    DIM d AS UInteger
    kit_fr_begin()
    kit_fl_camera(@plane, @hz, @sea_view)
    kit_sd_cells(@hz, @view_colours(0))
    FOR i = 0 TO ISLES - 1
        d = far(i)
        IF d < 1500 THEN
            kit_wd_ground(@isles(i))
            kit_wd_ground(@strips(i))
        ELSE
            kit_wd_ground(@shapes(i))
        END IF
        near(i) = 0
        IF d < 800 THEN
            kit_wd_ground(@bars(i))
            near(i) = 1
        END IF
    NEXT i
    FOR i = 0 TO POSTS - 1
        IF near(post_isle(i)) THEN kit_wd_post(@posts(i))
    NEXT i
    IF (plane.flags bAND KIT_FL_GROUND) = 0 THEN kit_wd_waves(SEA, CREST)   ' (on a strip the sea is a line)
    draw_panel()
    kit_db_end()
    kit_fl_controls(@plane, kit_in_now, kit_in_new)
    ev = kit_fl_run(@plane, el)
    IF ev bAND KIT_FL_EV_LIFT THEN air = 0
    IF ev bAND KIT_FL_EV_TOUCH THEN touchdown()
    IF (plane.flags bAND KIT_FL_GROUND) = 0 THEN
        IF air < 255 - 16 THEN
            air = air + el
        ELSE
            air = 255
        END IF
    ELSEIF msg_t = 0 AND plane.v < 256 AND plane.thr < 8 AND (ticks bAND 63) = 0 THEN
        say(MSG_THROTTLE)            ' (stopped: how to go)
    END IF
    ticks = ticks + 1
    leg = leg + 1
END SUB

' Everything before the first page: the Kit, the view's tables and view,
' the hi-scores; then the front end, for ever.
kit_init()
kit_sav_init()
kit_mirror()
kit_input_init()
kit_snd_init()
kit_mx_init()
kit_gx_init()
kit_sd_init()                    ' (sd_cpoly's edge masks)
kit_sd_view(@view_box(0))
kit_db_enable(1)
kit_fr_init(RATE)
kit_hs_init(@skerry_best)
kit_fe_run(@skerry_game)
