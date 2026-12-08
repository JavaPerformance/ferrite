; =====================================================================
; Glimmerwood: texts and sound effects (in RAM below $8000: readable
; with either 128K bank paged, so the ISR and the HUD can use them).
; =====================================================================

; ---- sound effects: steps of (frames, period, sweep, flags) ----------
; flags: bit 0 noise, bit 1 low octave, bit 2 hold the AY volume,
;        bits 4-7 AY volume. See games/kit/sound.asm.
sfx_lamp:   db 3,90,0,$F4, 3,70,0,$E4, 3,56,0,$D4, 8,44,-2,$C0, 0
sfx_flare:  db 5,16,4,$F5, 18,40,6,$D1, 0
sfx_pop:    db 2,24,0,$F1, 7,70,18,$E0, 0
sfx_chirp:  db 3,36,-5,$C4, 3,28,-3,$A0, 0
sfx_die:    db 30,36,4,$F6, 20,170,3,$F2, 0
sfx_dew:    db 2,30,0,$F4, 2,22,0,$F4, 2,17,0,$E4, 8,14,0,$D0, 0
sfx_warn:   db 5,110,0,$B4, 0
sfx_tick:   db 1,26,0,$90, 0
sfx_extra:  db 4,80,0,$F4, 4,64,0,$F4, 4,53,0,$F4, 4,40,0,$F4, 12,32,0,$F0, 0
sfx_dim:    db 10,40,6,$C3, 0
sfx_fizzle: db 6,120,12,$81, 0
sfx_drop:   db 8,20,9,$A0, 0
sfx_click:  db 2,50,0,$C0, 0

; ---- texts (print_str codes: 1 col,row = move; 2 attr; 3 newline) ----
txt_hud:    db 1,0,0,"SCORE",1,14,0,"HI",1,0,1,"GLOW",1,5,1,13,1,22,1,14,0
txt_night:  db "NIGHT",0
txt_ready:  db "GET READY",0
txt_demo:   db "  DEMO   ",0
txt_paused: db "PAUSED",0
txt_dawn:   db "DAWN BREAKS",3,2,$46," ALL LIT!",0
