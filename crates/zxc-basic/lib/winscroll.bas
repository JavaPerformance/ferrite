' winscroll.bas: zxc's own winscroll library, written from zxbc's public
' documentation of its winscroll.bas and its observed behaviour: scroll
' a window of character cells by one cell.
'
' WinScrollLeft / WinScrollRight / WinScrollUp / WinScrollDown(row, col,
' width, height): the window's top left cell and its size in cells. The
' pixels and the attributes move; the column or row coming in is blank
' and keeps its attributes. A zero width or height does nothing.
#pragma once
#pragma push(case_insensitive)
#pragma case_insensitive = true

DIM zxcWsRow AS UByte
DIM zxcWsCol AS UByte
DIM zxcWsW AS UByte
DIM zxcWsH AS UByte

' dir: 0 left, 1 right, 2 up, 3 down, on the window in zxcWs*.
SUB FASTCALL zxcWinScroll(dir AS UByte)
    ASM
        ld (.dir),a
        ld a,(_zxcWsW)
        or a
        jp z,.end
        ld a,(_zxcWsH)
        or a
        jp z,.end
        ld b,a                  ; B = rows
        ld a,(_zxcWsRow)
        ld c,a                  ; C = the row
        ld a,(.dir)
        cp 2
        jp nc,.vert
.hrow:  push bc
        ld a,c
        call .rowaddr
        ld b,8
.hline: push bc
        push hl
        call .shift
        pop hl
        pop bc
        inc h
        djnz .hline
        pop bc
        push bc
        ld a,c
        call .attraddr
        ld a,1
        ld (.attr),a
        call .shift
        xor a
        ld (.attr),a
        pop bc
        inc c
        djnz .hrow
        jp .end

; Move the bytes from HL (zxcWsW of them) one place left or right; the
; one coming in is 0 (kept with .attr set).
.shift: ld a,(_zxcWsW)
        dec a
        ld c,a
        ld b,0                  ; BC = width - 1
        ld a,(.dir)
        or a
        jr nz,.right
        ld d,h
        ld e,l
        ld a,b
        or c
        jr z,.in
        inc hl
        ldir
        jr .in
.right: add hl,bc
        ld d,h
        ld e,l
        ld a,b
        or c
        jr z,.in
        dec hl
        lddr
.in:    ld a,(.attr)            ; DE = the byte coming in
        or a
        ret nz
        ld (de),a
        ret

.vert:  jr z,.vrow              ; up: from the top row
        ld a,c                  ; down: from the bottom row
        add a,b
        dec a
        ld c,a
.vrow:  dec b
        jr z,.vlast
        push bc
        ld a,(.dir)
        cp 2
        ld a,c
        jr nz,.vd
        inc a
        jr .vs
.vd:    dec a
.vs:    ld (.src),a             ; the row coming into row C
        ld a,c
        call .rowaddr
        ex de,hl
        ld a,(.src)
        call .rowaddr
        ld b,8
.vline: push bc
        push hl
        push de
        ld a,(_zxcWsW)
        ld c,a
        ld b,0
        ldir
        pop de
        pop hl
        inc h
        inc d
        pop bc
        djnz .vline
        pop bc
        push bc
        ld a,c
        call .attraddr
        ex de,hl
        ld a,(.src)
        call .attraddr
        ld a,(_zxcWsW)
        ld c,a
        ld b,0
        ldir
        pop bc
        ld a,(.src)
        ld c,a
        jr .vrow
.vlast: ld a,c                  ; the row coming in: blank
        call .rowaddr
        ld b,8
.vclr:  push bc
        push hl
        ld a,(_zxcWsW)
        ld b,a
        xor a
.vc1:   ld (hl),a
        inc l
        djnz .vc1
        pop hl
        inc h
        pop bc
        djnz .vclr
        jp .end

; HL = row A's top pixel line at column zxcWsCol (keeps DE).
.rowaddr:
        ld l,a
        and $18
        or $40
        ld h,a
        ld a,l
        and 7
        rrca
        rrca
        rrca
        ld l,a
        ld a,(_zxcWsCol)
        add a,l
        ld l,a
        ret

; HL = the attribute of row A, column zxcWsCol (keeps DE).
.attraddr:
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,(_zxcWsCol)
        add a,l
        ld l,a
        ld a,h
        adc a,$58
        ld h,a
        ret
.dir:   defb 0
.attr:  defb 0
.src:   defb 0
.end:
    END ASM
END SUB

SUB zxcWinScrollSet(dir AS UByte, row AS UByte, col AS UByte, width AS UByte, height AS UByte)
    zxcWsRow = row
    zxcWsCol = col
    zxcWsW = width
    zxcWsH = height
    zxcWinScroll(dir)
END SUB

SUB WinScrollLeft(row AS UByte, col AS UByte, width AS UByte, height AS UByte)
    zxcWinScrollSet(0, row, col, width, height)
END SUB

SUB WinScrollRight(row AS UByte, col AS UByte, width AS UByte, height AS UByte)
    zxcWinScrollSet(1, row, col, width, height)
END SUB

SUB WinScrollUp(row AS UByte, col AS UByte, width AS UByte, height AS UByte)
    zxcWinScrollSet(2, row, col, width, height)
END SUB

SUB WinScrollDown(row AS UByte, col AS UByte, width AS UByte, height AS UByte)
    zxcWinScrollSet(3, row, col, width, height)
END SUB

#pragma pop(case_insensitive)
