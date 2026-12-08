' memcopy.bas: zxc's own memcopy library, written from zxbc's public
' documentation of its memcopy.bas and its observed behaviour:
' MemCopy(source, dest, length) copies upwards (LDIR: an overlapping
' destination above the source repeats the first bytes), MemMove copies
' overlapping blocks correctly, MemSet(dest, value, length) fills. A
' length of 0 does nothing (zxbc's routines take it as 65536).
#pragma once
#pragma push(case_insensitive)
#pragma case_insensitive = true

SUB FASTCALL MemCopy(source AS UInteger, dest AS UInteger, length AS UInteger)
    ASM
        pop bc                  ; the return address
        pop de                  ; DE = dest
        ex (sp),hl              ; HL = length, source on the stack
        push bc
        ld b,h
        ld c,l                  ; BC = length
        pop hl
        ex (sp),hl              ; HL = source, the return address back
        ld a,b
        or c
        jr z,.done
        ldir
.done:
    END ASM
END SUB

SUB FASTCALL MemMove(source AS UInteger, dest AS UInteger, length AS UInteger)
    ASM
        pop bc                  ; the return address
        pop de                  ; DE = dest
        ex (sp),hl              ; HL = length, source on the stack
        push bc
        ld b,h
        ld c,l                  ; BC = length
        pop hl
        ex (sp),hl              ; HL = source, the return address back
        ld a,b
        or c
        jr z,.done
        push hl
        or a
        sbc hl,de
        pop hl
        jr nc,.up               ; dest <= source: upwards is safe
        add hl,bc               ; dest above source: from the ends down
        dec hl
        ex de,hl
        add hl,bc
        dec hl
        ex de,hl
        lddr
        jr .done
.up:    ldir
.done:
    END ASM
END SUB

' (A FASTCALL SUB with a UByte parameter on the stack overruns its frame
' in zxc: MemSet passes the value as a UInteger.)
SUB FASTCALL zxcMemSet(dest AS UInteger, value AS UInteger, length AS UInteger)
    ASM
        pop bc                  ; the return address
        pop de                  ; E = value
        ex (sp),hl              ; HL = length, dest on the stack
        push bc
        ld b,h
        ld c,l                  ; BC = length
        pop hl
        ex (sp),hl              ; HL = dest, the return address back
        ld a,b
        or c
        jr z,.done
        ld (hl),e
        dec bc
        ld a,b
        or c
        jr z,.done
        ld d,h
        ld e,l
        inc de
        ldir
.done:
    END ASM
END SUB

SUB MemSet(dest AS UInteger, value AS UByte, length AS UInteger)
    zxcMemSet(dest, value, length)
END SUB

#pragma pop(case_insensitive)
