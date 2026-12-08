; The sound module's tables, an empty instrument list (no music yet), and
; the shot's and the bombs' XOR graphics (gen/ is made by Ferrite).
;@ var gfx_shot:u8[]
;@ var gfx_bomb:u8[]
        include "gen/notes.asm"
MUS_INSTR:
        db 0,0
        include "gen/xor.asm"
