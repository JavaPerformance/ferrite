#include "asm.bas"
#include "../basic-support/input.bas"
' Four shelf loads each hold three pieces. All pieces in one firing share
' the selected heat. A trade uses a spare commission to change a requirement.
DIM glaze(11),orderHue(11),doneShelf(3),pot,heatBand,spares,waste,fired AS UByte
FUNCTION firingBand(shelf AS UByte, season AS UByte) AS UByte
    RETURN (shelf+season) MOD 4
END FUNCTION
SUB setupRound
    DIM i AS UByte
    pot=0: heatBand=0: spares=3: waste=0: fired=0
    FOR i=0 TO 11
        orderHue(i)=(i+stage) MOD 3
        glaze(i)=orderHue(i)
        IF (i MOD 3)=0 OR stage=3 THEN glaze(i)=(glaze(i)+1) MOD 3
    NEXT i
    FOR i=0 TO 3: doneShelf(i)=0: NEXT i
END SUB
SUB drawBoard
    DIM i,x,y,col,lane AS UByte
    FOR i=0 TO 11
        lane=i/3: x=5+(i MOD 3)*7: y=3+lane*3
        col=66+glaze(i)
        IF doneShelf(lane) THEN col=4
        IF i=pot THEN col=col+8
        ink_tile(1+(i MOD 5),x,y,col)
        ink_tile(9,x+1,y,66+orderHue(i))
        ink_digit(firingBand(lane,stage),27,y,70)
    NEXT i
    ink_line(10,1,16,69): ink_digit(heatBand,8,16,70)
    ink_line(11,11,16,69): ink_digit(fired,18,16,70)
    ink_line(12,21,16,69): ink_digit(waste,28,16,66)
    ink_line(13,1,18,7): ink_digit(spares,27,18,70)
END SUB
SUB tickGame
    DIM lane,j,good AS UByte
    IF fresh=0 THEN RETURN
    IF fresh bAND RIGHT_KEY THEN pot=(pot+1) MOD 12
    IF fresh bAND LEFT_KEY THEN pot=(pot+11) MOD 12
    lane=pot/3
    ' Holding Down while pressing Fire trades a commission. Handle the
    ' chord first so it cannot also change the heat or fire the shelf.
    IF held bAND DOWN_KEY AND fresh bAND FIRE_KEY THEN
        IF spares>0 AND doneShelf(lane)=0 THEN orderHue(pot)=glaze(pot): spares=spares-1
    ELSE
        IF fresh bAND UP_KEY AND doneShelf(lane)=0 THEN glaze(pot)=(glaze(pot)+1) MOD 3
        IF fresh bAND DOWN_KEY THEN heatBand=(heatBand+1) MOD 4
        IF fresh bAND FIRE_KEY AND doneShelf(lane)=0 THEN
            good=1
            FOR j=lane*3 TO lane*3+2
                IF glaze(j)<>orderHue(j) THEN good=0
            NEXT j
            IF heatBand<>firingBand(lane,stage) THEN good=0
            IF good THEN
                doneShelf(lane)=1: fired=fired+1: ink_chime(30)
            ELSE
                waste=waste+1: ink_chime(10)
            END IF
        END IF
    END IF
    drawBoard()
    IF fired=4 THEN outcome=1
    IF waste>=3 THEN outcome=2
END SUB
#include "../basic-support/session.bas"
