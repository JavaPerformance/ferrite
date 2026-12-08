' A state machine written with IF: a tokenizer counting numbers, words
' and their lengths over a text of bytes, run 20 times.
' expect: 4486
DIM text AS String
DIM buf(199) AS UByte
DIM n, i, pos, words, numbers, longest, other, r AS UInteger
DIM c, kind, state, tl AS UByte
text = "LET score = score + 10 : IF lives > 0 THEN GO TO 200 ' 3 bonus items, 25 points each; "
text = text + "PRINT AT 21,0; " + CHR$(34) + "HI" + CHR$(34) + "; 9999 : BEEP 1, 12 : REM end of frame 42"
n = LEN(text)
FOR i = 0 TO n - 1
    buf(i) = CODE(text(i))
NEXT i
buf(n) = 0
POKE 23728, 1
FOR r = 1 TO 20
    state = 0
    tl = 0
    pos = 0
    DO
        c = buf(pos)
        pos = pos + 1
        IF c = 0 THEN
            kind = 3
        ELSEIF c >= 48 AND c <= 57 THEN
            kind = 1
        ELSEIF (c >= 65 AND c <= 90) OR (c >= 97 AND c <= 122) THEN
            kind = 2
        ELSE
            kind = 0
        END IF
        IF state = 0 THEN
            IF kind = 1 THEN
                state = 1: tl = 1
            ELSEIF kind = 2 THEN
                state = 2: tl = 1
            ELSEIF kind = 0 THEN
                other = other + 1
            END IF
        ELSEIF state = 1 THEN
            IF kind = 1 THEN
                tl = tl + 1
            ELSE
                numbers = numbers + 1
                state = 0
                IF kind = 2 THEN
                    state = 2: tl = 1
                ELSEIF kind = 0 THEN
                    other = other + 1
                END IF
            END IF
        ELSE
            IF kind = 2 OR kind = 1 THEN
                tl = tl + 1
            ELSE
                words = words + 1
                IF tl > longest THEN longest = tl
                state = 0
                IF kind = 0 THEN other = other + 1
            END IF
        END IF
    LOOP UNTIL kind = 3
NEXT r
POKE 23728, 2
PRINT words * 7 + numbers * 3 + longest + other
