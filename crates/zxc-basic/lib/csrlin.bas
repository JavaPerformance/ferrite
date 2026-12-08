' csrlin.bas: zxc's own csrlin library, written from zxbc's public
' documentation of its csrlin.bas and its observed behaviour: csrlin()
' is the screen row (0-23) where PRINT goes on. After a newline, a comma
' to the end of the line or a character in column 31 zxbc stays on the
' line just printed (at column 32, see pos.bas); so does csrlin() here
' (not after AT row, 0 or CLS).
#pragma once
#pragma push(case_insensitive)
#pragma case_insensitive = true

FUNCTION FASTCALL csrlin() AS UByte
    ASM
        ld a,(__zxc_pr_nl)
        ld b,a
        ld a,(__zxc_pr_col)
        or a
        ld a,(__zxc_pr_row)
        jr nz,.done             ; inside a line
        inc b
        dec b
        jr z,.done              ; placed there (AT, CLS)
        dec a                   ; the line before (zxbc's column 32)
.done:
    END ASM
END FUNCTION

#pragma pop(case_insensitive)
