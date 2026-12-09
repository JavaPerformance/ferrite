game_title: db "HALF-LIGHT OBSERVATORY",0
brief:
        db "HALF-LIGHT / DOUBLE REFRACTOR",0
        db "Set two mirrors to split a",0
        db "star. O/P rotate A; its gears",0
        db "move B. Q/A fine-tune B",0
        db "independently. Move both stars",0
        db "onto the crosses. Three",0
        db "shutters along the lower rail",0
        db "blink as they cross. Expose",0
        db "with SPACE while all three",0
        db "glow. Develop three plates to",0
        db "finish.",0
        db 255
controls:
        db "O/P mirror A    Q/A mirror B",0
        db "SPACE expose on lit shutters.",0
        db 255

; One row of the 32-column playfield per line. Entries select the patterns below.
scenery:
        db 1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0
        db 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0
        db 0,0,2,2,2,2,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1
        db 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,0,2,2,2,2,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0
        db 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
        db 0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0,1,0,0
        db 0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0
t_empty equ 0
t_sky equ 1
t_beam equ 2
t_lens equ 3
t_star equ 4
t_focus equ 5
t_open equ 6
t_closed equ 7
t_trail equ 8
patterns:
        db $00,$00,$00,$00,$00,$00,$00,$00 ; empty
        db $00,$00,$10,$00,$00,$00,$00,$02 ; sky
        db $00,$00,$00,$7e,$7e,$00,$00,$00 ; beam
        db $18,$3c,$7e,$db,$db,$7e,$3c,$18 ; lens
        db $10,$10,$54,$38,$fe,$38,$54,$10 ; star
        db $81,$42,$24,$18,$18,$24,$42,$81 ; focus
        db $00,$3c,$42,$5a,$5a,$42,$3c,$00 ; open
        db $7e,$7e,$42,$7e,$7e,$42,$7e,$7e ; closed
        db $00,$00,$18,$3c,$3c,$18,$00,$00 ; trail
colours: db 0,1,5,69,71,70,68,66,69
