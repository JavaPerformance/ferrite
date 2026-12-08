' puttile.bas: zxc's own puttile library, written from zxbc's public
' documentation of its puttile.bas and its observed behaviour.
'
' putTile(x, y, graphicsAddr): a 2 x 2 character tile at column x, row y
' from 36 bytes: 16 pixel lines of two bytes (left, right; top line
' first), then the four attributes (top left, top right, bottom left,
' bottom right). Nothing is clipped at the screen's edges.
#pragma once
#pragma push(case_insensitive)
#pragma case_insensitive = true

' (A FASTCALL SUB with a UByte parameter on the stack overruns its frame
' in zxc: putTile passes the position as one UInteger, y * 256 + x.)
SUB FASTCALL zxcPutTile(yx AS UInteger, graphicsAddr AS UInteger)
    ASM
        ld b,h                  ; B = y
        ld c,l                  ; C = x
        pop hl                  ; the return address
        pop de                  ; DE = the tile
        push hl
        push bc
        call .row               ; the top row's 8 lines
        pop bc
        push bc
        inc b
        call .row               ; the bottom row's
        pop bc
        ld l,b                  ; the attributes: $5800 + y * 32 + x
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,l
        add a,c
        ld l,a
        ld a,h
        adc a,$58
        ld h,a
        ld a,(de)
        ld (hl),a
        inc de
        inc hl
        ld a,(de)
        ld (hl),a
        inc de
        ld bc,31
        add hl,bc
        ld a,(de)
        ld (hl),a
        inc de
        inc hl
        ld a,(de)
        ld (hl),a
        jr .end
; 8 lines of two bytes from DE at row B, column C.
.row:   ld a,b
        and $18
        or $40
        ld h,a
        ld a,b
        and 7
        rrca
        rrca
        rrca
        add a,c
        ld l,a
        ld b,8
.line:  ld a,(de)
        ld (hl),a
        inc de
        inc l
        ld a,(de)
        ld (hl),a
        inc de
        dec l
        inc h
        djnz .line
        ret
.end:
    END ASM
END SUB

SUB putTile(x AS UByte, y AS UByte, graphicsAddr AS UInteger)
    zxcPutTile(CAST(UInteger, y) * 256 + x, graphicsAddr)
END SUB

#pragma pop(case_insensitive)
