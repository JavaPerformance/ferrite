; =====================================================================
; Glimmerwood: the game scene (levels, the frame loop, Pip, states).
; =====================================================================

ACC     equ 3           ; Pip's acceleration (1/32 pixel per frame per frame)
FRIC    equ 2           ; friction when no direction is held
MAXV    equ 44          ; top speed (1/32 pixel per frame): 1.4 px/frame
FLARE_COST equ 24
GLOW_MAX equ 128

; ---------------------------------------------------------------------
; Scenes: a game, or the attract-mode demo (the autopilot plays).
; ---------------------------------------------------------------------
demo_scene:
        ld a,1
        ld (g_demo),a
        ld hl,1500              ; 30 seconds
        ld (g_demot),hl
        ld a,(g_demolv)         ; each demo plays the next garden
        ld b,a
        inc a
        and NLEVELS-1
        ld (g_demolv),a
        ld a,b
        jr game_start
game_scene:
        xor a
        ld (g_demo),a
        ld a,(g_levsel)
game_start:                     ; A = first garden
        ld (g_level),a
        ld a,3
        ld (g_lives),a
        xor a
        ld (g_score),a
        ld (g_score+1),a
        ld (g_score+2),a
        ld (g_night),a
        ld (g_dbg_level),a
        ld (g_dbg_deaths),a
        ld hl,0
        ld (g_dbg_loops),hl
        ld (g_dbg_over),hl
        ld a,$02
        ld (g_extra),a          ; first extra life at 20000
        ld a,$FF
        ld (g_rank),a
        ld hl,hi_table          ; best score for the HUD
        ld de,g_hiscore
        ld bc,3
        ldir
.level: call level_start
.loop:  call game_frame
        ld a,(g_state)
        cp ST_OVER
        jr z,.over
        cp ST_QUIT
        jr z,.quit
        cp ST_DAWN
        jr nz,.loop
        ld a,(g_timer)
        or a
        jr nz,.loop
        ; dawn finished: next level
        ld hl,g_dbg_level
        inc (hl)
        ld a,(g_demo)
        or a
        jr nz,.quit             ; the demo plays one level
        ld a,(g_level)
        inc a
        cp NLEVELS
        jr c,.nl
        ld hl,g_night           ; all gardens lit: the next night is harder
        inc (hl)
        xor a
.nl:    ld (g_level),a
        jr .level
.over:  call game_end
        ld a,SC_OVER
        ret
.quit:  call game_end
        ld a,SC_TITLE
        ret

game_end:
        call pf_reset
        call mus_stop
        call sfx_stop
        xor a
        jp db_enable

; ---------------------------------------------------------------------
; game_frame: one 50 Hz frame: draw, then think.
; ---------------------------------------------------------------------
game_frame:
        ld hl,(overruns)
        push hl
        call frame_sync
        pop de
        ld hl,(overruns)
        or a
        sbc hl,de
        jr z,.ontime
        ld hl,(g_dbg_over)
        inc hl
        ld (g_dbg_over),hl
.ontime:
        call db_flip
        call db_begin
        call bg_apply
        call spr_render
        call flare_draw         ; (attributes only: after the sprites)
        call hud_draw
        call dawn_draw
        call db_end
        ld hl,(g_dbg_loops)
        inc hl
        ld (g_dbg_loops),hl
        ld hl,g_tick
        inc (hl)
        call game_input
        ld a,(g_state)
        or a                    ; ST_PLAY
        jr nz,.notplay
        call pip_update
        call enemies_update
        call flare_update
        call dew_update
        call collide
        call check_dawn
        jr .common
.notplay:
        cp ST_DYING
        jr nz,.nd
        call dying_update
        jr .common
.nd:    cp ST_DAWN
        call z,dawn_update
.common:
        call light_update
        jp sync_sprites

; ---------------------------------------------------------------------
; game_input: read the controls (or the autopilot in the demo).
; ---------------------------------------------------------------------
game_input:
        ld a,(g_demo)
        or a
        jr nz,.demo
        ld a,(g_cheat)
        bit 2,a
        jr nz,.auto
        ld a,$BF                ; H: pause
        in a,($FE)
        and $10
        call z,pause
        jp read_input
.demo:  call any_key            ; a key ends the demo
        jr nz,.stop
        ld hl,(g_demot)
        dec hl
        ld (g_demot),hl
        ld a,h
        or l
        jr z,.stop
.auto:  call autopilot          ; A = bits
        ld b,a
        ld a,(in_now)
        cpl
        and b
        ld (in_new),a
        ld a,b
        ld (in_now),a
        ret
.stop:  ld a,ST_QUIT
        ld (g_state),a
        xor a
        ld (in_now),a
        ld (in_new),a
        ret

; pause: everything holds (the music hushes, the border goes blue) until
; H is pressed again.
pause:
        call .release
        ld a,(mus_on)
        push af
        xor a
        ld (mus_on),a
        ld a,1
        out ($FE),a
.wait:  call frame_sync
        ld a,$BF
        in a,($FE)
        and $10
        jr nz,.wait
        call .release
        pop af
        ld (mus_on),a
        xor a
        out ($FE),a
        ret
.release:
        call frame_sync
        ld a,$BF
        in a,($FE)
        and $10
        jr z,.release
        ret

; ---------------------------------------------------------------------
; level_start: build level g_level and play its intro.
; ---------------------------------------------------------------------
level_start:
        call mus_stop
        xor a
        call db_enable          ; single screen while building
        ld a,0
        ld (border),a
        out ($FE),a
        call spr_clear
        call bg_init
        ; level header
        ld a,(g_level)
        add a,a
        ld l,a
        ld h,0
        ld de,level_table
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ld (g_lname),hl
.name:  ld a,(hl)               ; skip the name
        inc hl
        or a
        jr nz,.name
        ld a,(hl)
        ld (g_pipx0),a
        inc hl
        ld a,(hl)
        ld (g_pipy0),a
        inc hl
        ; lanterns
        push hl
        ld hl,LANT
        ld bc,6*LSIZE
        xor a
        call memset
        pop hl
        ld a,(hl)
        inc hl
        ld (g_nlant),a
        ld b,a
        ld de,LANT
.lan:   ld a,(hl)
        ld (de),a               ; column
        inc hl
        inc de
        ld a,(hl)
        ld (de),a               ; row
        inc hl
        ld a,e
        add a,LSIZE-1
        ld e,a
        djnz .lan
        ; entities: clear, then enemies from the header
        push hl
        ld hl,ENT
        ld bc,8*ESIZE
        xor a
        call memset
        pop hl
        ld a,(hl)
        inc hl
        or a
        jr z,.noen
        ld b,a
        ld ix,ENT+ESIZE
.en:    ld a,(hl)
        ld (ix+E_TYPE),a
        inc hl
        ld a,(hl)
        ld (ix+E_HX),a
        ld (ix+E_X),a
        inc hl
        ld a,(hl)
        ld (ix+E_HY),a
        ld (ix+E_Y),a
        inc hl
        push bc
        push hl
        call enemy_spawn
        pop hl
        pop bc
        ld de,ESIZE
        add ix,de
        djnz .en
.noen:  ld a,(hl)               ; dewdrop spots
        ld (g_ndew),a
        inc hl
        ld (g_dews),hl
        add a,a
        ld e,a
        ld d,0
        add hl,de               ; -> compressed map
        ld de,TILEMAP+64
        call dzx0
        ; HUD rows of the map: blank
        ld hl,TILEMAP
        ld bc,64
        xor a
        call memset
        ; no light
        ld hl,LIGHT
        ld bc,768
        xor a
        call memset
        ; background attributes: class palette at light 0; HUD rows white
        ld hl,ATTRBG
        ld bc,64
        ld a,$07
        call memset
        ld hl,TILEMAP+64
        ld de,ATTRBG+64
        ld bc,704
.ab:    ld a,(hl)
        push hl
        ld l,a
        ld h,glyph_class/256
        ld a,(hl)               ; class * 4
        ld hl,pal_table
        add a,l
        ld l,a
        jr nc,.ab1
        inc h
.ab1:   ld a,(hl)
        pop hl
        ld (de),a
        inc hl
        inc de
        dec bc
        ld a,b
        or c
        jr nz,.ab
        ; Pip
        ld ix,ENT
        ld (ix+E_TYPE),ET_PIP
        call pip_respawn
        call pf_map             ; new walls: the autopilot searches anew
        ; state
        xor a
        ld (g_state),a
        ld (g_flare),a
        ld (g_flr),a
        ld (g_flr+1),a
        ld (g_dawntxt),a
        ld (g_lit),a
        ld (g_warn),a
        ld hl,0
        ld (g_frames),hl
        ld a,$FF
        ld (g_jobl),a
        ld a,96
        ld (g_glow),a
        ld hl,500
        ld (g_dewt),hl
        xor a
        ld (g_dewon),a
        ld a,(g_night)          ; enemy speed: 0, 1, 2... per night
        cp 3
        jr c,.sp
        ld a,3
.sp:    ld (g_speed),a
        ; draw: playfield hidden (attributes black), HUD, then reveal
        xor a
        call cls
        ld c,2
        ld e,22
        call bg_draw_rows
        ld hl,$5840
        ld bc,704
        xor a
        call memset             ; hide the garden
        call hud_full
        call level_banner
        call level_reveal
        call hud_full           ; (the banner and reveal used the HUD rows' screen)
        call kit_copy_screen
        ld a,1
        call db_enable
        ld hl,song_game
        call mus_play
        jp frame_sync           ; start the frame clock afresh: the first
                                ; game frame gets a whole frame (else it
                                ; overran when the build ended late in one)

; level_reveal: copy ATTRBG to the screen one column per frame.
level_reveal:
        ld c,0
.col:   push bc
        call frame_sync
        pop bc
        ld b,22
        ld hl,ATTRBG+64
        ld de,$5840
        ld a,l
        add a,c
        ld l,a
        ld a,e
        add a,c
        ld e,a
.cell:  ld a,(hl)
        ld (de),a
        push bc
        ld bc,32
        add hl,bc
        ex de,hl
        add hl,bc
        ex de,hl
        pop bc
        djnz .cell
        inc c
        ld a,c
        cp 32
        jr nz,.col
        ret

; ---------------------------------------------------------------------
; Pip
; ---------------------------------------------------------------------
pip_respawn:
        ld ix,ENT
        ld a,(g_pipx0)
        ld (ix+E_X),a
        ld a,(g_pipy0)
        ld (ix+E_Y),a
        xor a
        ld (ix+E_XF),a
        ld (ix+E_YF),a
        ld (ix+E_VX),a
        ld (ix+E_VY),a
        ld (ix+E_ST),a
        ld a,100
        ld (g_inv),a
        ret

; pip_update: steering with inertia, walls, glow, flare, lanterns.
pip_update:
        ld ix,ENT
        ld a,(in_now)
        ld c,a
        ; horizontal velocity
        ld a,(ix+E_VX)
        ld b,a
        bit 0,c
        jr z,.nr
        add a,ACC
        jp .xc
.nr:    bit 1,c
        jr z,.nl
        sub ACC
        jp .xc
.nl:    call friction
.xc:    call clampv
        ld (ix+E_VX),a
        ; vertical velocity
        ld a,(ix+E_VY)
        ld b,a
        bit 2,c
        jr z,.nd
        add a,ACC
        jp .yc
.nd:    bit 3,c
        jr z,.nu
        sub ACC
        jp .yc
.nu:    call friction
.yc:    call clampv
        ld (ix+E_VY),a
        ; facing
        ld a,(ix+E_VX)
        or a
        jr z,.face
        rla
        sbc a,a
        and 1
        ld (ix+E_F),a           ; 1 = facing left
.face:  ; move x
        ld l,(ix+E_XF)
        ld h,(ix+E_X)
        ld a,(ix+E_VX)
        call add_vel
        push hl
        ld b,h
        ld c,(ix+E_Y)
        call pip_blocked
        pop hl
        jr z,.xok
        ld a,(ix+E_VX)          ; bump: bounce back a little
        sra a
        neg
        ld (ix+E_VX),a
        jr .ymove
.xok:   ld (ix+E_XF),l
        ld (ix+E_X),h
.ymove: ld l,(ix+E_YF)
        ld h,(ix+E_Y)
        ld a,(ix+E_VY)
        call add_vel
        push hl
        ld b,(ix+E_X)
        ld c,h
        call pip_blocked
        pop hl
        jr z,.yok
        ld a,(ix+E_VY)
        sra a
        neg
        ld (ix+E_VY),a
        jr .moved
.yok:   ld (ix+E_YF),l
        ld (ix+E_Y),h
.moved: inc (ix+E_A)
        ; glow: recharge in light, drain in the dark
        call pip_cell_light
        cp 2
        jr c,.dark
        ld a,(g_glow)
        cp GLOW_MAX
        jr nc,.glowed
        inc a
        ld (g_glow),a
        jr .glowed
.dark:  ld a,(g_cheat)
        bit 1,a
        jr nz,.glowed
        ld hl,g_drain
        inc (hl)
        ld a,(hl)
        cp 9
        jr c,.glowed
        ld (hl),0
        ld a,(g_glow)
        or a
        jr z,.out
        dec a
        ld (g_glow),a
        cp 24
        jr nc,.glowed
        ld a,(g_warn)           ; low glow: a warning beep now and then
        or a
        jr nz,.glowed
        ld a,50
        ld (g_warn),a
        ld hl,sfx_warn
        ld a,1
        call sfx_play
        jr .glowed
.out:   jp pip_die              ; the light went out
.glowed:
        ld hl,g_warn
        ld a,(hl)
        or a
        jr z,.nw
        dec (hl)
.nw:    ; flare
        ld a,(in_new)
        and IN_FIRE
        jr z,.nf
        call flare_start
.nf:    ; lanterns
        call pip_lanterns
        ld hl,g_inv
        ld a,(hl)
        or a
        ret z
        dec (hl)
        ret

; friction: A = B = velocity -> slowed towards 0.
friction:
        ld a,b
        or a
        ret z
        jp m,.neg
        sub FRIC
        ret nc
        xor a
        ret
.neg:   add a,FRIC
        ret nc
        xor a
        ret

; clampv: A = velocity -> limited to +-MAXV.
clampv:
        bit 7,a
        jr nz,.neg
        cp MAXV
        ret c
        ld a,MAXV
        ret
.neg:   cp -MAXV
        ret nc
        ld a,-MAXV
        ret

; add_vel: HL = position (H pixel, L fraction) + A (1/32 pixel, signed).
add_vel:
        ld e,a
        rla
        sbc a,a
        ld d,a
        ex de,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,de
        ret

; pip_blocked: NZ if Pip at B = x, C = y would touch a wall (or leave
; the playfield): a solid cell anywhere under his hitbox, x+2..x+13,
; y+3..y+12 (two or three cells across, two or three down; testing only
; its corners, 11 and 9 pixels apart, let him slip into a hedge one cell
; thick, and stick there). Keeps BC, DE.
pip_blocked:
        ld a,c
        cp 17
        jr c,.yes
        cp 177
        jr nc,.yes
        ld a,b
        cp 240
        jr nc,.yes
        push bc
        push de
        ld a,c
        add a,3                 ; top: y+3
        ld e,a
        and $F8
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl               ; its row * 32
        ld a,b
        add a,2                 ; left: x+2
        ld d,a
        rrca
        rrca
        rrca
        and $1F
        or l
        ld l,a
        ld a,h
        add a,TILEMAP/256
        ld h,a                  ; HL = the top left cell
        ld a,d
        and 7
        cp 5                    ; columns: 3 when x+2 is at 5-7 in its
        ld a,3                  ; cell (12 pixels wide), else 2
        sbc a,0
        ld b,a
        ld a,e
        and 7
        cp 7                    ; rows: 3 when y+3 is at 7 (10 high)
        ld a,3
        sbc a,0
        ld c,a
        ld d,glyph_flags/256
.row:   push hl
        push bc
.cell:  ld e,(hl)
        ld a,(de)
        rrca                    ; bit 0: solid
        jr c,.hit
        inc l
        djnz .cell
        pop bc
        pop hl
        ld a,l
        add a,32
        ld l,a
        jr nc,.nc
        inc h
.nc:    dec c
        jr nz,.row
        xor a                   ; Z: clear
        jr .out
.hit:   pop bc
        pop hl
        or 1
.out:   pop de
        pop bc
        ret
.yes:   or 1
        ret

; solid_at: NZ if pixel B = x, C = y is in a solid cell. Keeps BC.
solid_at:
        call cell_glyph
        ld l,a
        ld h,glyph_flags/256
        ld a,(hl)
        and 1
        ret

; cell_glyph: A = glyph of the cell holding pixel B, C; HL = its map
; address. Keeps BC.
cell_glyph:
        ld a,c
        and $F8
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        ld a,b
        rrca
        rrca
        rrca
        and $1F
        or l
        ld l,a
        ld a,h
        add a,TILEMAP/256
        ld h,a
        ld a,(hl)
        ret

; pip_cell_light: A = light level at Pip's centre.
pip_cell_light:
        ld a,(ENT+E_X)
        add a,8
        ld b,a
        ld a,(ENT+E_Y)
        add a,8
        ld c,a
; light_at: A = light level of the cell holding pixel B, C. Keeps BC.
light_at:
        ld a,c
        and $F8
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        ld a,b
        rrca
        rrca
        rrca
        and $1F
        or l
        ld l,a
        ld a,h
        add a,LIGHT/256
        ld h,a
        ld a,(hl)
        ret

; pip_lanterns: light any lantern Pip is touching.
pip_lanterns:
        ld a,(ENT+E_X)
        add a,8
        ld d,a                  ; Pip's centre
        ld a,(ENT+E_Y)
        add a,8
        ld e,a
        ld iy,LANT
        ld a,(g_nlant)
        ld b,a
.l:     ld a,(iy+L_COL)
        add a,a
        add a,a
        add a,a                 ; lantern left edge
        sub 10
        ld c,a
        ld a,d
        sub c
        cp 36                   ; centre within [left-10, left+26)
        jr nc,.n
        ld a,(iy+L_ROW)
        add a,a
        add a,a
        add a,a
        sub 10
        ld c,a
        ld a,e
        sub c
        cp 36
        jr nc,.n
        ld a,(iy+L_TGT)
        cp 3
        jr z,.n
        ; light it (to full)
        ld a,(iy+L_STR)
        or a
        ld (iy+L_TGT),3
        ld (iy+L_SNUFF),0
        ld (iy+L_STEP),1
        push bc
        push de
        ld de,$0100             ; 100 points for a dark lantern
        jr z,.pts
        ld de,$0050             ; 50 for rekindling one
.pts:   call score_add
        ld hl,sfx_lamp
        ld a,3
        call sfx_play
        call hud_dirty_lamps
        pop de
        pop bc
.n:     push de
        ld de,LSIZE
        add iy,de
        pop de
        djnz .l
        ret

; pip_die: lose the light.
pip_die:
        ld a,(g_cheat)
        bit 0,a
        ret nz
        ld a,ST_DYING
        ld (g_state),a
        ld a,80
        ld (g_timer),a
        ld hl,g_dbg_deaths
        inc (hl)
        xor a
        ld (g_flare),a
        ld hl,sfx_die
        ld a,9
        jp sfx_play

; dying_update: Pip bursts; then the next life or game over.
dying_update:
        ld hl,g_timer
        dec (hl)
        ret nz
        ld hl,g_lives
        dec (hl)
        call hud_dirty_lives
        ld a,(hl)
        or a
        jr z,.over
        call pip_respawn
        ld a,(g_glow)
        cp 80
        jr nc,.g
        ld a,80
        ld (g_glow),a
.g:     call enemies_reset
        xor a
        ld (g_state),a
        ret
.over:  ld a,ST_OVER
        ld (g_state),a
        ld hl,song_over
        call mus_play
        ; let the dirge play over the garden
        ld b,150
.w:     push bc
        call game_frame_idle
        pop bc
        djnz .w
        ret

; game_frame_idle: a frame that only draws (used while a jingle plays).
game_frame_idle:
        call frame_sync
        call db_flip
        call db_begin
        call bg_apply
        call spr_render
        call flare_draw         ; (attributes only: after the sprites)
        call hud_draw
        call dawn_draw
        call db_end
        call light_update
        jp sync_sprites

; check_dawn: every lantern at full strength -> the level is done.
check_dawn:
        ld a,(g_cheat)          ; (tests: stay in this garden)
        and 8
        ret nz
        ld a,(g_nlant)
        ld b,a
        ld a,(g_lit)
        cp b
        ret nz
        ld a,(g_jobl)           ; not while a lantern's light is being
        inc a                   ; stamped (that frame is busy enough):
        ret nz                  ; a frame or two later
        ld a,ST_DAWN
        ld (g_state),a
        ld a,200
        ld (g_timer),a
        xor a
        ld (g_flare),a
        call enemies_vanish
        ld a,2                  ; the message, on each screen (see dawn_draw)
        ld (g_dawntxt),a
        ret                     ; (the jingle starts next frame: dawn_update)

; dawn_draw: in the drawing phase: "DAWN BREAKS" on this screen (one
; screen a frame: printing on both at once would cost a frame).
dawn_draw:
        ld a,(g_dawntxt)
        or a
        ret z
        ld a,(g_timer)          ; once the creatures have gone (a quiet frame)
        cp 181
        ret nc
        ld a,(g_dawntxt)
        dec a
        ld (g_dawntxt),a
        ld a,(ENT+E_Y)          ; in rows clear of Pip
        cp 88
        ld bc,11*256+17
        jr c,.p
        ld c,6
.p:     ld hl,txt_dawn
        ld e,$C6
        jp print_str

; dawn_update: count the bonus (glow x 10, and 500 for every lantern
; burning at full strength) into the score.
dawn_update:
        ld a,(g_timer)
        cp 200
        jr nz,.lamps
        ld hl,song_dawn
        call mus_play
        ld a,(g_timer)
.lamps: ; frames 199, 198, ...: one lantern each
        cpl
        add a,200               ; 199 - timer = lantern index
        ld b,a
        ld a,(g_nlant)
        dec a
        cp b
        jr c,.tally
        ld a,b
        call lant_iy
        ld a,(iy+L_STR)
        cp 3
        jr nz,.tally
        ld de,$0500
        call score_add
        ld hl,sfx_lamp
        ld a,2
        call sfx_play
.tally:
        ld a,(g_timer)
        cp 160
        jr nc,.wait
        ld a,(g_glow)
        or a
        jr z,.wait
        sub 2
        jr nc,.g
        xor a
.g:     ld (g_glow),a
        ld de,$0020
        call score_add
        ld a,(g_tick)
        and 3
        jr nz,.wait
        ld hl,sfx_tick
        ld a,1
        call sfx_play
.wait:  ld hl,g_timer
        dec (hl)
        ret

; score_add: DE = BCD points (D hundreds pair, E tens/units pair).
score_add:
        ld a,(g_demo)
        or a
        ret nz
        ld hl,g_score+2
        ld a,(hl)
        add a,e
        daa
        ld (hl),a
        dec hl
        ld a,(hl)
        adc a,d
        daa
        ld (hl),a
        dec hl
        ld a,(hl)
        adc a,0
        daa
        ld (hl),a
        ; extra life?
        ld hl,g_extra
        cp (hl)
        jr c,.nx
        ld a,(hl)
        add a,$02
        daa
        ld (hl),a
        ld hl,g_lives
        ld a,(hl)
        cp 6
        jr nc,.nx
        inc (hl)
        push de
        call hud_dirty_lives
        ld hl,sfx_extra
        ld a,5
        call sfx_play
        pop de
.nx:    ; best score
        ld hl,g_score
        ld de,g_hiscore
        ld b,3
        call bcd_cmp
        jr c,.done
        ld hl,g_score
        ld de,g_hiscore
        ld bc,3
        ldir
.done:  ret

; ---------------------------------------------------------------------
; collide: Pip against the enemies and the dewdrop.
; ---------------------------------------------------------------------
collide:
        ld ix,ENT+ESIZE
        ld b,SPR_SLOTS-1
.e:     push bc
        ld a,(ix+E_TYPE)
        or a
        jr z,.n
        ld a,(ix+E_ST)
        cp ES_DYING
        jr nc,.n                ; dying or dead
        ld a,(ENT+E_X)
        sub (ix+E_X)
        jr nc,.ax
        neg
.ax:    cp 11
        jr nc,.n
        ld a,(ENT+E_Y)
        sub (ix+E_Y)
        jr nc,.ay
        neg
.ay:    cp 11
        jr nc,.n
        call touch
.n:     ld de,ESIZE
        add ix,de
        pop bc
        djnz .e
        ret

; touch: Pip meets entity IX.
touch:
        ld a,(ix+E_TYPE)
        cp ET_MOTH
        jp z,moth_shoo
        ld a,(g_inv)
        or a
        ret nz
        jp pip_die

; ---------------------------------------------------------------------
; dew_update: now and then a dewdrop (a tile) appears on a dew spot; it
; dries up after five seconds. Pip drinks it for glow and points.
; ---------------------------------------------------------------------
dew_update:
        ld a,(g_dewon)
        or a
        jr z,.wait
        ld a,(ENT+E_X)          ; Pip's centre within a cell of it?
        add a,8
        rrca
        rrca
        rrca
        and $1F
        ld hl,g_dewx
        sub (hl)
        inc a
        cp 3
        jr nc,.dry
        ld a,(ENT+E_Y)
        add a,8
        rrca
        rrca
        rrca
        and $1F
        ld hl,g_dewy
        sub (hl)
        inc a
        cp 3
        jr nc,.dry
        call dew_remove         ; drunk
        ld a,(g_glow)
        add a,48
        cp GLOW_MAX
        jr c,.g
        ld a,GLOW_MAX
.g:     ld (g_glow),a
        ld de,$0050
        call score_add
        ld hl,sfx_dew
        ld a,4
        jp sfx_play
.dry:   ld hl,(g_dewt)
        dec hl
        ld (g_dewt),hl
        ld a,h
        or l
        ret nz
        ld hl,700
        ld (g_dewt),hl
        jp dew_remove
.wait:  ld a,(g_ndew)
        or a
        ret z
        ld hl,(g_dewt)
        dec hl
        ld (g_dewt),hl
        ld a,h
        or l
        ret nz
        ld hl,250
        ld (g_dewt),hl          ; it lasts five seconds
        ld a,(g_ndew)
        call rand_below
        add a,a
        ld e,a
        ld d,0
        ld hl,(g_dews)
        add hl,de
        ld a,(hl)
        rrca
        rrca
        rrca
        and $1F
        ld b,a
        ld (g_dewx),a
        inc hl
        ld a,(hl)
        rrca
        rrca
        rrca
        and $1F
        ld c,a
        ld (g_dewy),a
        push bc
        call bg_index
        ld a,h
        add a,TILEMAP/256
        ld h,a
        ld a,(hl)
        ld (g_dewg),a
        pop bc
        ld a,G_DEW
        call dew_set
        ld a,1
        ld (g_dewon),a
        ret

; dew_remove: the covered glyph comes back.
dew_remove:
        xor a
        ld (g_dewon),a
        ld a,(g_dewx)
        ld b,a
        ld a,(g_dewy)
        ld c,a
        ld a,(g_dewg)
; dew_set: glyph A at cell B, C, with its attribute for the light there.
dew_set:
        push bc
        call bg_set_glyph
        pop bc
        jp cell_relight

; ---------------------------------------------------------------------
; sync_sprites: entities -> sprite frames (colours are painted when an
; entity's state changes: ent_paint).
sync_sprites:
        ld ix,ENT
        call pip_look
        ld ix,ENT+ESIZE
        ld b,SPR_SLOTS-1
.s:     ld a,(ix+E_TYPE)
        or a
        jr z,.hide
        ld a,(ix+E_ST)
        cp ES_DEAD
        jr z,.hide
        cp ES_DYING
        ld hl,spr_puff_a
        jr nz,.alive
        ld a,(ix+E_T)
        and 4
        jr z,.set
        ld hl,spr_puff_b
        jr .set
.alive: ld a,(ix+E_TYPE)        ; look_table + (type - 1) * 4 (+2 for frame b)
        add a,a
        add a,a
        add a,(look_table-4)&255
        ld l,a
        ld a,(look_table-4)/256
        adc a,0
        ld h,a
        ld a,(ix+E_A)
        and 8
        jr z,.fa
        inc hl
        inc hl
.fa:    ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
.set:   ld (ix+S_GFX),l
        ld (ix+S_GFX+1),h
        set 0,(ix+S_FLAGS)
        jr .n
.hide:  res 0,(ix+S_FLAGS)
.n:     ld de,ESIZE
        add ix,de
        djnz .s
        ret

; ent_paint: give entity IX its colours (D = AND, E = OR from its type,
; white while it bursts). Clobbers AF, DE, HL.
ent_paint:
        ld a,(ix+E_TYPE)
        dec a
        add a,colour_table&255
        ld l,a
        ld a,colour_table/256
        adc a,0
        ld h,a
        ld e,(hl)
        ld d,$F8
        ld a,e
        or a
        jp nz,spr_paint
        ld d,$FF                ; no colours of its own
        jp spr_paint

; pip_look: Pip's frame (wings, facing) and colour (flashing while
; protected, a burst while dying).
pip_look:
        set 0,(ix+S_FLAGS)
        ld a,(g_state)
        cp ST_DYING
        jr z,.die
        ld a,(ix+E_A)           ; wing beat: up, level, down, level; a
        and 6                   ; step every 2 frames
        call pip_wings
.pr:    ld (ix+S_GFX),l
        ld (ix+S_GFX+1),h
        ld de,$3847             ; bright white ink, keep the paper
        ld a,(g_inv)
        and 4
        jp z,spr_paint
        ld e,$46                ; flashing yellow while protected
        jp spr_paint
.die:   ld a,(g_timer)
        and 4
        ld hl,spr_puff_a
        jr z,.pd
        ld hl,spr_puff_b
.pd:    ld (ix+S_GFX),l
        ld (ix+S_GFX+1),h
        ld a,(g_timer)
        and 7
        or $40
        ld e,a
        ld d,$38
        jp spr_paint

; pip_wings: A = wing-beat step * 2 (0-6) -> HL = Pip's frame, facing
; as entity IX's E_F. Clobbers AF, DE.
pip_wings:
        add a,pip_beat&255
        ld l,a
        ld a,pip_beat/256
        adc a,0
        ld h,a
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ld a,(ix+E_F)
        or a
        ret z
        ld de,spr_pip_l0-spr_pip_r0
        add hl,de
        ret
pip_beat:
        dw spr_pip_r0,spr_pip_r1,spr_pip_r2,spr_pip_r1
        assert spr_pip_l1-spr_pip_r1 == spr_pip_l0-spr_pip_r0
        assert spr_pip_l2-spr_pip_r2 == spr_pip_l0-spr_pip_r0

look_table:
        dw spr_moth_a,spr_moth_b
        dw spr_gloom_a,spr_gloom_b
        dw spr_bat_a,spr_bat_b
        dw spr_spider_a,spr_spider_b
        dw spr_wraith_a,spr_wraith_b
        dw 0,0,0,0              ; 6, 7 unused
        dw 0,0                  ; 8 = Pip (handled above)
        dw spr_dew,spr_dew
; Creatures take the colour of the light they are in (no clash, and the
; gloom stays dark): AND $FF, OR 0. The dewdrop sparkles cyan.
colour_table:
        db 0,0,0,0,0,0,0,0,$45
