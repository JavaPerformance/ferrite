' keys.bas: zxc's own keys library, written from zxbc's public
' documentation of its keys.bas (GetKey, GetKeyScanCode, MultiKeys and
' the KEY* scan codes). A scan code is the half-row's port high byte and
' the key's bit: KEYH bOR KEYL tests two keys of one half-row.
#pragma once
#pragma zxc_library = "keys"
#pragma push(case_insensitive)
#pragma case_insensitive = true

CONST KEYB AS UInteger = $7F10
CONST KEYN AS UInteger = $7F08
CONST KEYM AS UInteger = $7F04
CONST KEYSYMBOL AS UInteger = $7F02
CONST KEYSPACE AS UInteger = $7F01
CONST KEYH AS UInteger = $BF10
CONST KEYJ AS UInteger = $BF08
CONST KEYK AS UInteger = $BF04
CONST KEYL AS UInteger = $BF02
CONST KEYENTER AS UInteger = $BF01
CONST KEYY AS UInteger = $DF10
CONST KEYU AS UInteger = $DF08
CONST KEYI AS UInteger = $DF04
CONST KEYO AS UInteger = $DF02
CONST KEYP AS UInteger = $DF01
CONST KEY6 AS UInteger = $EF10
CONST KEY7 AS UInteger = $EF08
CONST KEY8 AS UInteger = $EF04
CONST KEY9 AS UInteger = $EF02
CONST KEY0 AS UInteger = $EF01
CONST KEY5 AS UInteger = $F710
CONST KEY4 AS UInteger = $F708
CONST KEY3 AS UInteger = $F704
CONST KEY2 AS UInteger = $F702
CONST KEY1 AS UInteger = $F701
CONST KEYT AS UInteger = $FB10
CONST KEYR AS UInteger = $FB08
CONST KEYE AS UInteger = $FB04
CONST KEYW AS UInteger = $FB02
CONST KEYQ AS UInteger = $FB01
CONST KEYG AS UInteger = $FD10
CONST KEYF AS UInteger = $FD08
CONST KEYD AS UInteger = $FD04
CONST KEYS AS UInteger = $FD02
CONST KEYA AS UInteger = $FD01
CONST KEYV AS UInteger = $FE10
CONST KEYC AS UInteger = $FE08
CONST KEYX AS UInteger = $FE04
CONST KEYZ AS UInteger = $FE02
CONST KEYCAPS AS UInteger = $FE01

' Wait for a key (INKEY$) and give its character code.
FUNCTION GetKey() AS UByte
    DIM k AS String
    DO
        k = INKEY$
    LOOP UNTIL k <> ""
    RETURN CODE k
END FUNCTION

' The keys of the given half-row(s) held down, as their bits (0: none).
FUNCTION MultiKeys(scancode AS UInteger) AS UByte
    RETURN (IN((scancode bAND $FF00) bOR $FE) bXOR $FF) bAND scancode bAND $1F
END FUNCTION

' The scan code of the keys held down (0: none; keys of one half-row
' combined with bOR; of several half-rows, the first half-row's).
FUNCTION GetKeyScanCode() AS UInteger
    DIM row AS UInteger
    DIM k AS UByte
    row = $7FFE
    DO
        k = (IN(row) bXOR $FF) bAND $1F
        IF k THEN RETURN (row bAND $FF00) bOR k
        row = ((row bAND $FF00) SHR 1) bOR $80FE
    LOOP UNTIL row = $FFFE
    RETURN 0
END FUNCTION

#pragma pop(case_insensitive)
