#include "asm.bas"
#include "../basic-support/input.bas"
' Six lanterns draw eight moths through a row of cottages. At each bell
' the selected lantern may be turned once. The bright sign under each
' cottage states which shutter keeps the flock on the high, safe path.
DIM lure(5), alive(7), mothY(7) AS UByte
DIM selectedLamp, flying, journey, bellLock, landed AS UByte
FUNCTION safeShutter(which AS UByte, season AS UByte) AS UByte
    RETURN (which + season) MOD 2
END FUNCTION
SUB setupRound
    DIM i AS UByte
    selectedLamp=0: flying=0: journey=0: bellLock=0: landed=8
    FOR i=0 TO 5
        lure(i)=0
    NEXT i
    FOR i=0 TO 7
        alive(i)=1: mothY(i)=3+(i MOD 4)
    NEXT i
END SUB
SUB lamps
    DIM i, colour AS UByte
    FOR i=0 TO 5
        colour=70
        IF i=selectedLamp THEN colour=88
        ink_tile(2+lure(i),3+i*4,12,colour)
        ink_tile(6+safeShutter(i,stage),3+i*4,14,69)
    NEXT i
END SUB
SUB drawBoard
    DIM i AS UByte
    lamps()
    FOR i=0 TO 7
        IF alive(i) THEN ink_tile(4,1+journey+(i MOD 2),mothY(i)+(i/4)*3,71)
    NEXT i
    ink_line(10,1,17,69)
    numberAt(landed,19,17,70)
END SUB
SUB tickGame
    DIM i,pole,oldX AS UByte
    IF fresh bAND LEFT_KEY THEN selectedLamp=(selectedLamp+5) MOD 6: lamps()
    IF fresh bAND RIGHT_KEY THEN selectedLamp=(selectedLamp+1) MOD 6: lamps()
    IF fresh bAND FIRE_KEY THEN
        IF bellLock=0 THEN lure(selectedLamp)=1-lure(selectedLamp): lamps(): bellLock=flying
    END IF
    IF fresh bAND UP_KEY THEN flying=1
    IF flying=0 THEN RETURN
    ticks=ticks+1
    IF (ticks MOD 4)<>0 THEN RETURN
    oldX=journey
    FOR i=0 TO 7
        ink_tile(0,1+oldX+(i MOD 2),mothY(i)+(i/4)*3,7)
    NEXT i
    journey=journey+1
    ' The first shutter is reached at journey 4, the sixth at 24.
    ' Reaching one starts a new interval in which the player may turn a lamp.
    IF (journey MOD 4)=0 THEN
        pole=(journey/4)-1
        IF lure(pole)<>safeShutter(pole,stage) THEN
            FOR i=0 TO 7
                IF alive(i) AND ((i+pole) MOD 3)=0 THEN alive(i)=0: landed=landed-1
            NEXT i
        END IF
        bellLock=0
    END IF
    IF landed<6 THEN outcome=2: RETURN
    IF journey>=24 THEN outcome=1: RETURN
    drawBoard()
END SUB
#include "../basic-support/session.bas"
