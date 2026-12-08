' fastplot.bas: zxc's own fastplot library, written from zxbc's public
' documentation of its fastplot.bas and its observed behaviour.
'
' fastPlotXOR(x, y): flips the pixel at (x, y) in PLOT's coordinates (y up
' from the bottom of the 192-line screen). fastPlotXORAttr(x, y, color):
' the same, and the pixel's cell takes the attribute color. A y above
' 191 does nothing. Neither changes PLOT's position (COORDS).
#pragma once
#pragma push(case_insensitive)
#pragma case_insensitive = true

' HL = the screen byte of (x = C, y = B), A = the pixel's bit; carry: y
' is off the screen.
SUB FASTCALL zxcFastPlotAddr()
    ASM
        jr .end
__zxc_lib_fplot_addr:
        ld a,191
        sub b
        ret c                   ; y > 191
        ld b,a                  ; B = the screen line
        and $C0
        rrca
        rrca
        rrca
        or $40
        ld h,a
        ld a,b
        and 7
        or h
        ld h,a
        ld a,b
        and $38
        rlca
        rlca
        ld l,a
        ld a,c
        rrca
        rrca
        rrca
        and $1F
        or l
        ld l,a
        ld a,c
        and 7
        ld b,a
        ld a,$80
        jr z,.bit
.sh:    rrca
        djnz .sh
.bit:   or a                    ; no carry
        ret
.end:
    END ASM
END SUB

' (A FASTCALL SUB with a UByte parameter on the stack overruns its frame
' in zxc: the position goes as one UInteger, y * 256 + x, the colour in
' a second one.)
SUB FASTCALL zxcFastPlot(yx AS UInteger)
    ASM
        ld b,h
        ld c,l
        call __zxc_lib_fplot_addr
        jr c,.end
        xor (hl)
        ld (hl),a
.end:
    END ASM
END SUB

SUB FASTCALL zxcFastPlotAttr(yx AS UInteger, color AS UInteger)
    ASM
        ld b,h
        ld c,l
        pop hl                  ; the return address
        pop de                  ; E = color
        push hl
        call __zxc_lib_fplot_addr
        jr c,.end
        xor (hl)
        ld (hl),a
        ld a,h                  ; the attribute: $58 + line / 64, same L
        rrca
        rrca
        rrca
        and 3
        or $58
        ld h,a
        ld (hl),e
.end:
    END ASM
END SUB

SUB fastPlotXOR(x AS UByte, y AS UByte)
    zxcFastPlot(CAST(UInteger, y) * 256 + x)
END SUB

SUB fastPlotXORAttr(x AS UByte, y AS UByte, color AS UByte)
    zxcFastPlotAttr(CAST(UInteger, y) * 256 + x, color)
END SUB

#pragma pop(case_insensitive)
