game_title: db "RELAY AT RED TARN",0
brief:
        db "RED TARN RELAY / ORIENTEERING",0
        db "Scout six numbered markers.",0
        db "Use O/P west/east, Q/A",0
        db "north/south. Reach the",0
        db "flashing stake and face an",0
        db "approach direction. SPACE",0
        db "plants. After six, your",0
        db "partner takes over. Return to",0
        db "the stakes in reverse; stand",0
        db "on each, face its recorded",0
        db "direction and press SPACE to",0
        db "read. Ghost dots retrace your",0
        db "first leg.",0
        db 255
controls:
        db "O/P west/east   Q/A north/south",0
        db "SPACE plant or read - retrace",0
        db "6.",0
        db 255

; One row of the 32-column playfield per line. Entries select the patterns below.
scenery:
        db 1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0
        db 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,0,0,0,0,0,0,0,0,3,0,0,0,0,0,0,0,0,0,0,0,0,3,0,0,0,0,0,0,0,0,0
        db 0,0,1,0,0,1,0,0,1,3,0,1,0,0,1,0,0,1,0,0,1,0,3,1,0,0,1,0,0,1,0,0
        db 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,0,0,0,0,0,0,0,0,0,0,2,2,2,2,2,2,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,1,0,0,1,0,0,1,0,0,1,2,2,1,2,2,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1
        db 0,0,0,0,0,0,0,0,0,0,0,2,2,2,2,2,2,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,0,0,0,0,0,0,0,0,0,0,2,2,2,2,2,2,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0
        db 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0
        db 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
t_empty equ 0
t_grass equ 1
t_lake equ 2
t_hill equ 3
t_stake equ 4
t_runner equ 5
t_ghost equ 6
t_marker equ 7
t_target equ 8
patterns:
        db $00,$00,$00,$00,$00,$00,$00,$00 ; empty
        db $00,$00,$00,$10,$54,$38,$10,$00 ; grass
        db $00,$22,$55,$88,$00,$44,$aa,$11 ; lake
        db $00,$18,$3c,$5a,$bd,$ff,$24,$00 ; hill
        db $18,$1e,$1f,$1e,$18,$18,$18,$3c ; stake
        db $18,$18,$3c,$58,$38,$14,$22,$42 ; runner
        db $00,$18,$00,$3c,$00,$24,$00,$42 ; ghost
        db $3c,$42,$81,$a5,$99,$81,$42,$3c ; marker
        db $ff,$81,$a5,$99,$99,$a5,$81,$ff ; target
colours: db 0,4,1,6,70,71,5,68,66
