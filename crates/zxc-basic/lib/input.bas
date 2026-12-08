' input.bas: zxc's own input library, written from zxbc's public
' documentation of its input.bas and its observed behaviour.
'
' input(maxLen) reads a line from the keyboard at the print position
' and gives it as a String: each key is printed there (in the current
' colours) with a flashing space after it as the cursor, at most maxLen
' characters; DELETE (CAPS SHIFT + 0) takes the last one back, ENTER
' ends. Then the characters and the cursor are rubbed out with spaces and
' the print position is where it was. Keys come from the ROM's keyboard
' interrupt (LAST K, in L mode, with its auto-repeat), so interrupts must
' be on, as they are in a program started from BASIC; codes 32-255 are
' taken, the other control codes (cursor keys, CAPS LOCK, ...) do
' nothing. A key already waiting when input() starts is dropped. The
' line must fit on the screen (it does not scroll). Includes pos.bas and
' csrlin.bas, as zxbc's does.
#pragma once
#include once <pos.bas>
#include once <csrlin.bas>
#pragma push(case_insensitive)
#pragma case_insensitive = true

' The print position as row * 256 + column (row 24: below the screen).
FUNCTION FASTCALL zxcInputPos() AS UInteger
    ASM
        ld a,(__zxc_pr_row)
        ld h,a
        ld a,(__zxc_pr_col)
        ld l,a
    END ASM
END FUNCTION

' The next key from the ROM's keyboard interrupt (LAST K).
FUNCTION zxcInputKey() AS UByte
    DIM k AS UByte
    DO
    LOOP UNTIL PEEK(23611) bAND 32
    k = PEEK(23560)
    POKE 23611, PEEK(23611) bAND 223
    RETURN k
END FUNCTION

FUNCTION input(maxLen AS UInteger) AS String
    DIM s AS String
    DIM t AS String = "ab"
    DIM base AS UByte
    DIM n AS UInteger
    DIM start AS UInteger
    DIM p AS UInteger
    DIM k AS UByte
    ' The program's string base (0, or 1 with --sinclair).
    base = 98 - CODE t(1)
    start = zxcInputPos()
    IF start >= 24 * 256 THEN
        ' Below the bottom row: scroll as PRINT would.
        PRINT " ";
        start = 23 * 256
    END IF
    start = (start SHR 8) * 32 + (start bAND 255)
    ' L mode (letters, not keywords); no key waiting.
    POKE 23611, (PEEK(23611) bAND 223) bOR 8
    DO
        p = start + n
        IF p > 767 THEN p = 767
        PRINT AT p SHR 5, p bAND 31; FLASH 1; " ";
        PRINT AT p SHR 5, p bAND 31;
        k = zxcInputKey()
        IF k = 13 THEN EXIT DO
        IF k = 12 THEN
            IF n > 0 THEN
                PRINT " ";
                n = n - 1
                IF n = 0 THEN
                    s = ""
                ELSE
                    s = s(TO n - 1 + base)
                END IF
            END IF
        ELSEIF k >= 32 AND n < maxLen THEN
            s = s + CHR$(k)
            n = n + 1
            PRINT CHR$(k);
        END IF
    LOOP
    ' Rub out the characters and the cursor.
    PRINT AT start SHR 5, start bAND 31;
    FOR p = 0 TO n
        PRINT " ";
    NEXT p
    PRINT AT start SHR 5, start bAND 31;
    RETURN s
END FUNCTION

#pragma pop(case_insensitive)
