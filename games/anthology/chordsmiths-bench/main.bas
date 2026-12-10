#define USE_KIT
#include "kit.bas"
#define CLOCK_GAME
#include "asm.bas"
#include "../basic-support/input.bas"
' Each tooth pitches three oscillators. The upper rail is the maker's
' score; the lower rail is the actual clock comb you can tune and replay.
DIM gear(7), scoreTeeth(7) AS UByte
DIM tooth, wind, playing, strike AS UByte
FUNCTION scorePitch(part AS UByte, toothNo AS UByte) AS UByte
    RETURN (toothNo*2 + (toothNo/3) + part) MOD 8
END FUNCTION
SUB setupRound
    DIM i AS UByte
    tooth=0: playing=0: wind=10+stage: strike=0
    FOR i=0 TO 7
        scoreTeeth(i)=scorePitch(stage,i)
        gear(i)=scoreTeeth(i)
        IF i<=stage THEN gear(i)=(gear(i)+1) MOD 8
    NEXT i
END SUB
SUB drawBoard
    DIM i,col AS UByte
    ink_line(10,1,4,70)
    ink_line(11,1,10,69)
    FOR i=0 TO 7
        col=69
        IF i=tooth THEN col=88
        ink_tile(3+scoreTeeth(i),3+i*3,6,70)
        ink_digit(scoreTeeth(i),3+i*3,7,7)
        ink_tile(3+gear(i),3+i*3,12,col)
        ink_digit(gear(i),3+i*3,13,col)
    NEXT i
    ink_line(12,1,17,71): numberAt(wind,8,17,70)
END SUB
SUB tickGame
    DIM i,good AS UByte
    ' A performance takes eight strikes. Ignore editing keys until the
    ' last one sounds so the score check judges the tune the player heard.
    IF playing=1 THEN
        ticks=ticks+1
        IF (ticks MOD 4)=0 THEN
            clock_note(gear(strike))
            ink_tile(1,3+strike*3,9,70)
            strike=strike+1
            IF strike=8 THEN
                playing=0: good=1
                FOR i=0 TO 7
                    IF gear(i)<>scoreTeeth(i) THEN good=0
                    ink_tile(0,3+i*3,9,7)
                NEXT i
                IF good THEN outcome=1
                IF good=0 THEN wind=wind-1
                IF wind=0 THEN outcome=2
                drawBoard()
            END IF
        END IF
        RETURN
    END IF
    IF fresh bAND RIGHT_KEY THEN tooth=(tooth+1) MOD 8: clock_note(scoreTeeth(tooth)): drawBoard()
    IF fresh bAND LEFT_KEY THEN tooth=(tooth+7) MOD 8: clock_note(scoreTeeth(tooth)): drawBoard()
    IF fresh bAND (UP_KEY+DOWN_KEY) THEN
        IF fresh bAND UP_KEY THEN gear(tooth)=(gear(tooth)+1) MOD 8
        IF fresh bAND DOWN_KEY THEN gear(tooth)=(gear(tooth)+7) MOD 8
        wind=wind-1: clock_note(gear(tooth)): drawBoard()
        IF wind=0 THEN outcome=2
    END IF
    IF fresh bAND FIRE_KEY THEN playing=1: strike=0: ticks=0
END SUB
#include "../basic-support/session.bas"
