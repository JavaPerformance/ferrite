' putchars.bas: zxc's own putchars library, written from zxbc's public
' documentation of its putchars.bas and its observed behaviour. x is the
' column, y the row of the top left character cell; width and height
' count cells. A zero width or height does nothing.
'
' putChars(x, y, width, height, dataAddress): 8 bytes per cell (top line
' first), a column of cells after another (down the leftmost column
' first). putCharsOverMode(x, y, width, height, overMode, dataAddress):
' the same, overMode 0 replacing the screen's bytes, 1 XOR, 2 AND, 3 OR
' (only its low two bits count). getChars(x, y, width, height, address):
' the cells' bytes into memory, in putChars' order.
' paint(x, y, width, height, attribute): every cell's attribute.
' paintData(x, y, width, height, address) / getPaintData(...): the
' attributes from / into memory, a row of cells after another.
#pragma once
#pragma push(case_insensitive)
#pragma case_insensitive = true

' mode 0-3: put (replace, XOR, AND, OR); 4: get. (All UInteger: a
' FASTCALL SUB with a UByte parameter on the stack overruns its frame in
' zxc.)
SUB FASTCALL zxcPutChars(x AS UInteger, y AS UInteger, width AS UInteger, height AS UInteger, mode AS UInteger, address AS UInteger)
    ASM
        ld a,l
        ld (.cx),a
        pop hl                  ; the return address
        ld (.ret),hl
        pop hl
        ld a,l
        ld (.y),a
        pop bc                  ; C = columns left
        pop hl
        ld a,l
        ld (.h),a
        pop hl
        ld a,l
        ld (.mode),a
        pop de                  ; DE = the bytes
        ld hl,(.ret)
        push hl
        ld a,c
        or a
        jr z,.done
        ld a,(.h)
        or a
        jr z,.done
.col:   push bc
        ld a,(.y)
        ld (.cy),a
        ld a,(.h)
        ld b,a
.cell:  push bc
        ld a,(.cy)              ; HL = the cell's top line
        ld c,a
        and $18
        or $40
        ld h,a
        ld a,c
        and 7
        rrca
        rrca
        rrca
        ld l,a
        ld a,(.cx)
        add a,l
        ld l,a
        ld b,8
.line:  ld a,(.mode)
        ld c,a
        bit 2,c
        jr z,.put
        ld a,(hl)               ; get
        ld (de),a
        jr .moved
.put:   ld a,(de)
        bit 1,c
        jr nz,.andor
        bit 0,c
        jr z,.store
        xor (hl)
        jr .store
.andor: bit 0,c
        jr nz,.or
        and (hl)
        jr .store
.or:    or (hl)
.store: ld (hl),a
.moved: inc de
        inc h
        djnz .line
        ld hl,.cy
        inc (hl)
        pop bc
        djnz .cell
        ld hl,.cx
        inc (hl)
        pop bc
        dec c
        jr nz,.col
        jr .done
.ret:   defw 0
.cx:    defb 0
.cy:    defb 0
.y:     defb 0
.h:     defb 0
.mode:  defb 0
.done:
    END ASM
END SUB

SUB putChars(x AS UByte, y AS UByte, width AS UByte, height AS UByte, dataAddress AS UInteger)
    zxcPutChars(x, y, width, height, 0, dataAddress)
END SUB

SUB putCharsOverMode(x AS UByte, y AS UByte, width AS UByte, height AS UByte, overMode AS UByte, dataAddress AS UInteger)
    zxcPutChars(x, y, width, height, overMode bAND 3, dataAddress)
END SUB

SUB getChars(x AS UByte, y AS UByte, width AS UByte, height AS UByte, address AS UInteger)
    zxcPutChars(x, y, width, height, 4, address)
END SUB

' mode 0: fill with value; 1: from memory at address; 2: into memory.
SUB zxcPaint(x AS UByte, y AS UByte, width AS UByte, height AS UByte, mode AS UByte, value AS UByte, address AS UInteger)
    DIM r AS UByte
    DIM c AS UByte
    DIM a AS UInteger
    IF width = 0 OR height = 0 THEN RETURN
    FOR r = 0 TO height - 1
        a = 22528 + (CAST(UInteger, y) + r) * 32 + x
        FOR c = 0 TO width - 1
            IF mode = 0 THEN
                POKE a, value
            ELSEIF mode = 1 THEN
                POKE a, PEEK(address)
                address = address + 1
            ELSE
                POKE address, PEEK(a)
                address = address + 1
            END IF
            a = a + 1
        NEXT c
    NEXT r
END SUB

SUB paint(x AS UByte, y AS UByte, width AS UByte, height AS UByte, attribute AS UByte)
    zxcPaint(x, y, width, height, 0, attribute, 0)
END SUB

SUB paintData(x AS UByte, y AS UByte, width AS UByte, height AS UByte, address AS UInteger)
    zxcPaint(x, y, width, height, 1, 0, address)
END SUB

SUB getPaintData(x AS UByte, y AS UByte, width AS UByte, height AS UByte, address AS UInteger)
    zxcPaint(x, y, width, height, 2, 0, address)
END SUB

#pragma pop(case_insensitive)
