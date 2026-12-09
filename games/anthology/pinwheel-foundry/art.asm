game_title: db "PINWHEEL FOUNDRY",0
brief:
        db "PINWHEEL FOUNDRY / CASTING FLOOR",0
        db "Two rings turn around the die.",0
        db "O/P select the glowing air",0
        db "jet. Q blows the casting one",0
        db "cell away from that jet.",0
        db "Centre it. SPACE releases when",0
        db "both markers are on the same",0
        db "or adjacent teeth. Each new",0
        db "mould starts off-centre. Three",0
        db "good castings win the day.",0
        db 255
controls:
        db "O/P pick a jet     Q blow",0
        db "Centre metal. SPACE on",0
        db "alignment.",0
        db 255

; One row of the 32-column playfield per line. Entries select the patterns below.
scenery:
        db 1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        db 1,0,0,0,0,2,0,0,0,0,0,3,0,0,0,0,3,0,2,0,0,3,0,0,0,0,0,0,0,0,0,1
        db 1,0,0,0,0,0,0,3,0,2,0,0,0,0,0,0,0,0,0,0,0,0,2,0,0,3,0,0,0,0,0,1
        db 1,0,0,0,0,0,0,0,0,0,0,0,0,2,0,0,0,0,0,0,0,0,0,0,0,0,2,0,0,0,0,1
        db 1,0,0,0,3,0,0,0,0,0,0,0,0,0,0,0,0,2,0,0,0,0,0,0,0,0,0,0,3,0,2,1
        db 1,0,0,0,0,0,0,0,2,0,0,0,0,0,0,0,0,0,0,0,0,2,0,0,0,0,0,0,0,0,0,1
        db 1,0,0,0,0,0,0,0,0,0,0,0,2,0,0,0,0,0,0,0,0,0,0,0,0,2,0,0,0,0,0,1
        db 1,0,0,2,3,0,0,0,0,0,0,0,0,0,0,0,2,0,0,0,0,0,0,0,0,0,0,0,3,2,0,1
        db 1,0,0,0,0,0,0,2,0,0,0,0,0,0,0,0,0,0,0,0,2,0,0,0,0,0,0,0,0,0,0,1
        db 1,0,0,0,3,0,0,0,0,0,0,2,0,0,0,0,0,0,0,0,0,0,0,0,2,0,0,0,3,0,0,1
        db 1,0,2,0,0,0,0,0,0,0,0,0,0,0,0,2,0,0,0,0,0,0,0,0,0,0,0,0,2,0,0,1
        db 1,0,0,0,0,0,2,3,0,0,0,0,0,0,0,0,0,0,0,2,0,0,0,0,0,3,0,0,0,0,0,1
        db 1,0,0,0,0,0,0,0,0,0,2,3,0,0,0,0,3,0,0,0,0,3,0,2,0,0,0,0,0,0,0,1
        db 1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
t_empty equ 0
t_iron equ 1
t_filing equ 2
t_ring equ 3
t_metal equ 4
t_jet equ 5
t_hotjet equ 6
t_outer equ 7
t_inner equ 8
t_centre equ 9
patterns:
        db $00,$00,$00,$00,$00,$00,$00,$00 ; empty
        db $ff,$81,$99,$a5,$a5,$99,$81,$ff ; iron
        db $00,$10,$00,$00,$04,$00,$00,$00 ; filing
        db $3c,$42,$99,$bd,$bd,$99,$42,$3c ; ring
        db $18,$3c,$7e,$ff,$ff,$7e,$3c,$18 ; metal
        db $81,$c3,$66,$3c,$18,$18,$18,$00 ; jet
        db $c3,$e7,$7e,$3c,$18,$18,$18,$00 ; hotjet
        db $66,$ff,$db,$ff,$ff,$ff,$ff,$66 ; outer
        db $3c,$42,$99,$81,$81,$99,$42,$3c ; inner
        db $18,$18,$18,$ff,$ff,$18,$18,$18 ; centre
colours: db 0,5,2,5,70,7,66,70,69,4
