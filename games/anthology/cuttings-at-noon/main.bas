#define USE_KIT
#include "kit.bas"
#include "asm.bas"
#include "../basic-support/input.bas"
' The garden has twelve columns and ten rows. Each colour of sap walks
' through the real joints. A fork transfers it to the next trellis.
DIM graft(11,2), sap(11,2) AS UByte
DIM gardenX,gardenLane,graftsLeft,fed AS UByte
FUNCTION nextTrellis(lane AS UByte, joint AS UByte) AS UByte
    IF joint=0 THEN RETURN 3
    IF joint=2 THEN RETURN (lane+1) MOD 3
    RETURN lane
END FUNCTION
SUB setupRound
    DIM x,lane AS UByte
    gardenX=0: gardenLane=0: graftsLeft=12+stage*2
    FOR x=0 TO 11
        FOR lane=0 TO 2
            graft(x,lane)=1
        NEXT lane
    NEXT x
    FOR lane=0 TO 2
        graft((lane*3+stage) MOD 12,lane)=0
        IF stage>1 THEN graft((lane*3+stage+4) MOD 12,lane)=2
    NEXT lane
END SUB
SUB irrigate
    DIM lane,x,path,colour AS UByte
    fed=0
    FOR x=0 TO 11
        FOR lane=0 TO 2
            sap(x,lane)=0
        NEXT lane
    NEXT x
    FOR colour=0 TO 2
        path=colour
        FOR x=0 TO 11
            sap(x,path)=colour+1
            ' Lanes 0 to 2 can index sap. Lane 3 means a broken graft, so
            ' stop before the next column tries to use it.
            path=nextTrellis(path,graft(x,path))
            IF path=3 THEN EXIT FOR
        NEXT x
        IF path=colour THEN fed=fed+1
    NEXT colour
END SUB
SUB drawBoard
    DIM x,y,lane,attr,shape AS UByte
    irrigate()
    FOR y=0 TO 9
        FOR x=0 TO 11
            shape=7: attr=4
            IF (y MOD 3)=1 THEN
                lane=y/3
                shape=0
                IF graft(x,lane)=1 THEN shape=2
                IF graft(x,lane)=2 THEN shape=5
                attr=7
                IF sap(x,lane)>0 THEN attr=65+sap(x,lane)
                IF lane=gardenLane AND x=gardenX THEN attr=88
            END IF
            ink_tile(shape,3+x*2,4+y,attr)
        NEXT x
    NEXT y
    FOR lane=0 TO 2
        ink_tile(9,1,5+lane*3,66+lane)
        ink_tile(8,27,5+lane*3,66+lane)
    NEXT lane
    ink_line(10,2,16,69): numberAt(graftsLeft,18,16,70)
    ink_line(11,2,18,69): ink_digit(fed,18,18,71)
END SUB
SUB tickGame
    IF fresh=0 THEN RETURN
    IF fresh bAND RIGHT_KEY THEN gardenX=(gardenX+1) MOD 12
    IF fresh bAND LEFT_KEY THEN gardenX=(gardenX+11) MOD 12
    IF fresh bAND DOWN_KEY THEN gardenLane=(gardenLane+1) MOD 3
    IF fresh bAND UP_KEY THEN gardenLane=(gardenLane+2) MOD 3
    IF fresh bAND FIRE_KEY THEN
        graft(gardenX,gardenLane)=(graft(gardenX,gardenLane)+1) MOD 3
        graftsLeft=graftsLeft-1
    END IF
    drawBoard()
    IF fed=3 THEN outcome=1
    IF fed<>3 AND graftsLeft=0 THEN outcome=2
END SUB
#include "../basic-support/session.bas"
