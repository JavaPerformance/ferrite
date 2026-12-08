' pos.bas: zxc's own pos library, written from zxbc's public
' documentation of its pos.bas and its observed behaviour: pos() is the
' column (0-32) where PRINT goes on. zxbc stays at column 32 of a line
' after a newline, a comma to the end of the line or a character in
' column 31 (the next character starts the next line); zxc's print
' position is already at the start of the next line then, and pos()
' answers 32 as zxbc does. At column 0 the runtime's __zxc_pr_nl tells
' the two apart: 0 after AT row, 0 or CLS (pos() 0, as zxbc's).
#pragma once
#pragma push(case_insensitive)
#pragma case_insensitive = true

FUNCTION FASTCALL pos() AS UByte
    ASM
        ld a,(__zxc_pr_col)
        or a
        jr nz,.done             ; inside a line
        ld a,(__zxc_pr_nl)
        or a
        jr z,.done              ; placed there (AT, CLS): 0
        ld a,32                 ; the end of the line before
.done:
    END ASM
END FUNCTION

#pragma pop(case_insensitive)
