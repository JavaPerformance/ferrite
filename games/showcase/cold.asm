; =====================================================================
; Glimmerwood: cold game code, in bank 0 at $C000 (code region space is
; precious): only ever run with bank 0 paged, i.e. never between db_begin
; and db_end and never from the interrupt. The level intro (single
; screen, before double buffering starts) and the autopilot's goals.
; =====================================================================

; level_banner: "NIGHT n" and the garden's name over the playfield, with
; the ready jingle, for two seconds.
level_banner:
        ld hl,song_ready
        call mus_play
        ld hl,txt_night
        ld bc,11*256+10
        ld e,$46
        call print_str
        ld a,(g_level)
        inc a
        ld e,a
        ld a,(g_night)
        add a,a
        add a,a
        add a,a                 ; night * 8 + level
        add a,e
        ld b,17
        ld c,10
        ld e,$47
        call print_u8
        ld hl,(g_lname)
        ld e,$45
        ld c,12
        ; centre the name
        push hl
        ld b,0
.len:   ld a,(hl)
        inc hl
        or a
        jr z,.ok
        inc b
        jr .len
.ok:    pop hl
        ld a,32
        sub b
        srl a
        ld b,a
        call print_str
        ld hl,txt_ready
        ld bc,13*256+14
        ld e,$C6
        ld a,(g_demo)
        or a
        jr z,.p
        ld hl,txt_demo
        ld bc,13*256+14
        ld e,$C5
.p:     call print_str
        ld b,90
.w:     push bc
        call frame_sync
        pop bc
        djnz .w
        ; remove it: redraw rows 10-14 with black attributes
        ld c,10
        ld e,5
        call bg_draw_rows
        ld hl,$5800+10*32
        ld bc,5*32
        xor a
        jp memset

; ---------------------------------------------------------------------
; auto_goals: A = what the autopilot wants a path to: with the glow low,
; the lanterns burning at strength 2+ (bit 7 set: recharging until the
; glow is back above 110), unless the path's lantern is nearer than the
; glow lasts; else the lanterns that are out (or going out), and with
; none, those dimmed by a moth: dawn needs every lantern burning, at any
; strength, so the far dark ones come before rekindling the near ones.
; 0 = nothing. Clobbers AF, BC, DE, HL, IY.
; ---------------------------------------------------------------------
GLOW_SPARE equ 8                ; glow kept for lighting it (16 frames)
auto_goals:
        ld a,(g_cheat)
        and 2
        jr nz,.light            ; endless glow: never needs to recharge
        ld hl,g_auto+2          ; recharging?
        ld a,(g_glow)
        cp 40
        jr nc,.r1
        ld c,a                  ; low: recharge, unless the lantern the
        ld a,(hl)               ; path leads to is nearer than the glow
        or a                    ; lasts (it lights up a place to
        jr nz,.r2               ; recharge; a detour may cost more)
        ld a,(pf_want)
        ld b,a
        ld a,(pf_have)
        cp b
        jr nz,.r2               ; (still searching: decide when it is done)
        ld a,(pf_steer)
        inc a
        jr z,.rc                ; (the way is not known)
        ld a,(pf_pd)            ; nodes to go + 1: 8 pixels, 7-8 frames
        ld b,a                  ; each, and the glow lasts 9 frames a
        srl a                   ; unit; a quarter more for the turns
        srl a
        add a,b
        jr c,.rc
        add a,GLOW_SPARE
        jr c,.rc
        cp c
        jr c,.r2
.rc:    ld (hl),1
        ld a,c
.r1:    cp 110
        jr c,.r2
        ld (hl),0
.r2:    ld a,(hl)
        or a
        jr z,.light
        ld iy,LANT
        ld a,(g_nlant)
        ld b,a
        ld c,$80
        ld e,1
.lit:   ld a,(iy+L_STR)
        cp 2
        jr c,.ln
        ld a,c
        or e
        ld c,a
.ln:    call .next
        djnz .lit
        ld a,c
        cp $80
        ret nz                  ; somewhere to recharge
.light: ld iy,LANT
        ld a,(g_nlant)
        ld b,a
        ld c,0                  ; not burning full
        ld d,0                  ; out, or going out (target 0)
        ld e,1
.l:     ld a,(iy+L_TGT)
        cp 3
        jr z,.ok
        ld a,c
        or e
        ld c,a
        ld a,(iy+L_TGT)
        or a
        jr nz,.ok
        ld a,d
        or e
        ld d,a
.ok:    call .next
        djnz .l
        ld a,d                  ; the ones out first: dawn needs every
        or a                    ; lantern burning, at any strength
        ret nz
        ld a,c
        ret
.next:  ld a,e                  ; next lantern: IY += LSIZE, E <<= 1
        add a,a
        ld e,a
        push de
        ld de,LSIZE
        add iy,de
        pop de
        ret
