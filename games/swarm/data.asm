; Swarm: the sound tables (the Kit's sound module wants them) and the
; XOR graphics of the shots and bombs (spr_xor8's format).
;@ var gfx_shot:u8[]
;@ var gfx_bomb:u8[]
        include "gen/notes.asm"
MUS_INSTR:
        db 0,0
        include "gen/xor.asm"
