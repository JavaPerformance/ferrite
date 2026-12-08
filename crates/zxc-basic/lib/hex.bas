' hex.bas: zxc's own hex library, written from zxbc's public
' documentation of its hex.bas and its observed behaviour: hex(n) gives
' the eight hexadecimal digits of a 32-bit number, hex16 four, hex8 two
' (capital letters, leading zeros; a wider value keeps its low digits).
#pragma once
#pragma push(case_insensitive)
#pragma case_insensitive = true

' Two digits of a byte.
FUNCTION hex8(num AS UByte) AS String
    DIM h AS UByte
    DIM l AS UByte
    h = num SHR 4
    l = num bAND 15
    IF h > 9 THEN h = h + 7
    IF l > 9 THEN l = l + 7
    RETURN CHR$(48 + h) + CHR$(48 + l)
END FUNCTION

' Four digits of a 16-bit number.
FUNCTION hex16(num AS UInteger) AS String
    RETURN hex8(num SHR 8) + hex8(num bAND $FF)
END FUNCTION

' Eight digits of a 32-bit number.
FUNCTION hex(num AS ULong) AS String
    RETURN hex16(num SHR 16) + hex16(num bAND $FFFF)
END FUNCTION

#pragma pop(case_insensitive)
