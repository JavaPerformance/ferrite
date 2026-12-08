' Gauges and a status display on the Ferrite Game Kit, built the way
' Gauges (games/gauges) is: each instrument is a task of the frame
' scheduler with its own rate, so no frame draws everything at once.
'   the dial's needle   every frame (only when it moved)
'   the bar gauge       every 2nd frame
'   the readout         every 5th frame
'   the clock           every 25th frame
' What they show, speed, rises and falls by itself; change how in
' update and save: live reload puts it into the running program.
#include "kit.bas"

CONST DIALX AS UByte = 72                 ' the dial's centre and radius (pixels)
CONST DIALY AS UByte = 100
CONST DIALR AS UByte = 44
CONST BARCOL AS UByte = 16                ' the bar gauge: 16 cells from column 16, row 9
CONST BARROW AS UByte = 9

DIM speed AS UByte                        ' what the gauges show, 0-255
DIM seconds AS UInteger                   ' the clock
DIM ticks AS UInteger                     ' main loop iterations (the tests read it)
DIM phase AS UByte                        ' where speed is in its swing
DIM needleX AS UByte = DIALX              ' the needle's end as drawn
DIM needleY AS UByte = DIALY
DIM barDrawn AS UByte = 255               ' the bar's cells as drawn
DIM frames AS UByte                       ' frames into this second
DIM task AS UInteger

' What the gauges show: here a swing up and down (the Kit's sine).
SUB update(el AS UByte)
    phase = phase + el
    speed = 128 + kit_mx_sin(phase)
END SUB

' Every frame: the needle, XORed off and on again when it moved. Its end:
' from the lower left (0) round to the lower right (255), three quarters
' of a turn (256 is a whole turn).
SUB dialTask(el AS UByte)
    DIM angle, x, y AS UByte
    update(el)
    angle = 160 - CAST(UByte, (CAST(UInteger, speed) * 3) / 4)
    x = DIALX + CAST(Byte, kit_mx_mul8s(kit_mx_cos(angle), DIALR - 6) / 128)
    y = DIALY - CAST(Byte, kit_mx_mul8s(kit_mx_sin(angle), DIALR - 6) / 128)
    IF x = needleX AND y = needleY THEN RETURN
    kit_gx_line(DIALX * 256 + DIALY, needleX * 256 + needleY)    ' off
    kit_gx_line(DIALX * 256 + DIALY, x * 256 + y)                ' on
    needleX = x
    needleY = y
END SUB

' Every 2nd frame: the bar, one cell for each 16, green, yellow, red.
SUB barTask(el AS UByte)
    DIM cells, colour AS UByte
    cells = speed / 16
    IF cells = barDrawn THEN RETURN
    barDrawn = cells
    colour = KIT_PAPER_GREEN
    IF cells >= 10 THEN colour = KIT_PAPER_YELLOW
    IF cells >= 13 THEN colour = KIT_PAPER_RED
    IF cells > 0 THEN kit_fill_attr(BARCOL, BARROW, cells, 2, colour + KIT_BRIGHT)
    IF cells < 16 THEN kit_fill_attr(BARCOL + cells, BARROW, 16 - cells, 2, KIT_PAPER_BLUE)
END SUB

' Every 5th frame: the number.
SUB readoutTask(el AS UByte)
    kit_print_u8(speed, BARCOL + 6, BARROW + 3, KIT_BRIGHT + KIT_INK_WHITE)
END SUB

' Every 25th frame: the clock, minutes and seconds.
SUB clockTask(el AS UByte)
    frames = frames + el * 25
    WHILE frames >= 50
        frames = frames - 50
        seconds = seconds + 1
    END WHILE
    kit_print_u8(seconds / 60, BARCOL + 5, BARROW + 8, KIT_INK_CYAN)
    kit_print_u8(seconds MOD 60, BARCOL + 9, BARROW + 8, KIT_INK_CYAN)
END SUB

kit_init()                                ' the machine, interrupts, the frame counter
kit_mx_init()                             ' the maths tables (sines)
kit_gx_init()                             ' the pixel tables
kit_cls(KIT_INK_WHITE)
kit_print_str("GAUGES AND HUD", 9, 0, KIT_BRIGHT + KIT_INK_YELLOW)
kit_print_str("SPEED", BARCOL, BARROW - 2, KIT_INK_WHITE)
kit_print_str("NOW", BARCOL, BARROW + 3, KIT_INK_WHITE)
kit_print_str("TIME    :", BARCOL, BARROW + 8, KIT_INK_WHITE)
kit_gx_set_mode(0)                        ' OR: the dial's rim and centre
kit_gx_circle(DIALX * 256 + DIALY, DIALR)
kit_gx_circle(DIALX * 256 + DIALY, 3)
kit_gx_set_mode(1)                        ' XOR: the needle comes off by drawing it again
kit_fr_init(1)                            ' 50 updates a second
kit_fr_tasks_init()
task = kit_fr_task_add(@dialTask, 1, 0)
task = kit_fr_task_add(@barTask, 2, 1)
task = kit_fr_task_add(@readoutTask, 5, 3)
task = kit_fr_task_add(@clockTask, 25, 2)
DO
    kit_fr_tasks(kit_fr_update(4))        ' wait for the frame, run what is due
    ticks = ticks + 1
LOOP
