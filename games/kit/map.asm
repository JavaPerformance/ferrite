; =====================================================================
; Ferrite Game Kit - maps and rooms (map_, room_): a world of
; flick-screen rooms built from meta-tiles (2 x 2 glyphs with their
; attributes), packed (ZX0) and loaded by number through the bank
; module, so rooms may live in the 128K's banks; exits, spawn lists,
; items that stay collected, tile flags for collision, animated tiles.
;
;       ld hl,map_world         ; the map export's descriptor (map_desc)
;       call map_init
;       call map_clear          ; a new game: no item taken yet
;       ld a,(map_world+8)      ; the start room
;       call room_load          ; unpack it into TILEMAP / ATTRBG
;       call room_show          ; draw it (48K: a wipe; 128K: one flip)
;       ... spawn what room_spawns lists ...
;   main:
;       ld a,4
;       call fr_update          ; A = elapsed frames
;       call map_anim           ; animated tiles: queued for bg_apply
;       ...
;
; Rooms are MAP_W x MAP_H meta-tiles (16 x 11 = 32 x 22 cells) in the
; bottom rows of the screen, from row MAP_TOP = 24 - 2 * MAP_H; the rows
; above are the game's (a HUD). A room is a resource (bk_load): number
; res0 + room in the table zx-pack makes (bk_table), packed or not, in
; main RAM or in a bank. Unpacked, in ROOM_BUF:
;
;   +0  exits on a 128K: left, right, up, down (room numbers, $FF none)
;   +4  exits on a 48K (the 48K's world is smaller: its exits close it)
;   +8  border colour, +9 tag (the game's: music, mood)
;   +10 spawns, then that many of 4 bytes: type, x, y, param (spawn)
;   then MAP_W * MAP_H meta-tile numbers (0-63), row by row
;
; A spawn whose type has bit 7 set (MAP_ITEM) is an item: its param is
; its bit in MAP_GOT, and room_load leaves it out once map_take has set
; that bit: collected things stay collected. The bits serve doors and
; switches the same way (map_take, map_has).
;
; The map descriptor (made by the map export, zx-assets map.rs):
;@ struct map_desc 20
;@   field metas:ptr @0
;@   field tflags:ptr @2
;@   field res0:u8 @4
;@   field rooms:u8 @5
;@   field anims:ptr @6
;@   field start_room:u8 @8
;@   field start_x:u8 @9
;@   field start_y:u8 @10
;@   field blank:u8 @11
;@   field rooms48:u8 @12
;@   field items:u8 @13
;@   field items48:u8 @14
;@   field ntiles:u8 @15
;@   field tiles:ptr @16
;@   field glyph0:u8 @18
;@   field version:u8 @19
;   metas    page aligned: glyph planes TL, TR, BL, BR (64 bytes each,
;            meta-tile m at +m), the same for the attributes in the next
;            page, then 64 bytes of meta flags (bit 0 MAP_MF_ANIM)
;   tflags   page aligned: the flags of each glyph (MAP_SOLID ...)
;   anims    0, or a count and per animated glyph 6 bytes: glyph,
;            period (frames a step), frames (1-32), 0, the frames (8
;            lines each)
;   blank    a glyph with no pixels (room_show clears it faster), 0 none
;   tiles    ntiles x 8 lines: the glyphs glyph0.. (map_init puts them in
;            the glyph planes, so the map brings its own tiles)
;   items, items48, rooms48: the counts on the 128K and the 48K (a game's
;            "all collected")
; A spawn as room_load leaves it in room_spawns:
;@ struct spawn 4
;@   field type:u8 @0
;@   field x:u8 @1
;@   field y:u8 @2
;@   field param:u8 @3
;
; Tile flags (the map's tiles item: "tile flags solid,ladder"):
;@ const MAP_SOLID 1 flag
;@ const MAP_PLATFORM 2 flag
;@ const MAP_LADDER 4 flag
;@ const MAP_HAZARD 8 flag
;@ const MAP_SLOPE_R 16 flag
;@ const MAP_SLOPE_L 32 flag
;@ const MAP_ANIM 64 flag
;@ const MAP_USER 128 flag
;@ const MAP_ITEM 128 flag
;@ const MAP_NONE 255
;@ const MAP_LEFT 0
;@ const MAP_RIGHT 1
;@ const MAP_UP 2
;@ const MAP_DOWN 3
;
; Two screens (128K double buffering, fr_ flipping in the ISR): room_show
; draws the room on the hidden screen, the ISR shows it (one flip), then
; it draws the other screen too. One screen (48K): the play area goes
; black, the glyphs are drawn top down, then the colours: about 3 1/2
; frames for a full room. Either way the frame clock is reset after it
; (fr_last): a room change is a pause, not a late frame.
;
;@ module map uses core screen bg bank bankres frame
;@ config MAP_H 11
;@ config MAP_SPAWNS 16
;@ config MAP_ITEMS 256
;@ config MAP_AMETAS 16
;@ config MAP_ANIMS 8
;@ reserve MAP_VARS 32 fast
;@ reserve ROOM_BUF 11+4*MAP_SPAWNS+16*MAP_H fast
;@ reserve MAP_GOT MAP_ITEMS/8 fast
;@ reserve MAP_ACELL 2*MAP_AMETAS fast
;@ reserve MAP_ASTATE 2*MAP_ANIMS fast
;@ var room_cur:u8 readonly by room_load
;@ var room_exits:u8[4] readonly by room_load
;@ var room_border:u8 readonly by room_load
;@ var room_tag:u8 readonly by room_load
;@ var room_nspawn:u8
;@ var room_spawns:spawn[MAP_SPAWNS]
;@ var room_time:u8 readonly by room_show
;@ var map_got:u8[MAP_GOTN] at MAP_GOT
; =====================================================================

        IFNDEF MAP_H
MAP_H       equ 11
        ENDIF
        IFNDEF MAP_SPAWNS
MAP_SPAWNS  equ 16
        ENDIF
        IFNDEF MAP_ITEMS
MAP_ITEMS   equ 256
        ENDIF
        IFNDEF MAP_AMETAS
MAP_AMETAS  equ 16
        ENDIF
        IFNDEF MAP_ANIMS
MAP_ANIMS   equ 8
        ENDIF
MAP_W       equ 16
MAP_TOP     equ 24-2*MAP_H      ; first row of the map (the HUD above)
;@ const MAP_W
;@ const MAP_TOP
;@ const MAP_GOTN
MAP_GOTN    equ MAP_ITEMS/8     ; bytes of item bits
        assert MAP_H >= 1 && MAP_H <= 12
        assert MAP_ITEMS >= 8 && MAP_ITEMS <= 256

MAP_SOLID   equ 1
MAP_PLATFORM equ 2
MAP_LADDER  equ 4
MAP_HAZARD  equ 8
MAP_SLOPE_R equ 16              ; rises to the right: /
MAP_SLOPE_L equ 32              ; rises to the left: \
MAP_ANIM    equ 64
MAP_USER    equ 128
MAP_ITEM    equ 128             ; spawn type bit: an item that stays taken
MAP_NONE    equ 255             ; no exit
MAP_LEFT    equ 0               ; room_exits' order
MAP_RIGHT   equ 1
MAP_UP      equ 2
MAP_DOWN    equ 3
MAP_MF_ANIM equ 1               ; meta flags: a glyph of it is animated

room_cur    equ MAP_VARS+0
room_exits  equ MAP_VARS+1      ; 4 bytes
room_border equ MAP_VARS+5
room_tag    equ MAP_VARS+6
room_nspawn equ MAP_VARS+7
map_desc    equ MAP_VARS+8      ; word
map_res0    equ MAP_VARS+10
map_rooms   equ MAP_VARS+11
map_anims   equ MAP_VARS+12     ; word
map_nacell  equ MAP_VARS+14
room_time   equ MAP_VARS+15     ; frames the last room_load + room_show took
room_t0     equ MAP_VARS+16
room_spawns equ ROOM_BUF+11

; ---------------------------------------------------------------------
; map_init: HL = the map (map_desc). Puts its tiles in the glyph planes
; (on a 128K with the planes in the mirror, both copies), patches the
; meta, flag and blank glyph numbers into the routines below, resets the
; tile animations. No room yet (room_cur = MAP_NONE).
;@ map_init(HL=map:ptr<map_desc>)
;@   clobbers AF BC DE HL
;@   cost 500..800 + 40 per anim + 300..700 per tile
;@   stack 10
; ---------------------------------------------------------------------
map_init:
        ld (map_desc),hl
        inc hl
        ld a,(hl)               ; metas (page aligned)
        ld (room_expand.mp+1),a
        inc hl
        inc hl
        ld a,(hl)               ; tile flags (page aligned)
        ld (map_at.tp+1),a
        inc hl
        ld a,(hl)
        ld (map_res0),a
        inc hl
        ld a,(hl)
        ld (map_rooms),a
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld (map_anims),de
        ld de,4
        add hl,de
        ld a,(hl)               ; the blank glyph
        ld (room_pixels.bl+1),a
        ld a,MAP_NONE
        ld (room_cur),a
        xor a
        ld (map_nacell),a
        ld (room_time),a
        ; the tiles into the glyph planes
        ld de,4
        add hl,de               ; +15: tiles
        ld b,(hl)
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld c,(hl)               ; glyph0
        ex de,hl
        ld a,b
        or a
        jr z,.anr
.tl:    push bc
        ld e,c
        call map_glyph
        ld bc,8
        add hl,bc
        pop bc
        inc c
        djnz .tl
.anr:   ; animations: each at its first frame, a period to go
        ld hl,(map_anims)
        ld a,h
        or l
        ret z
        ld b,(hl)
        inc hl
        ld de,MAP_ASTATE
.an:    inc hl
        ld a,(hl)               ; period
        ld (de),a
        inc de
        xor a
        ld (de),a               ; frame 0
        inc de
        inc hl
        inc hl
        inc hl
        inc hl
        inc hl
        djnz .an
        ret

; ---------------------------------------------------------------------
; map_clear: no item taken (a new game): every MAP_GOT bit 0.
;@ map_clear()
;@   clobbers AF B HL
;@   cost 58 + 25 per byte
; ---------------------------------------------------------------------
map_clear:
        ld hl,MAP_GOT
        ld b,MAP_ITEMS/8
        xor a
.c:     ld (hl),a
        inc hl
        djnz .c
        ret

; map_bit: HL = the MAP_GOT byte of item bit A, A = its mask.
;@ map_bit(A=bit:u8) -> HL=byte:ptr, A=mask:u8
;@   internal
;@   clobbers F B
;@   cost 87..256
map_bit:
        ld b,a
        rrca
        rrca
        rrca
        and $1F
        add a,MAP_GOT&255
        ld l,a
        ld a,MAP_GOT/256
        adc a,0
        ld h,a
        ld a,b
        and 7
        ld b,a
        ld a,1
        ret z
.s:     add a,a
        djnz .s
        ret

; map_take: set item bit A (taken: its spawn is left out from now on).
;@ map_take(A=bit:u8)
;@   clobbers AF B HL
;@   cost 120..290
;@   stack 2
map_take:
        call map_bit
        or (hl)
        ld (hl),a
        ret

; map_has: NZ if item bit A is set.
;@ map_has(A=bit:u8) -> NZ=taken:bool
;@   clobbers AF B HL
;@   cost 110..280
;@   stack 2
map_has:
        call map_bit
        and (hl)
        ret

; ---------------------------------------------------------------------
; room_load: A = room: unpack it (bk_load) into ROOM_BUF, its exits (the
; set for this machine), border, tag and spawns (items taken left out)
; into the room_ variables, its meta-tiles into TILEMAP and ATTRBG rows
; MAP_TOP-23. Nothing is drawn (room_show). Carry: the room is not on
; this machine (in a bank, on a 48K): nothing changed.
; Cost: about 20 kT to unpack (ZX0, a 250-byte room) + 56 kT.
;@ room_load(A=room:u8) -> NC=loaded:bool
;@   clobbers AF AF' BC DE HL
;@   cost 60000..90000
;@   stack 12
;@   requires map_init called
; ---------------------------------------------------------------------
room_load:
        ld c,a
        ld a,(frames)
        ld (room_t0),a
        ld a,(map_res0)
        add a,c
        push bc
        ld de,ROOM_BUF
        call bk_load
        pop bc
        ret c                   ; not on this machine
        ld a,c
        ld (room_cur),a
        ld hl,ROOM_BUF
        ld a,(machine)
        or a
        jr nz,.ex
        ld hl,ROOM_BUF+4        ; the 48K's exits
.ex:    ld de,room_exits
        ldi
        ldi
        ldi
        ldi
        ld hl,ROOM_BUF+8
        ldi                     ; border
        ldi                     ; tag
        ld b,(hl)               ; spawns
        inc hl
        ld d,h
        ld e,l                  ; DE = where the kept ones go
        ld c,0                  ; kept
        ld a,b
        or a
        jr z,.sd
.sp:    ld a,(hl)
        or a
        jp p,.keep              ; not an item
        push bc
        push hl
        inc hl
        inc hl
        inc hl
        ld a,(hl)               ; its bit
        call map_has
        pop hl
        pop bc
        jr z,.keep
        inc hl                  ; taken: leave it out
        inc hl
        inc hl
        inc hl
        jr .nx
.keep:  inc c
        ld a,(hl)
        ld (de),a
        inc hl
        inc de
        ld a,(hl)
        ld (de),a
        inc hl
        inc de
        ld a,(hl)
        ld (de),a
        inc hl
        inc de
        ld a,(hl)
        ld (de),a
        inc hl
        inc de
.nx:    djnz .sp
.sd:    ld a,c
        ld (room_nspawn),a
        call room_expand        ; HL = the meta-tiles
        or a                    ; NC: loaded
        ret

; room_expand: the MAP_W x MAP_H meta-tiles at HL into TILEMAP and
; ATTRBG; the animated ones (meta flag MAP_MF_ANIM) into MAP_ACELL.
; About 320 T a meta-tile (56 kT a room).
;@ room_expand(HL=metas:ptr)
;@   internal
;@   clobbers AF AF' BC DE HL
;@   stack 6
room_expand:
        xor a
        ld (map_nacell),a
        ld de,TILEMAP+(MAP_TOP/8)*256+(MAP_TOP%8)*32
        ld a,MAP_H
.row:   push af
        ld a,MAP_W
.meta:  ex af,af'
        ld c,(hl)               ; meta-tile m
        inc hl
.mp:    ld b,0                  ; its page (map_init): BC = TL glyph
        ld a,(bc)
        ld (de),a
        set 6,c                 ; m + 64: TR
        inc e
        ld a,(bc)
        ld (de),a
        set 7,c                 ; m + 192: BR
        ld a,e
        add a,32
        ld e,a
        ld a,(bc)
        ld (de),a
        res 6,c                 ; m + 128: BL
        dec e
        ld a,(bc)
        ld (de),a
        inc b                   ; the attributes, the same way back
        ld a,d
        add a,ATTRBG/256-TILEMAP/256
        ld d,a
        ld a,(bc)
        ld (de),a
        set 6,c
        inc e
        ld a,(bc)
        ld (de),a
        res 7,c
        ld a,e
        sub 32
        ld e,a
        ld a,(bc)
        ld (de),a
        res 6,c
        dec e
        ld a,(bc)
        ld (de),a
        ld a,d
        sub ATTRBG/256-TILEMAP/256
        ld d,a
        inc b                   ; the meta flags
        ld a,(bc)
        and MAP_MF_ANIM
        call nz,room_amark
        inc e
        inc e
        ex af,af'
        dec a
        jr nz,.meta
        ld a,e                  ; the next meta row: one cell row more
        add a,32
        ld e,a
        jr nc,.same
        inc d                   ; (into the next third)
.same:  pop af
        dec a
        jr nz,.row
        ret

; room_amark: remember the meta-tile at TILEMAP address DE (its top left
; cell) as animated (up to MAP_AMETAS a room; more are not animated).
;@ room_amark(DE=cell:ptr)
;@   internal
;@   clobbers AF BC
;@   cost 50..160
;@   stack 2
room_amark:
        ld a,(map_nacell)
        cp MAP_AMETAS
        ret nc
        inc a
        ld (map_nacell),a
        dec a
        push hl
        add a,a
        ld l,a
        ld h,0
        ld bc,MAP_ACELL
        add hl,bc
        ld (hl),e
        inc hl
        ld a,d
        sub TILEMAP/256
        ld (hl),a
        pop hl
        ret

; ---------------------------------------------------------------------
; room_show: draw the loaded room (rows MAP_TOP-23) and forget the
; background queue (the old room's changes). Two screens: drawn hidden,
; shown at one flip, then the other screen. One screen: a wipe. Then
; room_time = frames since room_load, and the frame clock restarts.
; Cost: one screen (the 48K) 128,000-192,000 T (139 T a blank cell, 225 T
; a drawn one, the wipe and the colours 30,000 T: tests/tile_maps.rs measures
; 150,000 on its rooms); two screens twice that and the wait for the flip.
;@ room_show()
;@   clobbers AF BC DE HL
;@   cost 128000..192000
;@   stack 4
;@   requires interrupts on; with double buffering fr_init (the ISR flips)
; ---------------------------------------------------------------------
room_show:
        ld a,(db_on)
        or a
        jr nz,.two
        call room_blank         ; one screen: black, glyphs, colours
        call room_pixels
        call room_attrs
        jr .done
.two:   ld a,(flip_req)         ; the last frame shown
        or a
        jr nz,.two
        call db_begin           ; the hidden screen
        call room_pixels
        call room_attrs
        call db_end             ; shown at the next interrupt
.w:     ld a,(flip_req)
        or a
        jr nz,.w
        call db_begin           ; the other one, hidden now
        call room_pixels
        call room_attrs
        ld a,$40                ; both hold the room: no flip
        ld (scr_hi),a
        xor a
        call page_c000
.done:  call bg_init
        ld a,(frames)
        ld (fr_last),a
        ld hl,room_t0
        sub (hl)
        ld (room_time),a
        ret

; room_blank: the play area's attributes black on black (draw screen).
;@ room_blank()
;@   internal
;@   clobbers AF BC DE HL
;@   cost 14900..15100
room_blank:
        ld a,(scr_hi)
        or $18
        ld h,a
        ld l,0
        ld de,MAP_TOP*32
        add hl,de
        ld d,h
        ld e,l
        inc de
        ld (hl),0
        ld bc,(24-MAP_TOP)*32-1
        ldir
        ret

; room_attrs: ATTRBG rows MAP_TOP-23 to the draw screen.
;@ room_attrs()
;@   internal
;@   clobbers AF BC DE HL
;@   cost 14900..15100
room_attrs:
        ld a,(scr_hi)
        or $18
        ld d,a
        ld e,0
        ld hl,MAP_TOP*32
        add hl,de
        ex de,hl
        ld hl,ATTRBG+MAP_TOP*32
        ld bc,(24-MAP_TOP)*32
        ldir
        ret

; room_pixels: the glyphs of TILEMAP rows MAP_TOP-23 on the draw screen,
; third by third (the map's index and the screen share the low byte):
; 225 T a cell, 139 T for the blank glyph. 100-160 kT a room.
;@ room_pixels()
;@   internal
;@   clobbers AF BC DE HL
;@   cost 98000..160000
room_pixels:
        ld a,(scr_hi)
        or (MAP_TOP/8)*8
        ld h,a
        ld l,(MAP_TOP%8)*32
        ld b,TILEMAP/256+MAP_TOP/8
.third: ld a,h
        ld (.h1+1),a
        ld (.h2+1),a
        ld c,l
.cell:  ld a,(bc)
.bl:    cp 0                    ; the blank glyph (map_init)
        jr z,.blank
        ld e,a
        ld d,GLYPHS/256
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
        inc d
        inc h
        ld a,(de)
        ld (hl),a
.h1:    ld h,0
        inc c
        inc l
        jp nz,.cell
        jr .end
.blank: xor a
        ld (hl),a
        inc h
        ld (hl),a
        inc h
        ld (hl),a
        inc h
        ld (hl),a
        inc h
        ld (hl),a
        inc h
        ld (hl),a
        inc h
        ld (hl),a
        inc h
        ld (hl),a
.h2:    ld h,0
        inc c
        inc l
        jp nz,.cell
.end:   inc b
        ld a,h
        add a,8
        ld h,a
        ld a,b
        cp TILEMAP/256+3
        jr nz,.third
        ret

; ---------------------------------------------------------------------
; room_go: A = direction (MAP_LEFT, MAP_RIGHT, MAP_UP, MAP_DOWN): load
; and show the room that way. Carry: no exit there (or not on this
; machine), nothing changed.
;@ room_go(A=dir:u8) -> NC=moved:bool
;@   clobbers AF AF' BC DE HL
;@   stack 14
;@   requires dir <= 3, interrupts on
; ---------------------------------------------------------------------
room_go:
        ld hl,room_exits
        add a,l
        ld l,a
        jr nc,.n
        inc h
.n:     ld a,(hl)
        cp MAP_NONE
        scf
        ret z
        call room_load
        ret c
        call room_show
        or a
        ret

; ---------------------------------------------------------------------
; map_at: A = the flags of the tile at pixel HL = x, DE = y (signed).
; Off the map the edge cells go on (the nearest cell's flags): a body
; leaves by an opening, a floor or a wall goes on past the edge, and a
; ladder climbed through the top or bottom edge goes on into the next
; room's ladder.
;@ map_at(HL=x:i16, DE=y:i16) -> A=flags:u8
;@   clobbers F HL
;@   cost 170..230
; ---------------------------------------------------------------------
map_at:
        ld a,h
        or a
        jr z,.x
        ld l,0                  ; left of the screen: column 0
        jp m,.x
        ld l,255                ; right of it: column 31
.x:     ld a,d
        or a
        jr nz,.yo
        ld a,e
        cp MAP_TOP*8
        jr c,.top
        cp 192
        jr c,.y
.bot:   ld a,191                ; below the screen: the bottom row
        jr .y
.yo:    jp p,.bot
.top:   ld a,MAP_TOP*8          ; above the map: its top row
.y:     ld h,a                  ; y
        ld a,l
        rrca
        rrca
        rrca
        and $1F
        ld l,a                  ; x / 8
        ld a,h
        and $38                 ; (y/8 mod 8) * 32
        add a,a
        add a,a
        or l
        ld l,a
        ld a,h
        rlca
        rlca
        and 3
        add a,TILEMAP/256
        ld h,a
        ld l,(hl)               ; the glyph
.tp:    ld h,0                  ; its flags (map_init)
        ld a,(hl)
        ret

; map_flags: A = the flags of cell B = column, C = row.
;@ map_flags(B=col:u8, C=row:u8) -> A=flags:u8
;@   clobbers F DE HL
;@   cost 245..265
;@   requires col <= 31, row <= 23
map_flags:
        ld a,b
        add a,a
        add a,a
        add a,a
        ld l,a
        ld h,0
        ld a,c
        add a,a
        add a,a
        add a,a
        ld e,a
        ld d,0
        jr map_at

; ---------------------------------------------------------------------
; map_anim: A = elapsed frames: step the animated glyphs that are due
; (each at its own period), writing their lines into the glyph planes
; (on a 128K with the planes in the mirror, both copies) and queueing
; the room's cells that show them (bg_queue: drawn by bg_apply). Call it
; outside db_begin..db_end.
; Cost: 30 T + 60 a waiting animation; a step 1100-1900 T + 40 per
; animated meta-tile of the room (+ 400 per cell queued).
;@ map_anim(A=elapsed:u8)
;@   clobbers AF BC DE HL
;@   cost 30..60000
;@   stack 16
;@   requires map_init called
; ---------------------------------------------------------------------
map_anim:
        ld c,a
        ld hl,(map_anims)
        ld a,h
        or l
        ret z
        ld b,(hl)
        inc hl
        ld de,MAP_ASTATE
.one:   ld a,(de)               ; frames to its next step
        sub c
        jr z,.due
        jr nc,.wait
.due:   push bc
        inc hl
        ld a,(hl)               ; period: a late step is not repeated
        ld (de),a
        inc de
        inc hl
        ld a,(de)               ; the next frame
        inc a
        cp (hl)
        jr c,.f
        xor a
.f:     ld (de),a
        dec de
        dec hl
        dec hl
        push de
        push hl
        call map_anim_glyph
        pop hl
        pop de
        pop bc
        jr .next
.wait:  ld (de),a
.next:  inc de
        inc de
        ld a,l
        add a,6
        ld l,a
        jr nc,.n
        inc h
.n:     djnz .one
        ret

; map_anim_glyph: animation HL (map_desc's anims entry), frame A: its
; lines into the glyph planes, its cells queued.
;@ map_anim_glyph(HL=anim:ptr, A=frame:u8)
;@   internal
;@   clobbers AF BC DE HL
;@   stack 8
map_anim_glyph:
        ld b,(hl)               ; the glyph
        inc hl
        inc hl
        inc hl
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)               ; its frames
        add a,a
        add a,a
        add a,a
        ld l,a
        ld h,0
        add hl,de               ; this frame's 8 lines
        ld e,b
        call map_glyph
        ld a,(map_nacell)       ; the room's animated meta-tiles
        or a
        ret z
        ld c,a
        ld hl,MAP_ACELL
.m:     push hl
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a                  ; the top left cell's index
        call .cell
        inc l
        call .cell
        ld a,l
        add a,31
        ld l,a
        call .cell
        inc l
        call .cell
        pop hl
        inc hl
        inc hl
        dec c
        jr nz,.m
        ret
.cell:  ld a,h                  ; queue cell HL if it shows glyph E
        add a,TILEMAP/256
        ld h,a
        ld b,(hl)
        sub TILEMAP/256
        ld h,a
        ld a,b
        cp e
        ret nz
        set 7,h                 ; (the glyph too)
        call bg_queue
        res 7,h
        ret

; map_glyph: the 8 lines at HL into glyph E's planes (on a 128K with the
; planes in the mirror, bank 0's and bank 7's copies). Keeps HL, E.
;@ map_glyph(HL=lines:ptr, E=glyph:u8)
;@   internal
;@   clobbers AF D
;@   cost 280..900
;@   stack 6
map_glyph:
        ld d,GLYPHS/256
        IF GLYPHS >= $C000
        ld a,(machine)
        or a
        jr z,.one
        ld a,(bank_port)        ; both copies: bank 0's, then bank 7's
        push af
        xor a
        call page_c000
        push hl
        call map_copy8
        pop hl
        ld d,GLYPHS/256
        ld a,7
        call page_c000
        push hl
        call map_copy8
        pop hl
        pop af
        jp page_c000
.one:
        ENDIF
        push hl
        call map_copy8
        pop hl
        ret

; map_copy8: 8 lines from HL into the glyph planes at DE (D + 1 a line).
;@ map_copy8(HL=lines:ptr, DE=glyph:ptr)
;@   internal
;@   clobbers AF D HL
;@   cost 240
map_copy8:
        ld a,(hl)
        ld (de),a
        inc hl
        inc d
        ld a,(hl)
        ld (de),a
        inc hl
        inc d
        ld a,(hl)
        ld (de),a
        inc hl
        inc d
        ld a,(hl)
        ld (de),a
        inc hl
        inc d
        ld a,(hl)
        ld (de),a
        inc hl
        inc d
        ld a,(hl)
        ld (de),a
        inc hl
        inc d
        ld a,(hl)
        ld (de),a
        inc hl
        inc d
        ld a,(hl)
        ld (de),a
        ret
