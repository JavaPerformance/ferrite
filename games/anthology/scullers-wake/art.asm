game_title: db "SCULLER'S WAKE",0
brief:
        db "SCULLER'S WAKE  /  CLUB REGATTA",0
        db "Alternate O/P oar strokes to",0
        db "row. Q/A take the lane above",0
        db "or below. Eight pairs of buoys",0
        db "mark a heat. Pass between the",0
        db "incoming buoys. Other shells",0
        db "leave a dotted wake. Cross it",0
        db "to gain distance quickly; a",0
        db "collision costs a life. Win",0
        db "three heats before time runs",0
        db "out.",0
        db 255
controls:
        db "O/P alternate strokes  Q/A",0
        db "lanes",0
        db "Thread the next pair of buoys.",0
        db 255

; One row of the 32-column playfield per line. Entries select the patterns below.
scenery:
        db 2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2
        db 0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0
        db 0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0
        db 0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0
        db 0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0
        db 0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0
        db 0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1
        db 1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0
        db 0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0
        db 0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0
        db 0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0
        db 0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0
        db 0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0,0,0,1,0,0,0,0
        db 2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2,2
t_empty equ 0
t_water equ 1
t_bank equ 2
t_buoy equ 3
t_boat equ 4
t_rival equ 5
t_wake equ 6
t_gate equ 7
t_far_buoy equ 8
patterns:
        db $00,$00,$00,$00,$00,$00,$00,$00 ; empty
        db $00,$00,$00,$22,$55,$88,$00,$00 ; water
        db $3c,$66,$ff,$5a,$ff,$00,$55,$ff ; bank
        db $18,$3c,$3c,$7e,$7e,$7e,$18,$ff ; buoy
        db $00,$00,$06,$7f,$ff,$7f,$06,$00 ; boat
        db $00,$08,$1c,$3f,$ff,$3f,$1c,$08 ; rival
        db $00,$00,$00,$91,$48,$04,$00,$00 ; wake
        db $00,$18,$3c,$7e,$18,$18,$18,$00 ; gate
        db $00,$10,$38,$38,$7c,$7c,$38,$00 ; smaller approaching buoy
colours: db 0,1,4,70,71,66,69,68,6
