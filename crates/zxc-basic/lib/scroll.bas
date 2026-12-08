' scroll.bas: zxc's own scroll library, written from zxbc's public
' documentation of its scroll.bas and its observed behaviour: scroll the
' pixels of a window one pixel (attributes stay).
'
' ScrollLeft / ScrollRight / ScrollUp / ScrollDown(x1, y1, x2, y2): the
' window from (x1, y1) to (x2, y2) in PLOT's coordinates (y up from the
' bottom of the 192-line screen), both corners included; pixels leaving
' it are lost, the line or column coming in is blank, pixels outside it
' stay. A window with x1 > x2 or y1 > y2 does nothing; one reaching
' above the screen (y over 191) is cut to it.
' ScrollLeftAligned ... ScrollDownAligned(x1, y1, x2, y2): the same on
' whole bytes across: from x1's byte, (x2 - x1) \ 8 + 1 bytes wide.
#pragma once
#pragma push(case_insensitive)
#pragma case_insensitive = true

DIM zxcScB1 AS UByte
DIM zxcScN AS UByte
DIM zxcScM1 AS UByte
DIM zxcScM2 AS UByte
DIM zxcScTop AS UByte
DIM zxcScLines AS UByte

' dir: 0 left, 1 right, 2 up, 3 down, on the window in zxcSc*: screen
' lines zxcScTop.. (zxcScLines of them), bytes zxcScB1.. (zxcScN), the
' first byte's pixels zxcScM1, the last one's zxcScM2.
SUB FASTCALL zxcScroll(dir AS UByte)
    ASM
        ld (.dir),a
        ld a,(_zxcScLines)
        or a
        jp z,.end
        ld b,a                  ; B = lines
        ld a,(_zxcScTop)
        ld c,a                  ; C = the screen line
        ld a,(.dir)
        cp 2
        jp nc,.vert
.hline: push bc
        call .addr              ; HL = the line's first byte
        ld a,(_zxcScN)
        ld b,a                  ; B = bytes
        ld e,0                  ; E = the pixel coming in
        ld a,(.dir)
        or a
        jr z,.left
.rbyte: call .mask
        ld a,(hl)
        and d
        srl a
        ld c,e                  ; C = the pixel coming in
        ld e,0
        jr nc,.r1
        ld e,$80                ; the pixel going out: into the next byte
.r1:    or c
        and d
        ld c,a
        ld a,d
        cpl
        and (hl)
        or c
        ld (hl),a
        inc l
        djnz .rbyte
        jr .hnext
.left:  dec a
        add a,b
        add a,l
        ld l,a                  ; HL = the last byte
.lbyte: call .maskl
        ld a,(hl)
        and d
        sla a
        ld c,e
        ld e,0
        jr nc,.l1
        ld e,1
.l1:    or c
        and d
        ld c,a
        ld a,d
        cpl
        and (hl)
        or c
        ld (hl),a
        dec l
        djnz .lbyte
.hnext: pop bc
        inc c
        djnz .hline
        jp .end

.vert:  jr z,.vline             ; up: from the top line
        ld a,c                  ; down: from the bottom line
        add a,b
        dec a
        ld c,a
.vline: dec b
        jr z,.last
        push bc
        call .addr
        push hl                 ; HL = the line, DE = the next one in
        ld a,(.dir)
        cp 2
        ld a,c
        jr nz,.vdn
        inc a
        jr .vsrc
.vdn:   dec a
.vsrc:  ld c,a
        call .addr
        ex de,hl
        pop hl
        call .copy
        pop bc
        ld a,(.dir)
        cp 2
        ld a,c
        jr nz,.vdn2
        inc a
        jr .vnext
.vdn2:  dec a
.vnext: ld c,a
        jr .vline
.last:  call .addr              ; the line coming in: blank
        ld a,1
        ld (.clr),a
        call .copy
        xor a
        ld (.clr),a
        jp .end

; HL = screen line C's byte zxcScB1.
.addr:  ld a,c
        and $C0
        rrca
        rrca
        rrca
        ld h,a
        ld a,c
        and 7
        or h
        or $40
        ld h,a
        ld a,c
        and $38
        rlca
        rlca
        ld l,a
        ld a,(_zxcScB1)
        or l
        ld l,a
        ret

; D = the window's pixels in the byte B from the end (from the start for
; .maskl): zxcScM1 in the first byte, zxcScM2 in the last.
.mask:  ld d,$FF
        ld a,(_zxcScN)
        cp b
        jr nz,.m1
        ld a,(_zxcScM1)
        ld d,a
.m1:    ld a,b
        dec a
        ret nz
        ld a,(_zxcScM2)
        and d
        ld d,a
        ret
.maskl: ld d,$FF
        ld a,(_zxcScN)
        cp b
        jr nz,.ml1
        ld a,(_zxcScM2)
        ld d,a
.ml1:   ld a,b
        dec a
        ret nz
        ld a,(_zxcScM1)
        and d
        ld d,a
        ret

; The window's pixels of the line at DE into the line at HL (.clr: blank).
.copy:  ld a,(_zxcScN)
        ld b,a
.cbyte: push de
        call .mask
        ld a,d
        pop de
        ld c,a                  ; C = the mask
        cpl
        and (hl)                ; what stays
        push af
        ld a,(.clr)
        or a
        jr nz,.c1
        ld a,(de)
        and c
        ld c,a
        pop af
        or c
        jr .c2
.c1:    pop af
.c2:    ld (hl),a
        inc l
        inc e
        djnz .cbyte
        ret
.dir:   defb 0
.clr:   defb 0
.end:
    END ASM
END SUB

SUB zxcScrollWin(dir AS UByte, x1 AS UByte, y1 AS UByte, x2 AS UByte, y2 AS UByte)
    IF x1 > x2 OR y1 > y2 OR y1 > 191 THEN RETURN
    IF y2 > 191 THEN y2 = 191
    zxcScB1 = x1 SHR 3
    zxcScN = (x2 SHR 3) - zxcScB1 + 1
    zxcScM1 = $FF SHR (x1 bAND 7)
    zxcScM2 = ($FF00 SHR ((x2 bAND 7) + 1)) bAND $FF
    zxcScTop = 191 - y2
    zxcScLines = y2 - y1 + 1
    zxcScroll(dir)
END SUB

SUB zxcScrollBytes(dir AS UByte, x1 AS UByte, y1 AS UByte, x2 AS UByte, y2 AS UByte)
    IF x1 > x2 THEN RETURN
    zxcScrollWin(dir, x1 bAND $F8, y1, (x1 bAND $F8) + ((x2 - x1) bAND $F8) + 7, y2)
END SUB

SUB ScrollLeft(x1 AS UByte, y1 AS UByte, x2 AS UByte, y2 AS UByte)
    zxcScrollWin(0, x1, y1, x2, y2)
END SUB

SUB ScrollRight(x1 AS UByte, y1 AS UByte, x2 AS UByte, y2 AS UByte)
    zxcScrollWin(1, x1, y1, x2, y2)
END SUB

SUB ScrollUp(x1 AS UByte, y1 AS UByte, x2 AS UByte, y2 AS UByte)
    zxcScrollWin(2, x1, y1, x2, y2)
END SUB

SUB ScrollDown(x1 AS UByte, y1 AS UByte, x2 AS UByte, y2 AS UByte)
    zxcScrollWin(3, x1, y1, x2, y2)
END SUB

SUB ScrollLeftAligned(x1 AS UByte, y1 AS UByte, x2 AS UByte, y2 AS UByte)
    zxcScrollBytes(0, x1, y1, x2, y2)
END SUB

SUB ScrollRightAligned(x1 AS UByte, y1 AS UByte, x2 AS UByte, y2 AS UByte)
    zxcScrollBytes(1, x1, y1, x2, y2)
END SUB

SUB ScrollUpAligned(x1 AS UByte, y1 AS UByte, x2 AS UByte, y2 AS UByte)
    zxcScrollBytes(2, x1, y1, x2, y2)
END SUB

SUB ScrollDownAligned(x1 AS UByte, y1 AS UByte, x2 AS UByte, y2 AS UByte)
    zxcScrollBytes(3, x1, y1, x2, y2)
END SUB

#pragma pop(case_insensitive)
