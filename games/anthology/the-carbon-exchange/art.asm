game_title: db "THE CARBON EXCHANGE",0
brief:
        db "CARBON EXCHANGE  /  NIGHT PRESS",0
        db "Two drums counter-rotate.",0
        db "Match a ticket to the drum",0
        db "with its dots. O/P select a",0
        db "strip. Q delays it. SPACE cuts",0
        db "when the tips line up. A locks",0
        db "both drums once per edition.",0
        db "Cut three proofs per edition.",0
        db "Edition 2 reject the marked",0
        db "fake. Edition 3 feeds",0
        db "alternating strips in reverse.",0
        db "Three misses end play.",0
        db 255
controls:
        db "O/P strip   Q delay   A brake",0
        db "SPACE cuts on aligned tips",0
        db "One dot: top. Two: bottom.",0
        db 255

; One row of the 32-column playfield per line. Entries select the patterns below.
scenery:
        db 1,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,1
        db 1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1
        db 3,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,3
        db 1,12,0,0,0,0,0,12,0,0,0,0,0,0,12,0,0,0,0,0,0,12,0,0,0,0,0,0,12,0,0,1
        db 1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1
        db 3,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,3
        db 1,12,0,0,0,0,0,12,0,0,0,0,0,0,12,0,0,0,0,0,0,12,0,0,0,0,0,0,12,0,0,1
        db 1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1
        db 3,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,3
        db 1,12,0,0,0,0,0,12,0,0,0,0,0,0,12,0,0,0,0,0,0,12,0,0,0,0,0,0,12,0,0,1
        db 1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1
        db 3,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,3
        db 1,12,0,0,0,0,0,12,0,0,0,0,0,0,12,0,0,0,0,0,0,12,0,0,0,0,0,0,12,0,0,1
        db 1,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,13,1
t_empty equ 0
t_steel equ 1
t_belt equ 2
t_spool equ 3
t_drum_a equ 4
t_drum_b equ 5
t_sheet_a equ 6
t_sheet_b equ 7
t_shears equ 8
t_counterfeit equ 9
t_dry equ 10
t_tape equ 11
t_brace equ 12
t_crossbar equ 13
t_cut equ 14
t_proof equ 15
patterns:
        db $00,$00,$00,$00,$00,$00,$00,$00 ; empty
        db $ff,$81,$bd,$a5,$a5,$bd,$81,$ff ; steel
        db $00,$00,$00,$ff,$55,$aa,$ff,$00 ; belt
        db $3c,$66,$e7,$c3,$c3,$e7,$66,$3c ; spool
        db $18,$3c,$7e,$5a,$7e,$3c,$18,$00 ; drum_a
        db $66,$ff,$db,$ff,$ff,$db,$ff,$66 ; drum_b
        db $ff,$81,$bd,$81,$99,$99,$81,$ff ; sheet_a
        db $ff,$81,$a5,$a5,$81,$a5,$81,$ff ; sheet_b
        db $c3,$66,$3c,$18,$3c,$66,$42,$00 ; shears
        db $ff,$81,$c3,$a5,$99,$a5,$c3,$ff ; counterfeit
        db $18,$18,$7e,$18,$3c,$24,$3c,$00 ; dry
        db $00,$00,$00,$ee,$00,$00,$00,$00 ; tape
        db $24,$24,$24,$18,$18,$18,$00,$00 ; belt support
        db $ff,$c3,$a5,$99,$99,$a5,$c3,$ff ; crossed press framing
        db $40,$61,$33,$1e,$1c,$3e,$63,$41 ; closed shears
        db $3e,$7f,$61,$5d,$41,$5d,$41,$7f ; finished proofs
colours: db 0,69,5,70,70,69,70,69,71,66,68,7,1,5,71,70
