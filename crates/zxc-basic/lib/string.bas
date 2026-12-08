' string.bas: zxc's own string library, written from zxbc's public
' documentation of its string.bas and its observed behaviour (clean
' room: zxbc's library was run, never read): left, mid, right, strpos,
' strpos2, inStr, UCase, LCase, ucase2, lcase2, ltrim, rtrim, trim,
' isdigit, isletter (ASCII letters). Positions count from 0 whatever the
' program's string base (as zxbc's do), and the names are found in any
' case (MID, Left), as zxbc's library names are.
#pragma once
#pragma zxc_library = "string"
#pragma push(case_insensitive)
#pragma case_insensitive = true
#pragma push(string_base)
#pragma string_base = 0

' At most n characters from the left of s.
FUNCTION left(s AS String, n AS UInteger) AS String
    IF n = 0 THEN RETURN ""
    IF n >= LEN(s) THEN RETURN s
    RETURN s(TO n - 1)
END FUNCTION

' At most n characters of s from position start ("" past the end).
FUNCTION mid(s AS String, start AS UInteger, n AS UInteger) AS String
    IF n = 0 OR start >= LEN(s) THEN RETURN ""
    IF n >= LEN(s) - start THEN RETURN s(start TO)
    RETURN s(start TO start + n - 1)
END FUNCTION

' The last n characters of s ("" if s is shorter, as zxbc's).
FUNCTION right(s AS String, n AS UInteger) AS String
    IF n = 0 OR n > LEN(s) THEN RETURN ""
    IF n = LEN(s) THEN RETURN s
    RETURN s(LEN(s) - n TO)
END FUNCTION

' s with a-z as A-Z.
FUNCTION UCase(s AS String) AS String
    DIM r AS String
    DIM i AS UInteger
    DIM c AS UByte
    FOR i = 1 TO LEN(s)
        c = CODE s(i - 1)
        IF c >= 97 AND c <= 122 THEN c = c - 32
        r = r + CHR$(c)
    NEXT i
    RETURN r
END FUNCTION

' s with A-Z as a-z.
FUNCTION LCase(s AS String) AS String
    DIM r AS String
    DIM i AS UInteger
    DIM c AS UByte
    FOR i = 1 TO LEN(s)
        c = CODE s(i - 1)
        IF c >= 65 AND c <= 90 THEN c = c + 32
        r = r + CHR$(c)
    NEXT i
    RETURN r
END FUNCTION

' The position (from 0) of the first n in s: 65535 if there is none.
' "" is at 0 (of any s).
FUNCTION strpos(s AS String, n AS String) AS UInteger
    DIM sl AS UInteger = LEN(s)
    DIM nl AS UInteger = LEN(n)
    DIM i AS UInteger
    IF nl = 0 THEN RETURN 0
    IF nl > sl THEN RETURN 65535
    FOR i = 0 TO sl - nl
        IF s(i TO i + nl - 1) = n THEN RETURN i
    NEXT i
    RETURN 65535
END FUNCTION

' strpos with both strings by reference (no copies).
FUNCTION strpos2(BYREF s AS String, BYREF n AS String) AS UInteger
    RETURN strpos(s, n)
END FUNCTION

' 1 if n is in s (also "" in anything), else 0.
FUNCTION inStr(s AS String, n AS String) AS Byte
    IF strpos(s, n) = 65535 THEN RETURN 0
    RETURN 1
END FUNCTION

' s itself with a-z as A-Z.
SUB ucase2(BYREF s AS String)
    s = UCase(s)
END SUB

' s itself with A-Z as a-z.
SUB lcase2(BYREF s AS String)
    s = LCase(s)
END SUB

' s without the copies of p at its start ("" p: s).
FUNCTION ltrim(s AS String, p AS String) AS String
    DIM n AS UInteger = LEN(p)
    DIM i AS UInteger
    IF n = 0 THEN RETURN s
    WHILE i + n <= LEN(s)
        IF s(i TO i + n - 1) <> p THEN EXIT WHILE
        i = i + n
    END WHILE
    IF i >= LEN(s) THEN RETURN ""
    RETURN s(i TO)
END FUNCTION

' s without the copies of p at its end ("" p: s).
FUNCTION rtrim(s AS String, p AS String) AS String
    DIM n AS UInteger = LEN(p)
    DIM e AS UInteger = LEN(s)
    IF n = 0 THEN RETURN s
    WHILE e >= n
        IF s(e - n TO e - 1) <> p THEN EXIT WHILE
        e = e - n
    END WHILE
    IF e = 0 THEN RETURN ""
    RETURN s(TO e - 1)
END FUNCTION

' s without the copies of p at either end.
FUNCTION trim(s AS String, p AS String) AS String
    RETURN rtrim(ltrim(s, p), p)
END FUNCTION

' 1 if s starts with a digit 0-9, else 0 (also for "").
FUNCTION isdigit(s AS String) AS UByte
    DIM c AS UByte
    IF LEN(s) = 0 THEN RETURN 0
    c = CODE s
    IF c >= 48 AND c <= 57 THEN RETURN 1
    RETURN 0
END FUNCTION

' 1 if s starts with a letter A-Z or a-z, else 0 (also for "").
FUNCTION isletter(s AS String) AS UByte
    DIM c AS UByte
    IF LEN(s) = 0 THEN RETURN 0
    c = CODE s
    IF c >= 65 AND c <= 90 THEN RETURN 1
    IF c >= 97 AND c <= 122 THEN RETURN 1
    RETURN 0
END FUNCTION

#pragma pop(string_base)
#pragma pop(case_insensitive)
