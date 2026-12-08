; Saltglass: the front end (Kit 5) in contended RAM after the Kit's
; blocks (COLD up to the game's code at $7600), as in Swarm and Low
; Orbit; and the memory above $C000 (48K: all of it plain, uncontended
; RAM). The view is drawn into a 4 KB shadow buffer (W3_ERASE 3) and
; copied to the screen; the wireframe module's blocks, the pixel and
; maths tables, the models and view.asm, saving and the recording live
; up there so the main block has room for the game.
;@ var sg_game:fe_game readonly
;@ var sg_best:hs_entry[] readonly
;@ var m_crawler:u8[] readonly
;@ var m_dart:u8[] readonly
;@ var m_manta:u8[] readonly
;@ var m_shard:u8[] readonly
;@ var m_pylon:u8[] readonly

W3_SHADOW   equ $C000           ; the view's drawing buffer (4 KB)
W3_VARS     equ $D000           ; wire.asm's variables (a page)
W3_VC       equ $D100           ; its vertex cache (512 bytes)
GX_TAB      equ $D300           ; pixel.asm's tables (1280 bytes)
MX_QSQ      equ $D800           ; maths.asm's quarter squares (1 KB)
MX_SIN      equ $DC00           ; and sines (768 bytes)
HIGH_CODE   equ $DF00           ; the models and view.asm
COLD        equ $65C0
SCN_FADE    equ $7500

        include "gen/notes.asm"
MUS_INSTR:
        db 0,0

        org COLD
        include "../kit/input2.asm"
        include "../kit/replay.asm"
        include "../kit/hiscore.asm"
        include "../kit/scene.asm"
        include "../kit/ui.asm"
        include "../kit/front.asm"
        include "../kit/input.asm"      ; (not hot: the main block has no room)

sg_game:
        dw _start, _frame, _pilot, _title
        dw _game_over, _score
        dw REC_BUF, REC_SIZE
        dw sg_ticker, sg_file
        db $45, $30             ; the pages: bright cyan; the choice: black on yellow
        db 24                   ; three seconds after the end

sg_best:                        ; BCD scores, initials
        db $00,$50,$00,"SAL"
        db $00,$40,$00,"GLS"
        db $00,$30,$00,"FLT"
        db $00,$20,$00,"BRN"
        db $00,$10,$00,"CRW"
        assert HS_N = 5 && HS_BYTES = 3 && HS_NAME = 3
sg_file:
        db "SALTGLAS",0          ; (up to 8 letters: save.asm)
sg_ticker:
        db "SALTGLASS  -  THE BRINE FLATS FUSED TO GLASS IN THE LAST WAR, AND THE "
        db "MINING CRAWLERS NEVER STOPPED DIGGING. NOW THEY HUNT. TAKE THE TANK OUT, "
        db "KEEP THE GLASS SHARDS BETWEEN YOU AND THEIR SHELLS, WATCH THE RADAR.  "
        db "O P TURN, Q A DRIVE, SPACE FIRES, H PAUSES.        ",0
cold_end:
        assert cold_end <= SCN_FADE
        assert SCN_VARS+16 <= COLD && UI_VARS+32 <= COLD
        assert FE_VARS+24 <= COLD && REC_VARS+12 <= COLD && HS_VARS+2 <= COLD
        assert HS_TAB+HS_N*HS_SIZE <= COLD && IN2_VARS+4 <= COLD && SAV_VARS+64 <= COLD

        org HIGH_CODE
        include "gen/models.asm"
        include "view.asm"
        include "../kit/maths.asm"      ; (up here: the main block has no room)
        include "../kit/save.asm"
REC_BUF:                        ; the recording, up to the glyphs
REC_SIZE    equ GLYPHS-REC_BUF
        assert REC_SIZE >= $400         ; (1.2 KB: about 40 s of play)

        org GLYPHS
        include "gen/glyphs.asm"
