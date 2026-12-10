#include "asm.bas"
#include "../basic-support/input.bas"
' A pane filters one planting band. The frame rotates over all ten
' bands at once. Each row beneath the roof shifts the desired spectrum.
DIM pane(9),wantedHue(9),roofX,sun,attempts,bedsReady AS UByte
FUNCTION transmitted(glass AS UByte, rowNo AS UByte, angle AS UByte) AS UByte
    RETURN (glass+rowNo+angle) MOD 3
END FUNCTION
SUB setupRound
    DIM x AS UByte
    roofX=0: sun=0: attempts=3
    FOR x=0 TO 9
        wantedHue(x)=(x+stage+(x/3)) MOD 3
        pane(x)=(wantedHue(x)+2) MOD 3
    NEXT x
    pane(stage)=(pane(stage)+1) MOD 3
    IF stage>1 THEN pane(8)=(pane(8)+2) MOD 3
    IF stage=3 THEN pane(4)=(pane(4)+1) MOD 3
END SUB
SUB drawBoard
    DIM x,y,light,need,col AS UByte
    bedsReady=0
    FOR x=0 TO 9
        col=66+pane(x)
        IF x=roofX THEN col=col+8
        ink_tile(8,2+x*3,3,col)
        ink_tile(9,2+x*3,5,66+wantedHue(x))
        FOR y=0 TO 7
            light=transmitted(pane(x),y,sun)
            ' The row shifts both hues equally. One aligned pane therefore
            ' counts all eight beds in its column towards the target of 80.
            need=(wantedHue(x)+y) MOD 3
            IF light=need THEN
                bedsReady=bedsReady+1
                ink_tile(5+(y MOD 3),2+x*3,7+y,66+light)
            ELSE
                ink_tile(4,2+x*3,7+y,66+light)
            END IF
        NEXT y
    NEXT x
    ink_line(10,1,16,69): ink_digit(sun,6,16,70)
    ink_line(11,10,16,69): ink_digit(attempts,21,16,70)
    ink_line(12,1,18,69): numberAt(bedsReady,17,18,71)
END SUB
SUB tickGame
    IF fresh=0 THEN RETURN
    IF fresh bAND RIGHT_KEY THEN roofX=(roofX+1) MOD 10
    IF fresh bAND LEFT_KEY THEN roofX=(roofX+9) MOD 10
    IF fresh bAND UP_KEY THEN pane(roofX)=(pane(roofX)+1) MOD 3
    IF fresh bAND DOWN_KEY THEN sun=(sun+1) MOD 3
    drawBoard()
    IF fresh bAND FIRE_KEY THEN
        IF bedsReady=80 THEN
            outcome=1: ink_chime(38)
        ELSE
            attempts=attempts-1: ink_chime(8)
            IF attempts=0 THEN outcome=2
        END IF
    END IF
END SUB
#include "../basic-support/session.bas"
