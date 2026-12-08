; =====================================================================
; Glimmerwood: the title (menu, story, hi-score pages, fireflies, the
; attract-mode demo) and the game-over scene. Cold code in bank 0.
; The title is written into the tile map (tm_print) so the fireflies,
; which are ordinary kit sprites, fly over it without damaging it.
; =====================================================================
TITLE_PAGE_FRAMES equ 400       ; 8 seconds a page
TITLE_PAGES_DEMO  equ 3         ; pages shown before the demo

title_scene:
        call mus_stop
        xor a
        call db_enable
        ld (border),a
        out ($FE),a
        call spr_clear
        call bg_init
        ld a,(machine)
        or a
        jr z,.beep
        ld hl,pt3_title         ; 128K: zx-music's PT3 module and player
        call pt3_init
        ld hl,pt3_play
        call mus_external
        xor a                   ; (the page count starts at 0 here too)
        jr .tune
.beep:  ld hl,song_title        ; 48K: the kit's player, lead on the beeper
        call mus_play
        ld a,1
        ld (mus_beep),a
        xor a
        ld (mus_lead),a
.tune:
        ld (g_tcount),a
        call flies_init
.page:  call title_page
        ld hl,TITLE_PAGE_FRAMES
        ld (g_title),hl
.loop:  call frame_sync
        call bg_apply
        call spr_render
        call flies_update
        call menu_keys          ; A = next scene, or $FF
        cp $FF
        jr nz,.leave
        ld hl,(g_title)
        dec hl
        ld (g_title),hl
        ld a,h
        or l
        jr nz,.loop
        ; next page; after a few, the demo
        ld hl,g_tcount
        inc (hl)
        ld a,(hl)
        cp TITLE_PAGES_DEMO
        jr nc,.demo
        ld hl,g_tpage
        ld a,(hl)
        inc a
        cp 3
        jr c,.p
        xor a
.p:     ld (hl),a
        jr .page
.demo:  ld a,SC_DEMO
.leave: push af
        xor a
        ld (mus_beep),a
        ld hl,0
        call mus_external
        ld a,(machine)
        or a
        call nz,pt3_mute
        call mus_stop
        pop af
        ret

; title_page: build the whole title screen with page g_tpage.
title_page:
        ld hl,TILEMAP
        ld bc,768
        xor a
        call memset
        ld hl,ATTRBG
        ld bc,768
        xor a
        call memset
        ld hl,logo_text
        call tm_print_at
        ld hl,txt_tagline
        call tm_print_at
        ld a,(g_tpage)
        or a
        ld hl,txt_menu
        jr z,.p
        dec a
        ld hl,txt_story
        jr z,.p
        call hi_page            ; the table, into the map
        jr .foot
.p:     call tm_print_at
        ld a,(g_tpage)
        or a
        call z,menu_marks
        ld a,(g_tpage)
        or a
        call z,keys_line
.foot:  ld hl,txt_footer
        call tm_print_at
        ; draw it all
        call spr_clear
        call flies_show
        ld c,0
        ld e,24
        jp bg_draw_rows

; ---------------------------------------------------------------------
; tm_print_at: print text into TILEMAP/ATTRBG (codes as print_str; the
; text must start with a move, code 1). E = attribute (code 2 sets it).
; ---------------------------------------------------------------------
tm_print_at:
        ld e,$07
tm_print:
        ld d,0
.next:  ld a,(hl)
        inc hl
        or a
        ret z
        cp 4
        jr c,.ctrl
        push hl
        push af
        call bg_index
        ld a,h
        add a,ATTRBG/256
        ld h,a
        ld (hl),e
        sub ATTRBG/256-TILEMAP/256
        ld h,a
        pop af
        ld (hl),a
        pop hl
        inc b
        jr .next
.ctrl:  dec a
        jr nz,.c2
        ld b,(hl)
        inc hl
        ld c,(hl)
        inc hl
        ld d,b
        jr .next
.c2:    dec a
        jr nz,.c3
        ld e,(hl)
        inc hl
        jr .next
.c3:    ld b,d
        inc c
        jr .next

; menu_marks: highlight the selected control method.
menu_marks:
        ld a,(in_mode)
        cp CTRL_SIN2
        jr c,.r
        dec a                   ; Sinclair 2 shares Sinclair 1's line
.r:     add a,9
        ld c,a
        ld b,6
        call bg_index
        ld a,h
        add a,TILEMAP/256
        ld h,a
        ld (hl),21              ; arrow
        sub TILEMAP/256-ATTRBG/256
        ld h,a
        ld (hl),$C6             ; flashing yellow
        ; brighten the line
        ld b,9
.b:     push bc
        call bg_index
        ld a,h
        add a,ATTRBG/256
        ld h,a
        ld a,(hl)
        or $46
        ld (hl),a
        pop bc
        inc b
        ld a,b
        cp 30
        jr nz,.b
        ; Sinclair 1 or 2
        ld bc,29*256+11
        call bg_index
        ld a,h
        add a,TILEMAP/256
        ld h,a
        ld a,(in_mode)
        cp CTRL_SIN2
        ld a,"1"
        jr nz,.s
        ld a,"2"
.s:     ld (hl),a
        ret

; keys_line: rows 18-19 of the menu: the keyboard controls as they are
; now (redefinable): "MOVE: O P Q A" / "FLARE: SPACE  PAUSE: H".
keys_line:
        ld hl,txt_move
        call tm_print_at        ; (B, C: after it)
        ld hl,keys_order
.k:     ld a,(hl)
        inc a
        jr z,.f
        dec a
        push hl
        call .name
        pop hl
        inc hl
        inc b                   ; a space
        jr .k
.f:     ld hl,txt_flare
        call tm_print_at
        inc b
        ld a,4
        call .name
        ld hl,txt_pause
        jp tm_print
; .name: the name of control A's key at B, C. Keeps BC.
.name:  add a,a
        add a,in_keys&255
        ld l,a
        ld h,in_keys/256
        ld d,(hl)               ; (port high byte, bit): code = row * 5 + bit
        inc hl
        ld e,(hl)
        push bc
        ld c,0
        ld a,d
.row:   rrca
        jr nc,.r1
        inc c
        jr .row
.r1:    ld a,c
        add a,a
        add a,a
        add a,c
        ld c,a
        ld a,e
.bit:   rrca
        jr c,.b1
        inc c
        jr .bit
.b1:    ld a,c
        call key_name
        pop bc
        ld e,$03
        jp tm_print

; menu_keys: K J S C choose the controls, R redefines, ENTER or fire
; on the chosen controls starts. A = SC_GAME to start, else $FF.
; (Letters, so that a Sinclair 2 joystick, wired to keys 1-5, is not
; mistaken for menu choices.)
menu_keys:
        call scan_key
        cp $FF
        jr z,.fire
        cp 32                   ; K
        ld b,CTRL_KEYS
        jr z,.mode
        cp 33                   ; J
        ld b,CTRL_KEMP
        jr z,.mode
        cp 3                    ; C
        ld b,CTRL_CURS
        jr z,.mode
        cp 6                    ; S: Sinclair 1, again for Sinclair 2
        jr nz,.kr
        ld a,(in_mode)
        cp CTRL_SIN1
        ld b,CTRL_SIN2
        jr z,.mode
        ld b,CTRL_SIN1
        jr .mode
.kr:    cp 13                   ; R
        jr nz,.ke
        call redefine
        ld a,$FF
        ret
.ke:    cp 30                   ; ENTER
        jr z,.go
.fire:  call read_input
        and IN_FIRE
        jr nz,.go
        ld a,$FF
        ret
.go:    call wait_release
        ld a,SC_GAME
        ret
.mode:  ld a,b
        ld (in_mode),a
        ld hl,sfx_click
        ld a,1
        call sfx_play
        xor a
        ld (g_tpage),a
        call title_page
        ld hl,TITLE_PAGE_FRAMES
        ld (g_title),hl
        xor a
        ld (g_tcount),a
        call wait_release
        ld a,$FF
        ret

; wait_release: until no key (and no joystick fire) is pressed.
wait_release:
        call frame_sync
        call scan_key
        cp $FF
        jr nz,wait_release
        ld a,(in_mode)
        cp CTRL_KEMP
        ret nz
        xor a
        in a,($1F)
        and IN_FIRE
        jr nz,wait_release
        ret

; redefine: ask for the five keys.
redefine:
        call wait_release
        ld a,CTRL_KEYS
        ld (in_mode),a
        ld hl,$5800+9*32
        ld bc,8*32
        xor a
        call memset             ; blank the menu's attributes
        ld c,0                  ; control: 0 R, 1 L, 2 D, 3 U, 4 F
        ld hl,redef_order
.k:     push bc
        push hl
        ld a,(hl)
        ld c,a
        push bc
        ; prompt
        add a,a
        ld l,a
        ld h,0
        ld de,redef_names
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ld a,(sp_row)
        ld b,8
        ld e,$47
        ld c,a
        call print_str
.wait:  call frame_sync
        call scan_key
        cp $FF
        jr z,.wait
        pop bc
        push af
        call set_key
        pop af
        call key_name
        ld a,(sp_row)
        ld c,a
        ld b,20
        ld e,$46
        call print_str
        ld hl,sfx_click
        ld a,1
        call sfx_play
        call wait_release
        ld hl,sp_row
        inc (hl)
        pop hl
        inc hl
        pop bc
        inc c
        ld a,c
        cp 5
        jr nz,.k
        ld b,40
        call wait_frames
        ld a,9
        ld (sp_row),a
        xor a
        ld (g_tpage),a
        jp title_page
sp_row: db 9
redef_order: db 1,0,3,2,4
redef_names: dw txt_kr,txt_kl,txt_kd,txt_ku,txt_kf
txt_kr: db "RIGHT ...",0
txt_kl: db "LEFT  ...",0
txt_kd: db "DOWN  ...",0
txt_ku: db "UP    ...",0
txt_kf: db "FLARE ...",0

;; ---------------------------------------------------------------------
; Fireflies on the title: three Pips drifting on Lissajous-like paths.
; g_flies: per fly x phase, y phase, x speed, y speed.
; They fly *behind* the text: each frame every fly gets its own copy of
; its pre-shifted graphic in which the bytes over text cells (any cell
; whose glyph is not 0) are transparent (mask $FF, data 0), so the kit
; never draws a fly pixel into a text cell, and erasing (which redraws
; from the tile map) rewrites text cells unchanged.
; ---------------------------------------------------------------------
FLY_BUF     equ $5F90           ; 3 x 112: table (8 words) + one copy (96)
FLY_SIZE    equ 112
        assert FLY_BUF >= pt3_vars_end && FLY_BUF+3*FLY_SIZE <= LIGHT+768

flies_init:
        ld hl,flies_start
        ld de,g_flies
        ld bc,12
        ldir
        ret
flies_start:
        db 0,40,3,2
        db 90,10,2,3
        db 170,130,1,2

; flies_show: show the three (after the screen was drawn from the map).
flies_show:
        ld b,3
.s:     push bc
        ld a,b
        dec a
        ld bc,$7860
        ld hl,FLY_BUF
        ld de,$3847
        call spr_set
        pop bc
        djnz .s
        jr flies_update

flies_update:
        ld ix,SPR_TAB
        ld iy,g_flies
        ld hl,FLY_BUF
        ld (fly_buf),hl
        ld b,3
.f:     push bc
        ld a,(iy+0)
        add a,(iy+2)
        ld (iy+0),a
        call sine_big
        ld (ix+S_X),a
        ld a,(iy+1)
        add a,(iy+3)
        ld (iy+1),a
        call sine_big
        srl a
        add a,56
        ld (ix+S_Y),a
        ld a,(iy+0)             ; facing: x grows while cos > 0
        add a,64
        and $80
        ld (ix+E_F),a
        ld a,(g_tick)           ; wing beat (offset per fly)
        add a,b
        add a,b
        and 6
        call pip_wings          ; HL = frame
        call fly_frame
        ld de,SPR_SIZE
        add ix,de
        ld de,4
        add iy,de
        ld hl,(fly_buf)
        ld de,FLY_SIZE
        add hl,de
        ld (fly_buf),hl
        pop bc
        djnz .f
        ld hl,g_tick
        inc (hl)
        ret
fly_buf:    dw 0
fly_rows:   db 0,0,0            ; text in columns 0-2 (bits 5-7), per cell row
fly_row:    dw 0                ; -> this line's entry of fly_rows

; fly_frame: slot IX at S_X, S_Y; HL = its frame table. Builds the
; masked copy for x & 7 at (fly_buf) and points S_GFX at it.
fly_frame:
        ld a,(ix+S_X)
        and 7
        add a,a
        add a,l
        ld l,a
        adc a,h
        sub l
        ld h,a
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        push hl                 ; the pre-shifted copy
        ld hl,(fly_buf)
        ld (ix+S_GFX),l
        ld (ix+S_GFX+1),h
        ld e,l
        ld d,h
        ld bc,16
        add hl,bc               ; HL = where the copy goes
        ld b,8
.t:     ld a,l                  ; every x & 7 uses it
        ld (de),a
        inc de
        ld a,h
        ld (de),a
        inc de
        djnz .t
        ; text under the sprite: 3 cell rows x 3 columns
        ld hl,fly_rows
        ld (fly_row),hl
        ld c,(ix+S_Y)
        ld e,3
.r:     push hl
        ld d,0
        ld b,(ix+S_X)
        call .text
        ld a,b
        add a,8
        ld b,a
        call .text
        ld a,b
        add a,8
        ld b,a
        call .text
        pop hl
        ld (hl),d
        inc hl
        ld a,c
        add a,8
        ld c,a
        dec e
        jr nz,.r
        ld a,(fly_rows)
        ld hl,fly_rows+1
        or (hl)
        inc hl
        or (hl)                 ; (Z: no text at all)
        ld hl,(fly_buf)
        ld de,16
        add hl,de
        ex de,hl                ; DE = where the copy goes
        pop hl                  ; HL = the pre-shifted copy
        jr nz,.mask
        ld bc,96                ; no text near: a plain copy
        ldir
        ret
.mask:  ld a,(ix+S_Y)
        and 7
        ld c,a                  ; line within its cell row
        ld b,16
.ln:    push bc
        ld bc,(fly_row)
        ld a,(bc)
        ld c,a
        and $20
        add a,$FF               ; carry: text in column 0
        call .pair
        ld a,c
        and $40
        add a,$FF
        call .pair
        ld a,c
        and $80
        add a,$FF
        call .pair
        pop bc
        inc c
        ld a,c
        and 7
        jr nz,.same
        push hl
        ld hl,(fly_row)
        inc hl
        ld (fly_row),hl
        pop hl
.same:  djnz .ln
        ret
; one (mask, data) pair: copied, or transparent if carry
.pair:  jr c,.blank
        ld a,(hl)
        ld (de),a
        inc hl
        inc de
        ld a,(hl)
        ld (de),a
        inc hl
        inc de
        ret
.blank: ld a,$FF
        ld (de),a
        inc de
        xor a
        ld (de),a
        inc de
        inc hl
        inc hl
        ret
; .text: carry into D (via RR): the cell holding pixel B, C has a glyph
.text:  push hl
        call cell_glyph         ; keeps BC
        pop hl
        add a,$FF
        rr d
        ret

; sine_big: A = phase (0-255) -> A = 112 + 104 sin (8-216).
sine_big:
        rrca
        rrca
        rrca
        and 31
        ld hl,sine_wide
        add a,l
        ld l,a
        jr nc,.s
        inc h
.s:     ld a,(hl)
        ret

; ---------------------------------------------------------------------
; over_scene: GAME OVER, then the name entry if the score is good.
; ---------------------------------------------------------------------
over_scene:
        xor a
        call db_enable
        call spr_clear
        ld hl,$5800+9*32
        ld bc,6*32
        xor a
        call memset
        ld hl,txt_over
        ld bc,10*256+11
        ld e,$42
        call print_str
        ld b,100
        call wait_frames
        call hi_check           ; A = rank or $FF
        cp $FF
        jr z,.done
        call hi_enter
.done:  ld a,2
        ld (g_tpage),a          ; show the table first
        ld a,SC_TITLE
        ret

; ---- title texts ----
txt_tagline:
        db 1,3,6,2,$05,"KEEP THE LANTERNS BURNING",0
txt_menu:
        db 1,8,9,2,$07,"K  KEYBOARD"
        db 1,8,10,"J  KEMPSTON JOYSTICK"
        db 1,8,11,"S  SINCLAIR JOYSTICK 1"
        db 1,8,12,"C  CURSOR JOYSTICK"
        db 1,8,13,"R  REDEFINE KEYS"
        db 1,5,15,2,$46,"FIRE OR ENTER TO PLAY",0
txt_move:
        db 1,5,18,2,$03,"MOVE: ",0
txt_flare:
        db 1,5,19,2,$03,"FLARE:",0
txt_pause:
        db 2,$03,"  PAUSE: H",0
keys_order:
        db 1,0,3,2,$FF          ; left, right, up, down (in_keys: R L D U F)
txt_story:
        db 1,2,8,2,$47,"PIP THE FIREFLY MUST RELIGHT"
        db 1,2,9,"THE LANTERNS OF GLIMMERWOOD.",0
        db 0
txt_footer:
        db 1,4,22,2,$01,20," 2026  FERRITE GAME KIT",0
txt_over:
        db "GAME  OVER",0
