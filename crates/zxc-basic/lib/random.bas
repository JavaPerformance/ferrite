' random.bas: zxc's own random library, written from zxbc's public
' documentation of its random.bas and its observed behaviour: random
' numbers from the generator RND uses (RANDOMIZE seeds both; the numbers
' are zxc's, not zxbc's).
'
' randInt(): 32 random bits (ULong). randFixed(): 32 random bits as a
' Fixed (-32768 to just under 32768). randomLimit(limit): a UByte from 0
' to limit, both included.
#pragma once
#pragma push(case_insensitive)
#pragma case_insensitive = true

FUNCTION FASTCALL randInt() AS ULong
    ASM
        call __zxc_rnd
        push hl
        call __zxc_rnd
        pop de
    END ASM
END FUNCTION

FUNCTION FASTCALL randFixed() AS Fixed
    ASM
        call __zxc_rnd
        push hl
        call __zxc_rnd
        pop de
    END ASM
END FUNCTION

FUNCTION FASTCALL randomLimit(limit AS UByte) AS UByte
    ASM
        ld c,a
        call __zxc_rnd          ; HL = a random fraction of 65536
        ld a,c
        inc a
        ld c,a                  ; C = limit + 1
        ld a,h
        jr z,.done              ; limit 255: the high byte
        ex de,hl                ; A = (fraction * C) >> 16
        ld hl,0
        xor a
        ld b,8
.bit:   add hl,hl
        rla
        sla c
        jr nc,.next
        add hl,de
        adc a,0
.next:  djnz .bit
.done:
    END ASM
END FUNCTION

#pragma pop(case_insensitive)
