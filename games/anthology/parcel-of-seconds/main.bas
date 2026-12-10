#include "asm.bas"
#include "../basic-support/input.bas"
' The clock resolves the player's declared step and three courier routes
' together. A paid hold freezes the competing couriers for one move.
DIM courierX(3),courierY(3),mailClock,bid,mailTurn AS UByte
FUNCTION obstructed(x AS UByte,y AS UByte) AS UByte
    IF y=1 OR y=4 THEN
        IF x=1 OR x=3 OR x=5 OR x=6 THEN RETURN 1
    END IF
    RETURN 0
END FUNCTION
SUB setupRound
    DIM i AS UByte
    mailClock=24-stage*2: bid=0: mailTurn=0
    courierX(0)=0: courierY(0)=5
    FOR i=1 TO 3
        courierX(i)=i*2: courierY(i)=i-1
    NEXT i
END SUB
SUB drawBoard
    DIM x,y,i AS UByte
    FOR y=0 TO 5
        FOR x=0 TO 7
            IF obstructed(x,y) THEN
                ink_tile(8,3+x*3,4+y*2,69)
            ELSE
                ink_tile(1,3+x*3,4+y*2,7)
            END IF
        NEXT x
    NEXT y
    ink_tile(5,24,4,70)
    FOR i=1 TO 3
        ink_tile(4,3+courierX(i)*3,4+courierY(i)*2,66+i)
    NEXT i
    ink_tile(3,3+courierX(0)*3,4+courierY(0)*2,71)
    ink_line(10,2,17,69): numberAt(mailClock,10,17,70)
    ink_line(11,16,17,69): ink_digit(bid,22,17,70)
END SUB
SUB tickGame
    DIM x,y,i,oldX,oldY,newX,newY,hit AS UByte
    IF fresh=0 THEN RETURN
    IF fresh bAND FIRE_KEY THEN
        IF bid=0 AND mailClock>2 THEN mailClock=mailClock-2: bid=1
        drawBoard(): RETURN
    END IF
    oldX=courierX(0): oldY=courierY(0): x=oldX: y=oldY
    IF fresh bAND RIGHT_KEY AND x<7 THEN x=x+1
    IF fresh bAND LEFT_KEY AND x>0 THEN x=x-1
    IF fresh bAND DOWN_KEY AND y<5 THEN y=y+1
    IF fresh bAND UP_KEY AND y>0 THEN y=y-1
    IF obstructed(x,y) THEN x=oldX: y=oldY
    mailTurn=mailTurn+1: mailClock=mailClock-1: hit=0
    FOR i=1 TO 3
        newX=courierX(i): newY=courierY(i)
        IF bid=0 THEN
            IF i=1 THEN newX=(newX+1) MOD 8
            IF i=2 THEN newY=(newY+1) MOD 6
            IF i=3 THEN newX=(newX+7) MOD 8
            IF obstructed(newX,newY) THEN newX=courierX(i): newY=(newY+1) MOD 6
            IF obstructed(newX,newY) THEN newY=courierY(i)
        END IF
        ' Moves are simultaneous. Test both arriving together and swapping
        ' squares before overwriting this courier's old position.
        IF x=newX AND y=newY THEN hit=1
        IF x=courierX(i) AND y=courierY(i) AND newX=oldX AND newY=oldY THEN hit=1
        courierX(i)=newX: courierY(i)=newY
    NEXT i
    bid=0
    IF hit THEN
        ink_chime(12)
        IF mailClock>=2 THEN mailClock=mailClock-2 ELSE mailClock=0
        x=oldX: y=oldY
    END IF
    courierX(0)=x: courierY(0)=y
    drawBoard()
    IF x=7 AND y=0 THEN outcome=1
    IF outcome=0 AND mailClock=0 THEN outcome=2
END SUB
#include "../basic-support/session.bas"
