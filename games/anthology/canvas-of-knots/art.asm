game_title: db "CANVAS OF KNOTS",0
brief:
        db "CANVAS OF KNOTS  /  HIGH QUARRY",0
        db "Carry two loads across the",0
        db "ravine. Hold O/P to swing left",0
        db "or right. SPACE knots the rope",0
        db "to a hook within two columns",0
        db "of your hands. Move past the",0
        db "next hook to raise the sacks.",0
        db "Watch the three birds. Reach",0
        db "the last hook to land cargo.",0
        db "Three crossings win the",0
        db "contract.",0
        db 255
controls:
        db "O/P swing   SPACE throw at hook",0
        db "Hook both loads across the",0
        db "ravine.",0
        db 255

; One row of the 32-column playfield per line. Entries select the patterns below.
scenery:
        db 8,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,8,0,0
        db 0,0,0,0,0,0,0,0,0,0,0,0,8,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,0,0,3,0,0,0,0,0,3,0,0,0,0,0,3,0,0,0,0,0,3,0,0,8,0,0,3,0,0,0,0
        db 2,2,0,0,0,0,0,8,2,2,0,0,0,0,0,0,2,2,0,0,0,0,0,0,2,2,0,0,0,0,0,0
        db 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,8,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,0,8,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,8
        db 1,1,0,0,0,0,0,0,0,0,0,0,0,0,8,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1,1
        db 1,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,8,0,0,0,1,1
        db 1,1,0,0,0,0,0,0,0,8,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1,1
        db 1,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,8,0,0,0,0,0,0,0,0,1,1
        db 1,1,0,0,8,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1,1
        db 1,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,8,0,0,0,0,0,0,0,0,0,0,0,0,0,1,1
        db 1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
        db 1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1
t_empty equ 0
t_rock equ 1
t_cloud equ 2
t_peg equ 3
t_climber equ 4
t_rope equ 5
t_sack equ 6
t_bird equ 7
t_drop equ 8
patterns:
        db $00,$00,$00,$00,$00,$00,$00,$00 ; empty
        db $ff,$db,$bd,$fa,$a7,$df,$fb,$ad ; rock
        db $00,$00,$0c,$1e,$77,$ff,$00,$00 ; cloud
        db $18,$18,$7e,$5a,$18,$18,$00,$00 ; peg
        db $18,$3c,$18,$7e,$18,$3c,$24,$66 ; climber
        db $10,$10,$08,$08,$04,$04,$02,$02 ; rope
        db $3c,$18,$3c,$7e,$7e,$5a,$7e,$3c ; sack
        db $00,$81,$66,$3c,$18,$00,$00,$00 ; bird
        db $00,$00,$04,$00,$00,$40,$00,$00 ; drop
colours: db 0,6,5,70,71,70,68,66,1
