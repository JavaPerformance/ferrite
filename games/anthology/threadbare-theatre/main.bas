#define USE_KIT
#include "kit.bas"
#include "asm.bas"
#include "../basic-support/input.bas"
' Four paired cords link the puppets. Pulling one right joint moves
' the opposite left limb in the other direction. Submit the complete pose.
DIM limbs(7), wanted(7) AS UByte
DIM joint,requests,sway AS UByte
FUNCTION mirrorJoint(j AS UByte) AS UByte
    RETURN 7-j
END FUNCTION
SUB setupRound
    DIM j AS UByte
    joint=0: requests=3: sway=1
    FOR j=0 TO 3
        limbs(j)=0: limbs(mirrorJoint(j))=0
        wanted(j)=(j+stage) MOD 4
        wanted(mirrorJoint(j))=(4-wanted(j)) MOD 4
    NEXT j
END SUB
SUB puppet(cx AS UByte,cy AS UByte,offset AS UByte,target AS UByte)
    DIM j,t,col,baseX,baseY AS UByte
    ink_tile(6,cx,cy,70): ink_tile(8,cx,cy+1,67)
    FOR j=0 TO 3
        baseX=cx-1+(j MOD 2)*2
        baseY=cy+1+(j/2)
        IF target THEN
            t=wanted(offset+j): col=7
        ELSE
            t=limbs(offset+j): col=69
            IF offset+j=joint OR offset+j=mirrorJoint(joint) THEN col=88
        END IF
        ink_tile(1+t,baseX,baseY,col)
    NEXT j
END SUB
SUB livePuppets
    puppet(8+sway,12,0,0): puppet(22-sway,12,4,0)
END SUB
SUB swayPuppets
    DIM oldX,row,x AS UByte
    oldX=sway
    IF (ticks bAND 4) THEN
        sway=1
    ELSE
        IF (ticks bAND 8) THEN sway=2 ELSE sway=0
    END IF
    FOR row=12 TO 14
        FOR x=0 TO 2
            ink_tile(0,7+oldX+x,row,7)
            ink_tile(0,21-oldX+x,row,7)
        NEXT x
    NEXT row
    livePuppets()
END SUB
SUB liveReadout
    DIM j AS UByte
    ink_digit(requests,21,17,70)
    FOR j=0 TO 3
        ink_digit(limbs(j),11+j*2,15,70)
    NEXT j
END SUB
SUB drawBoard
    DIM j AS UByte
    ink_line(10,2,3,69): puppet(9,5,0,1): puppet(21,5,4,1)
    ink_line(11,2,10,70): livePuppets()
    ink_line(12,2,17,69): liveReadout()
    FOR j=0 TO 3
        ink_digit(wanted(j),11+j*2,8,7)
    NEXT j
END SUB
SUB tickGame
    DIM j,good AS UByte
    ticks=ticks+1
    IF fresh=0 THEN
        IF (ticks bAND 3)=0 THEN swayPuppets()
        RETURN
    END IF
    IF fresh bAND RIGHT_KEY THEN joint=(joint+1) MOD 4
    IF fresh bAND LEFT_KEY THEN joint=(joint+3) MOD 4
    ' Each cord turns two joints in opposite directions. Adding three
    ' modulo four turns a joint back one position even when it starts at zero.
    IF fresh bAND UP_KEY THEN limbs(joint)=(limbs(joint)+1) MOD 4: limbs(mirrorJoint(joint))=(limbs(mirrorJoint(joint))+3) MOD 4
    IF fresh bAND DOWN_KEY THEN limbs(joint)=(limbs(joint)+3) MOD 4: limbs(mirrorJoint(joint))=(limbs(mirrorJoint(joint))+1) MOD 4
    IF fresh bAND FIRE_KEY THEN
        good=1
        FOR j=0 TO 7
            IF limbs(j)<>wanted(j) THEN good=0
        NEXT j
        IF good THEN outcome=1
        IF good=0 THEN requests=requests-1: ink_chime(8)
        IF requests=0 THEN outcome=2
    END IF
    IF (ticks bAND 3)=0 THEN swayPuppets() ELSE livePuppets()
    liveReadout()
END SUB
#include "../basic-support/session.bas"
