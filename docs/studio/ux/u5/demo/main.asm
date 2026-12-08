; U5.0 screenshots: a title in colour for Grab from the emulator.
        org 32768
start:  ld a,2
        call 5633               ; the upper screen (CHAN-OPEN)
        ld hl,text
print:  ld a,(hl)
        or a
        jr z,done
        rst 16
        inc hl
        jr print
done:   jr done
text:   db 22,4,8,16,2,19,1,"FERRITE"
        db 22,6,8,16,6,"GRAPHICS STUDIO"
        db 22,8,8,16,5,17,1,"  U5.0  "
        db 22,10,8,16,4,17,0,"\x90\x91 \x92\x93"
        db 0
