gfx_skimmer:
        dw gfx_skimmer_0,gfx_skimmer_0,gfx_skimmer_2,gfx_skimmer_2,gfx_skimmer_4,gfx_skimmer_4,gfx_skimmer_6,gfx_skimmer_6
        db 3+128,7,8,3,249,253,14,7  ; W | FH_NARROW, H, hotspot, hitbox
gfx_skimmer_0:
        db $0F,$80,$87,$00
        db $02,$E0,$01,$30
        db $00,$78,$00,$FC
        db $00,$3F,$00,$FE
        db $00,$7F,$00,$F0
        db $00,$E1,$07,$80
        db $0C,$80,$3F,$00
gfx_skimmer_2:
        db $C3,$20,$E1,$00,$FF,$00
        db $C0,$38,$80,$0C,$7F,$00
        db $C0,$1E,$00,$3F,$3F,$00
        db $C0,$0F,$00,$FF,$3F,$80
        db $C0,$1F,$00,$FC,$3F,$00
        db $C0,$38,$01,$60,$FF,$00
        db $C3,$20,$0F,$00,$FF,$00
gfx_skimmer_4:
        db $F0,$08,$F8,$00,$7F,$00
        db $F0,$0E,$20,$03,$1F,$00
        db $F0,$07,$00,$8F,$0F,$C0
        db $F0,$03,$00,$FF,$0F,$E0
        db $F0,$07,$00,$FF,$0F,$00
        db $F0,$0E,$00,$18,$7F,$00
        db $F0,$08,$C3,$00,$FF,$00
gfx_skimmer_6:
        db $FC,$02,$3E,$00,$1F,$00
        db $FC,$03,$08,$80,$07,$C0
        db $FC,$01,$00,$E3,$03,$F0
        db $FC,$00,$00,$FF,$03,$F8
        db $FC,$01,$00,$FF,$03,$C0
        db $FC,$03,$00,$86,$1F,$00
        db $FC,$02,$30,$00,$FF,$00
gfx_skimmer_l:
        dw gfx_skimmer_l_0,gfx_skimmer_l_0,gfx_skimmer_l_2,gfx_skimmer_l_2,gfx_skimmer_l_4,gfx_skimmer_l_4,gfx_skimmer_l_6,gfx_skimmer_l_6
        db 3+128,7,7,3,250,253,14,7  ; W | FH_NARROW, H, hotspot, hitbox
gfx_skimmer_l_0:
        db $E1,$00,$F0,$01
        db $80,$0C,$40,$07
        db $00,$3F,$00,$1E
        db $00,$7F,$00,$FC
        db $00,$0F,$00,$FE
        db $E0,$01,$00,$87
        db $FC,$00,$30,$01
gfx_skimmer_l_2:
        db $F8,$00,$7C,$00,$3F,$40
        db $E0,$03,$10,$01,$3F,$C0
        db $C0,$0F,$00,$C7,$3F,$80
        db $C0,$1F,$00,$FF,$3F,$00
        db $C0,$03,$00,$FF,$3F,$80
        db $F8,$00,$00,$61,$3F,$C0
        db $FF,$00,$0C,$00,$3F,$40
gfx_skimmer_l_4:
        db $FE,$00,$1F,$00,$0F,$10
        db $F8,$00,$04,$C0,$0F,$70
        db $F0,$03,$00,$F1,$0F,$E0
        db $F0,$07,$00,$FF,$0F,$C0
        db $F0,$00,$00,$FF,$0F,$E0
        db $FE,$00,$00,$18,$0F,$70
        db $FF,$00,$C3,$00,$0F,$10
gfx_skimmer_l_6:
        db $FF,$00,$87,$00,$C3,$04
        db $FE,$00,$01,$30,$03,$1C
        db $FC,$00,$00,$FC,$03,$78
        db $FC,$01,$00,$FF,$03,$F0
        db $FC,$00,$00,$3F,$03,$F8
        db $FF,$00,$80,$06,$03,$1C
        db $FF,$00,$F0,$00,$C3,$04
gfx_harvester_a:
        dw gfx_harvester_a_0,gfx_harvester_a_0,gfx_harvester_a_2,gfx_harvester_a_2,gfx_harvester_a_4,gfx_harvester_a_4,gfx_harvester_a_6,gfx_harvester_a_6
        db 3+128,11,8,5,250,251,12,10  ; W | FH_NARROW, H, hotspot, hitbox
gfx_harvester_a_0:
        db $C0,$07,$03,$E0
        db $80,$1F,$01,$F8
        db $80,$39,$01,$9C
        db $80,$3F,$01,$FC
        db $80,$1F,$01,$F8
        db $C0,$0A,$03,$50
        db $C0,$09,$01,$48
        db $C0,$11,$01,$24
        db $C0,$12,$01,$14
        db $C0,$0A,$01,$24
        db $E0,$09,$01,$10
gfx_harvester_a_2:
        db $F0,$01,$00,$F8,$FF,$00
        db $E0,$07,$00,$FE,$7F,$00
        db $E0,$0E,$00,$67,$7F,$00
        db $E0,$0F,$00,$FF,$7F,$00
        db $E0,$07,$00,$FE,$7F,$00
        db $F0,$02,$00,$94,$FF,$00
        db $F0,$02,$00,$52,$7F,$00
        db $F0,$04,$00,$49,$7F,$00
        db $F0,$04,$00,$85,$7F,$00
        db $F0,$02,$00,$89,$7F,$00
        db $F8,$02,$00,$44,$7F,$00
gfx_harvester_a_4:
        db $FC,$00,$00,$7E,$3F,$00
        db $F8,$01,$00,$FF,$1F,$80
        db $F8,$03,$00,$99,$1F,$C0
        db $F8,$03,$00,$FF,$1F,$C0
        db $F8,$01,$00,$FF,$1F,$80
        db $FC,$00,$00,$A5,$3F,$00
        db $FC,$00,$00,$94,$1F,$80
        db $FC,$01,$00,$12,$1F,$40
        db $FC,$01,$00,$21,$1F,$40
        db $FC,$00,$00,$A2,$1F,$40
        db $FE,$00,$00,$91,$1F,$00
gfx_harvester_a_6:
        db $FF,$00,$00,$1F,$0F,$80
        db $FE,$00,$00,$7F,$07,$E0
        db $FE,$00,$00,$E6,$07,$70
        db $FE,$00,$00,$FF,$07,$F0
        db $FE,$00,$00,$7F,$07,$E0
        db $FF,$00,$00,$29,$0F,$40
        db $FF,$00,$00,$25,$07,$20
        db $FF,$00,$00,$44,$07,$90
        db $FF,$00,$00,$48,$07,$50
        db $FF,$00,$00,$28,$07,$90
        db $FF,$00,$80,$24,$07,$40
gfx_harvester_b:
        dw gfx_harvester_b_0,gfx_harvester_b_0,gfx_harvester_b_2,gfx_harvester_b_2,gfx_harvester_b_4,gfx_harvester_b_4,gfx_harvester_b_6,gfx_harvester_b_6
        db 3+128,11,8,5,250,251,12,10  ; W | FH_NARROW, H, hotspot, hitbox
gfx_harvester_b_0:
        db $C0,$07,$03,$E0
        db $80,$1F,$01,$F8
        db $80,$39,$01,$9C
        db $80,$3F,$01,$FC
        db $80,$1F,$01,$F8
        db $C0,$0A,$03,$50
        db $C0,$12,$01,$48
        db $C0,$12,$01,$24
        db $C0,$09,$01,$24
        db $E0,$09,$01,$14
        db $E0,$04,$01,$90
gfx_harvester_b_2:
        db $F0,$01,$00,$F8,$FF,$00
        db $E0,$07,$00,$FE,$7F,$00
        db $E0,$0E,$00,$67,$7F,$00
        db $E0,$0F,$00,$FF,$7F,$00
        db $E0,$07,$00,$FE,$7F,$00
        db $F0,$02,$00,$94,$FF,$00
        db $F0,$04,$00,$92,$7F,$00
        db $F0,$04,$00,$89,$7F,$00
        db $F0,$02,$00,$49,$7F,$00
        db $F8,$02,$00,$45,$7F,$00
        db $F8,$01,$00,$24,$7F,$00
gfx_harvester_b_4:
        db $FC,$00,$00,$7E,$3F,$00
        db $F8,$01,$00,$FF,$1F,$80
        db $F8,$03,$00,$99,$1F,$C0
        db $F8,$03,$00,$FF,$1F,$C0
        db $F8,$01,$00,$FF,$1F,$80
        db $FC,$00,$00,$A5,$3F,$00
        db $FC,$01,$00,$24,$1F,$80
        db $FC,$01,$00,$22,$1F,$40
        db $FC,$00,$00,$92,$1F,$40
        db $FE,$00,$00,$91,$1F,$40
        db $FE,$00,$00,$49,$1F,$00
gfx_harvester_b_6:
        db $FF,$00,$00,$1F,$0F,$80
        db $FE,$00,$00,$7F,$07,$E0
        db $FE,$00,$00,$E6,$07,$70
        db $FE,$00,$00,$FF,$07,$F0
        db $FE,$00,$00,$7F,$07,$E0
        db $FF,$00,$00,$29,$0F,$40
        db $FF,$00,$00,$49,$07,$20
        db $FF,$00,$00,$48,$07,$90
        db $FF,$00,$00,$24,$07,$90
        db $FF,$00,$80,$24,$07,$50
        db $FF,$00,$80,$12,$07,$40
gfx_lancer:
        dw gfx_lancer_0,gfx_lancer_0,gfx_lancer_2,gfx_lancer_2,gfx_lancer_4,gfx_lancer_4,gfx_lancer_6,gfx_lancer_6
        db 3+128,5,8,2,249,254,14,5  ; W | FH_NARROW, H, hotspot, hitbox
gfx_lancer_0:
        db $00,$07,$1F,$00
        db $00,$FF,$00,$C0
        db $00,$FF,$00,$FE
        db $00,$FF,$00,$C0
        db $00,$07,$1F,$00
gfx_lancer_2:
        db $C0,$01,$07,$C0,$FF,$00
        db $C0,$3F,$00,$F0,$3F,$00
        db $C0,$3F,$00,$FF,$3F,$80
        db $C0,$3F,$00,$F0,$3F,$00
        db $C0,$01,$07,$C0,$FF,$00
gfx_lancer_4:
        db $F0,$00,$01,$70,$FF,$00
        db $F0,$0F,$00,$FC,$0F,$00
        db $F0,$0F,$00,$FF,$0F,$E0
        db $F0,$0F,$00,$FC,$0F,$00
        db $F0,$00,$01,$70,$FF,$00
gfx_lancer_6:
        db $FC,$00,$00,$1C,$7F,$00
        db $FC,$03,$00,$FF,$03,$00
        db $FC,$03,$00,$FF,$03,$F8
        db $FC,$03,$00,$FF,$03,$00
        db $FC,$00,$00,$1C,$7F,$00
gfx_lancer_l:
        dw gfx_lancer_l_0,gfx_lancer_l_0,gfx_lancer_l_2,gfx_lancer_l_2,gfx_lancer_l_4,gfx_lancer_l_4,gfx_lancer_l_6,gfx_lancer_l_6
        db 3+128,5,7,2,250,254,14,5  ; W | FH_NARROW, H, hotspot, hitbox
gfx_lancer_l_0:
        db $F8,$00,$00,$E0
        db $00,$03,$00,$FF
        db $00,$7F,$00,$FF
        db $00,$03,$00,$FF
        db $F8,$00,$00,$E0
gfx_lancer_l_2:
        db $FE,$00,$00,$38,$3F,$00
        db $C0,$00,$00,$FF,$3F,$C0
        db $C0,$1F,$00,$FF,$3F,$C0
        db $C0,$00,$00,$FF,$3F,$C0
        db $FE,$00,$00,$38,$3F,$00
gfx_lancer_l_4:
        db $FF,$00,$80,$0E,$0F,$00
        db $F0,$00,$00,$3F,$0F,$F0
        db $F0,$07,$00,$FF,$0F,$F0
        db $F0,$00,$00,$3F,$0F,$F0
        db $FF,$00,$80,$0E,$0F,$00
gfx_lancer_l_6:
        db $FF,$00,$E0,$03,$03,$80
        db $FC,$00,$00,$0F,$03,$FC
        db $FC,$01,$00,$FF,$03,$FC
        db $FC,$00,$00,$0F,$03,$FC
        db $FF,$00,$E0,$03,$03,$80
gfx_spinner_a:
        dw gfx_spinner_a_0,gfx_spinner_a_0,gfx_spinner_a_2,gfx_spinner_a_2,gfx_spinner_a_4,gfx_spinner_a_4,gfx_spinner_a_6,gfx_spinner_a_6
        db 3+128,10,8,5,250,251,12,10  ; W | FH_NARROW, H, hotspot, hitbox
gfx_spinner_a_0:
        db $F8,$03,$1F,$C0
        db $F8,$01,$1F,$80
        db $88,$01,$11,$80
        db $80,$23,$01,$C4
        db $80,$3E,$01,$7C
        db $80,$3E,$01,$7C
        db $80,$23,$01,$C4
        db $88,$01,$11,$80
        db $F8,$01,$1F,$80
        db $F8,$03,$1F,$C0
gfx_spinner_a_2:
        db $FE,$00,$07,$F0,$FF,$00
        db $FE,$00,$07,$60,$FF,$00
        db $E2,$00,$04,$60,$7F,$00
        db $E0,$08,$00,$F1,$7F,$00
        db $E0,$0F,$00,$9F,$7F,$00
        db $E0,$0F,$00,$9F,$7F,$00
        db $E0,$08,$00,$F1,$7F,$00
        db $E2,$00,$04,$60,$7F,$00
        db $FE,$00,$07,$60,$FF,$00
        db $FE,$00,$07,$F0,$FF,$00
gfx_spinner_a_4:
        db $FF,$00,$81,$3C,$FF,$00
        db $FF,$00,$81,$18,$FF,$00
        db $F8,$00,$81,$18,$1F,$00
        db $F8,$02,$00,$3C,$1F,$40
        db $F8,$03,$00,$E7,$1F,$C0
        db $F8,$03,$00,$E7,$1F,$C0
        db $F8,$02,$00,$3C,$1F,$40
        db $F8,$00,$81,$18,$1F,$00
        db $FF,$00,$81,$18,$FF,$00
        db $FF,$00,$81,$3C,$FF,$00
gfx_spinner_a_6:
        db $FF,$00,$E0,$0F,$7F,$00
        db $FF,$00,$E0,$06,$7F,$00
        db $FE,$00,$20,$06,$47,$00
        db $FE,$00,$00,$8F,$07,$10
        db $FE,$00,$00,$F9,$07,$F0
        db $FE,$00,$00,$F9,$07,$F0
        db $FE,$00,$00,$8F,$07,$10
        db $FE,$00,$20,$06,$47,$00
        db $FF,$00,$E0,$06,$7F,$00
        db $FF,$00,$E0,$0F,$7F,$00
gfx_spinner_b:
        dw gfx_spinner_b_0,gfx_spinner_b_0,gfx_spinner_b_2,gfx_spinner_b_2,gfx_spinner_b_4,gfx_spinner_b_4,gfx_spinner_b_6,gfx_spinner_b_6
        db 3+128,10,8,5,250,251,12,10  ; W | FH_NARROW, H, hotspot, hitbox
gfx_spinner_b_0:
        db $83,$30,$C1,$0C
        db $81,$18,$81,$18
        db $C0,$0C,$03,$30
        db $E0,$07,$07,$E0
        db $F0,$02,$0F,$40
        db $F0,$02,$0F,$40
        db $E0,$07,$07,$E0
        db $C0,$0C,$03,$30
        db $81,$18,$81,$18
        db $83,$30,$C1,$0C
gfx_spinner_b_2:
        db $E0,$0C,$F0,$03,$7F,$00
        db $E0,$06,$60,$06,$7F,$00
        db $F0,$03,$00,$0C,$FF,$00
        db $F8,$01,$01,$F8,$FF,$00
        db $FC,$00,$03,$90,$FF,$00
        db $FC,$00,$03,$90,$FF,$00
        db $F8,$01,$01,$F8,$FF,$00
        db $F0,$03,$00,$0C,$FF,$00
        db $E0,$06,$60,$06,$7F,$00
        db $E0,$0C,$F0,$03,$7F,$00
gfx_spinner_b_4:
        db $F8,$03,$3C,$00,$1F,$C0
        db $F8,$01,$18,$81,$1F,$80
        db $FC,$00,$00,$C3,$3F,$00
        db $FE,$00,$00,$7E,$7F,$00
        db $FF,$00,$00,$24,$FF,$00
        db $FF,$00,$00,$24,$FF,$00
        db $FE,$00,$00,$7E,$7F,$00
        db $FC,$00,$00,$C3,$3F,$00
        db $F8,$01,$18,$81,$1F,$80
        db $F8,$03,$3C,$00,$1F,$C0
gfx_spinner_b_6:
        db $FE,$00,$0F,$C0,$07,$30
        db $FE,$00,$06,$60,$07,$60
        db $FF,$00,$00,$30,$0F,$C0
        db $FF,$00,$80,$1F,$1F,$80
        db $FF,$00,$C0,$09,$3F,$00
        db $FF,$00,$C0,$09,$3F,$00
        db $FF,$00,$80,$1F,$1F,$80
        db $FF,$00,$00,$30,$0F,$C0
        db $FE,$00,$06,$60,$07,$60
        db $FE,$00,$0F,$C0,$07,$30
gfx_harvester_pulse:
        dw gfx_harvester_a
        db 6
        dw gfx_harvester_b
        db 6
        dw ANIM_GOTO
        db 0
gfx_spinner_turn:
        dw gfx_spinner_a
        db 4
        dw gfx_spinner_b
        db 4
        dw ANIM_GOTO
        db 0
