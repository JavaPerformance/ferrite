; =====================================================================
; Glimmerwood: the hi-score table (five scores with initials), its
; title page, and initials entry. Cold code in bank 0.
; =====================================================================
HI_N    equ 5
HI_SIZE equ 6           ; 3 bytes BCD score + 3 letters

hi_table:
        db $01,$50,$00,"PIP"
        db $01,$00,$00,"MOT"
        db $00,$75,$00,"GLO"
        db $00,$50,$00,"FLT"
        db $00,$25,$00,"WRA"

hi_init:
        ret

; tm_glyph: glyph A at cell B, C of the tile map with attribute E.
; Keeps BC, DE.
tm_glyph:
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
        ret

; hi_page: the table, written into the tile map (title page 3).
hi_page:
        ld hl,txt_hihead
        call tm_print_at
        ld ix,hi_table
        ld c,10                 ; row
        ld d,"1"
.e:     ld b,8
        ld e,$47
        ld a,d
        call tm_glyph
        inc b
        ld a,"."
        call tm_glyph
        ld b,12
        ld e,$46
        ld a,(ix+3)
        call tm_glyph
        inc b
        ld a,(ix+4)
        call tm_glyph
        inc b
        ld a,(ix+5)
        call tm_glyph
        ld b,18
        ld e,$45
        push ix
        pop hl
        ld a,3
.digits:
        push af
        ld a,(hl)
        rrca
        rrca
        rrca
        rrca
        and $0F
        add a,"0"
        push hl
        call tm_glyph
        pop hl
        inc b
        ld a,(hl)
        and $0F
        add a,"0"
        push hl
        call tm_glyph
        pop hl
        inc b
        inc hl
        pop af
        dec a
        jr nz,.digits
        push de
        ld de,HI_SIZE
        add ix,de
        pop de
        inc c
        inc c
        inc d
        ld a,d
        cp "1"+HI_N
        jr nz,.e
        ret
txt_hihead:
        db 1,6,8,2,$45,"THE BRIGHTEST GLOWS",0

; hi_check: A = rank (0-4) the score earns, or $FF.
hi_check:
        ld hl,hi_table
        ld c,0
.r:     push hl
        push bc
        ex de,hl
        ld hl,g_score
        ld b,3
        call bcd_cmp            ; C if score < entry
        pop bc
        pop hl
        jr nc,.got
        ld de,HI_SIZE
        add hl,de
        inc c
        ld a,c
        cp HI_N
        jr nz,.r
        ld a,$FF
        ret
.got:   ld a,c
        ret

; hi_enter: A = rank: make room, ask for three initials, store them.
hi_enter:
        ld (g_rank),a
        ; shift the lower entries down
        ld b,a
        ld a,HI_N-1
        sub b
        jr z,.room
        ld b,a                  ; entries to move
        ld hl,hi_table+(HI_N-1)*HI_SIZE-1
        ld de,hi_table+HI_N*HI_SIZE-1
.mv:    push bc
        ld bc,HI_SIZE
        lddr
        pop bc
        djnz .mv
.room:  ; the new entry
        ld a,(g_rank)
        ld l,a
        add a,a
        add a,l
        add a,a                 ; * 6
        ld l,a
        ld h,0
        ld de,hi_table
        add hl,de
        push hl
        ex de,hl
        ld hl,g_score
        ld bc,3
        ldir
        ld a,"A"
        ld (g_ini),a
        ld (g_ini+1),a
        ld (g_ini+2),a
        ; screen
        ld hl,$5800+12*32
        ld bc,8*32
        xor a
        call memset
        ld hl,txt_newhi
        ld bc,4*256+13
        ld e,$46
        call print_str
        ld c,0                  ; letter being chosen
        ld b,0                  ; repeat timer
.loop:  push bc
        call frame_sync
        call hi_show
        pop bc
        ld a,(in_mode)
        or a
        jr nz,.joy
        ; keyboard: type a letter (ENTER finishes)
        push bc
        call scan_key
        pop bc
        cp $FF
        jr z,.free
        push bc
        ld hl,key_letters
        ld e,a
        ld d,0
        add hl,de
        ld a,(hl)
        pop bc
        or a
        jr z,.loop
        cp 13
        jr z,.done
        call .set
        call .next
        jr nz,.wait
        jr .done
.free:  jr .loop
.joy:   push bc
        call read_input
        pop bc
        ld a,(in_new)
        and IN_FIRE
        jr z,.dir
        call .next
        jr nz,.wait
        jr .done
.dir:   ld a,(in_now)
        and IN_UP|IN_DOWN|IN_LEFT|IN_RIGHT
        jr z,.nod
        ld a,b
        or a
        jr z,.step
        dec b
        jr .loop
.nod:   ld b,0
        jr .loop
.step:  ld b,8
        ld a,(in_now)
        and IN_UP|IN_RIGHT
        call .cur
        jr nz,.up
        dec a
        cp "A"-1
        jr nz,.st
        ld a,"Z"
        jr .st
.up:    inc a
        cp "Z"+1
        jr nz,.st
        ld a,"A"
.st:    call .set
        jr .loop
.wait:  push bc
        call wait_release
        pop bc
        jp .loop
.done:  call hi_show
        ld b,50
        call wait_frames
        pop de                  ; the entry
        inc de
        inc de
        inc de
        ld hl,g_ini
        ld bc,3
        ldir
        ret
; .cur: A (flags kept) = letter at position C
.cur:   push af
        ld hl,g_ini
        ld a,l
        add a,c
        ld l,a
        pop af
        ld a,(hl)
        ret
; .set: letter A at position C
.set:   push hl
        ld hl,g_ini
        ld e,a
        ld a,l
        add a,c
        ld l,a
        ld (hl),e
        pop hl
        ld hl,sfx_click
        ld a,1
        push bc
        call sfx_play
        pop bc
        ret
; .next: next position; Z when all three are done
.next:  inc c
        ld a,c
        cp 3
        ret

; hi_show: the three initials, the current one flashing.
hi_show:
        push bc
        ld hl,g_ini
        ld b,14
.c:     ld a,(hl)
        push hl
        ld c,16
        ld e,$47
        call print_glyph
        pop hl
        inc hl
        inc b
        inc b
        ld a,b
        cp 20
        jr nz,.c
        pop bc
        ; flash the current one
        push bc
        ld a,c
        cp 3
        jr nc,.x
        add a,a
        add a,14
        ld b,a
        ld c,16
        call cell_attr
        ld (hl),$C6
.x:     pop bc
        ret

txt_newhi:
        db "A BRIGHT NEW GLOW!",1,4,14,2,$05,"ENTER YOUR INITIALS",0

key_letters:
        db 0,"ZXCV","ASDFG","QWERT","12345","09876","POIUY",13,"LKJH"," ",0,"MNB"
