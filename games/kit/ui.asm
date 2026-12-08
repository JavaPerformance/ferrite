; =====================================================================
; Ferrite Game Kit 5 - ui (ui_): menus, the choice of controls,
; redefining keys, entering a name (initials) by keys or a letter
; wheel, boxes, centred text, a scrolling ticker line and numbers.
;
;       ld hl,items             ; "START",0,"CONTROLS",0,0
;       ld c,10                 ; first row (an item every 2 rows)
;       ld de,$4746             ; D: the chosen item's colour, E: the rest
;       call ui_menu            ; printed "1 START", "2 CONTROLS"
;   frame:                      ; (a scene with SCN_INPUT: in_new is read)
;       call ui_menu_step       ; A = the item chosen, $FF: none yet
;
; ui_menu_step takes the controls' up, down and fire (in_new: any
; control method), the digit keys (an item at once) and ENTER. The
; routines that wait (ui_redefine, ui_name) run frame by frame until
; they are done (no overruns counted: ui2_sync). Every key read keeps
; bits 0-4 of port $FE only (input.asm: Issue 2 keyboards).
;
; Text is drawn where print_str draws (scr_hi): with a double buffer,
; call scn_single first (scene.asm).
;
;@ module ui uses core screen input input2
;@ reserve UI_VARS 32 any
; =====================================================================

ui_items    equ UI_VARS+0       ; word: the menu's items
ui_row      equ UI_VARS+2       ; the menu's first row
ui_n        equ UI_VARS+3       ; items
;@ var ui_sel:u8 readonly by ui_menu_step
ui_sel      equ UI_VARS+4       ; the item highlighted
ui_colour   equ UI_VARS+5       ; the items' colour
ui_hilite   equ UI_VARS+6       ; the highlighted item's colour
ui_key      equ UI_VARS+7       ; the key down at the last look ($FF none)
ui_tk_text  equ UI_VARS+8       ; word: the ticker's text
ui_tk_ptr   equ UI_VARS+10      ; word: its character now
ui_tk_row   equ UI_VARS+12      ; its row
ui_tk_mask  equ UI_VARS+13      ; the next pixel column of the character
ui_rep      equ UI_VARS+14      ; ui_name: the wheel's repeat count
ui_tmp      equ UI_VARS+15      ; ui_u16: the colour
ui_tmp2     equ UI_VARS+16      ; ui_u16: a digit printed
ui_at       equ UI_VARS+17      ; ui_name: the cursor; ui_redefine: the control
ui_nrow     equ UI_VARS+18      ; ui_name, ui_redefine: the row
ui_ncol     equ UI_VARS+19      ; ui_name: the column
ui_ncolour  equ UI_VARS+20      ; ui_name, ui_redefine: the colour
ui_name_at  equ UI_VARS+21      ; word: ui_name's text; ui_redefine's names

; ---------------------------------------------------------------------
; ui_menu: print a menu: items (texts, each 0-terminated, an empty one
; at the end; at most 9) centred from row, one every 2 rows, numbered
; "1 ..."; item 0 highlighted (colour hilite, the others colour). A key
; already down does not count as a press.
;@ ui_menu(HL=items:ptr<const char>, C=row:u8, E=colour:u8, D=hilite:u8)
;@   clobbers AF AF' BC DE HL
;@   cost 120..700 + 1785..1795 per item + 516 per char
;@   stack 10
; ---------------------------------------------------------------------
ui_menu:
        ld (ui_items),hl
        ld a,c
        ld (ui_row),a
        ld a,e
        ld (ui_colour),a
        ld a,d
        ld (ui_hilite),a
        xor a
        ld (ui_sel),a
        ld (ui_n),a
        call scan_key
        ld (ui_key),a
.item:  ld a,(hl)
        or a
        ret z
        push hl
        ld b,0                  ; the length
.len:   ld a,(hl)
        inc hl
        or a
        jr z,.l2
        inc b
        jr .len
.l2:    ld a,30                 ; (30 - length) / 2: "1 " first
        sub b
        srl a
        ld b,a                  ; B = column
        ld a,(ui_n)
        call ui2_colour         ; C = the item's row, E = its colour
        ld a,(ui_n)
        add a,"1"
        call print_glyph
        inc b
        inc b
        pop hl
        call print_str          ; HL = after it
        push hl
        ld a,e
        call ui2_row            ; the whole row in the item's colour
        pop hl
        ld a,(ui_n)
        inc a
        ld (ui_n),a
        jr .item

; ui2_colour: A = item -> C = its row, E = its colour.
;@ ui2_colour(A=item:u8) -> C=row:u8, E=colour:u8
;@   internal
;@   clobbers AF
;@   cost 90..95
ui2_colour:
        ld e,a
        add a,a
        ld c,a
        ld a,(ui_row)
        add a,c
        ld c,a
        ld a,(ui_sel)
        cp e
        ld a,(ui_hilite)
        jr z,.h
        ld a,(ui_colour)
.h:     ld e,a
        ret

; ---------------------------------------------------------------------
; ui_menu_step: once an update, after read_input: up and down move the
; highlight (round the ends), fire or ENTER choose it, a digit key
; chooses that item. A = the item chosen, $FF while none is.
;@ ui_menu_step() -> A=choice:u8
;@   clobbers F BC DE HL
;@   cost 650..3100
;@   stack 12
;@   requires read_input called this update
; ---------------------------------------------------------------------
ui_menu_step:
        call scan_key           ; keys: a new press only
        ld hl,ui_key
        cp (hl)
        ld (hl),a
        jr z,.ctl
        cp 30                   ; ENTER
        jr z,.sel
        call ui2_digit          ; A = the digit's item, C if none
        jr c,.ctl
        ld hl,ui_n
        cp (hl)
        jr nc,.ctl
        push af
        call ui2_move
        pop af
        ret
.ctl:   ld a,(in_new)
        bit 4,a                 ; IN_FIRE
        jr nz,.sel
        ld c,a
        ld a,(ui_sel)
        bit 3,c                 ; IN_UP
        jr z,.dn
        or a
        jr nz,.up
        ld a,(ui_n)
.up:    dec a
        jr ui2_move_none
.dn:    bit 2,c                 ; IN_DOWN
        jr z,.none
        inc a
        ld hl,ui_n
        cp (hl)
        jr c,ui2_move_none
        xor a
        jr ui2_move_none
.sel:   ld a,(ui_sel)
        ret
.none:  ld a,$FF
        ret

; ui2_move_none: highlight item A; A = $FF (nothing chosen).
;@ ui2_move_none(A=item:u8) -> A=none:u8
;@   internal
;@   clobbers F BC DE HL
;@   cost 1500..1600
;@   stack 10
ui2_move_none:
        call ui2_move
        ld a,$FF
        ret

; ui2_move: highlight item A (the old one back to the items' colour).
;@ ui2_move(A=item:u8)
;@   internal
;@   clobbers AF BC DE HL
;@   cost 1450..1550
;@   stack 8
ui2_move:
        push af
        ld a,(ui_sel)
        call ui2_colour
        ld a,(ui_colour)
        call ui2_row
        pop af
        ld (ui_sel),a
        call ui2_colour
        ld a,(ui_hilite)
                                ; (falls through)
; ui2_row: row C's attributes all A.
;@ ui2_row(A=colour:u8, C=row:u8)
;@   internal
;@   clobbers F BC DE HL
;@   cost 640..660
;@   stack 4
ui2_row:
        ld b,0
        ld d,32
        ld e,1
        jp fill_attr

; ui2_digit: key code A -> A = the digit's item (key 1: item 0 ... key
; 9: item 8), carry if A is no digit key 1-9.
;@ ui2_digit(A=key:u8) -> A=item:u8, C=none:bool
;@   internal
;@   clobbers F
;@   cost 30..70
ui2_digit:
        cp 15                   ; 1-5: codes 15-19
        jr c,.no
        cp 20
        jr nc,.hi
        sub 15
        ret                     ; (NC)
.hi:    cp 21                   ; 9-6: codes 21-24
        jr c,.no
        cp 25
        jr nc,.no
        neg
        add a,29                ; 21 -> 8 (key 9) ... 24 -> 5 (key 6)
        or a                    ; NC
        ret
.no:    scf
        ret

; ---------------------------------------------------------------------
; ui_pressed: NZ if a key went down since the last look (ui_menu,
; ui_menu_step, ui_pressed) or the controls report a new press (in_new:
; read_input called this update). For "press any key" pages: call it
; once when the page starts (a key held then does not count).
;@ ui_pressed() -> NZ=pressed:bool
;@   clobbers AF BC E HL
;@   cost 150..700
;@   stack 2
;@   requires read_input called this update
; ---------------------------------------------------------------------
ui_pressed:
        call scan_key
        ld hl,ui_key
        ld b,(hl)
        ld (hl),a
        cp b
        jr z,.ctl               ; the same as before
        inc a
        ret nz                  ; a key went down (not $FF: released)
.ctl:   ld a,(in_new)
        or a
        ret

; ---------------------------------------------------------------------
; ui_centre: clear row (pixels; attributes colour) and print text
; there, centred (plain characters, no codes). Returns print_str's.
;@ ui_centre(HL=text:ptr<const char>, C=row:u8, E=colour:u8) -> HL=end_ptr:ptr<const char>, B=col:u8
;@   clobbers AF AF' C DE
;@   cost 7888 + 516 per char
;@   stack 12
; ---------------------------------------------------------------------
ui_centre:
        push hl
        push de
        push bc
        ld a,e
        call ui2_row
        pop bc
        push bc
        ld b,0
        ld de,$2001             ; 32 x 1
        call clear_rect
        pop bc
        pop de
        pop hl
        push hl
        ld b,32                 ; 32 - length
.len:   ld a,(hl)
        inc hl
        or a
        jr z,.l
        dec b
        jr .len
.l:     srl b
        pop hl
        jp print_str

; ---------------------------------------------------------------------
; ui_u16: print value as 5 characters, right-aligned (leading zeros as
; spaces). B = the column after it.
;@ ui_u16(HL=value:u16, B=col:u8, C=row:u8, E=colour:u8) -> B=col:u8
;@   clobbers AF AF' DE HL
;@   cost 2500..4200
;@   stack 10
; ---------------------------------------------------------------------
ui_u16:
        ld a,e
        ld (ui_tmp),a
        xor a
        ld (ui_tmp2),a
        ld de,10000
        call .d
        ld de,1000
        call .d
        ld de,100
        call .d
        ld de,10
        call .d
        ld a,l
        add a,"0"
        jr .pr                  ; (the units: always a digit)
.d:     ld a,"0"-1
.s:     inc a
        or a
        sbc hl,de
        jr nc,.s
        add hl,de
        cp "0"
        jr nz,.nz
        ld a,(ui_tmp2)
        or a
        ld a," "
        jr z,.pr
        ld a,"0"
        jr .pr
.nz:    ld d,a
        ld a,1
        ld (ui_tmp2),a
        ld a,d
.pr:    push hl
        ld d,a
        ld a,(ui_tmp)
        ld e,a
        ld a,d
        call print_glyph
        pop hl
        inc b
        ret

; ---------------------------------------------------------------------
; ui_box: a box of cells: pixels cleared, a one-pixel frame on its
; outer edge, attributes colour.
;@ ui_box(B=col:u8, C=row:u8, D=width:u8, E=height:u8, A=colour:u8)
;@   clobbers AF BC D HL
;@   cost 380..440 + 60 per col + 1205..1225 per row + 216 per cell
;@   stack 10
;@   requires width >= 2, height >= 2
; ---------------------------------------------------------------------
ui_box:
        push bc
        push de
        call fill_attr
        pop de
        pop bc
        push bc
        push de
        call clear_rect
        pop de
        pop bc
        call cell_pix           ; the top line
        push hl
        ld a,d
.top:   ld (hl),$FF
        inc l
        dec a
        jr nz,.top
        pop hl
        ld c,e                  ; the sides, row by row
.side:  push hl
        ld b,8
.sl:    set 7,(hl)
        ld a,l
        add a,d
        dec a
        ld l,a
        set 0,(hl)
        sub d
        inc a
        ld l,a
        inc h
        djnz .sl
        pop hl
        ld a,l
        add a,32
        ld l,a
        jr nc,.sn
        ld a,h
        add a,8
        ld h,a
.sn:    dec c
        jr nz,.side
        ld a,l                  ; back one row, its last line
        sub 32
        ld l,a
        jr nc,.bn
        ld a,h
        sub 8
        ld h,a
.bn:    ld a,h
        or 7
        ld h,a
.bot:   ld (hl),$FF
        inc l
        dec d
        jr nz,.bot
        ret

; ---------------------------------------------------------------------
; ui_ticker_init: a ticker on row: clears it (attributes colour); text
; (plain characters, 0-terminated, repeated) scrolls in from the right
; a pixel each ui_ticker.
;@ ui_ticker_init(HL=text:ptr<const char>, C=row:u8, E=colour:u8)
;@   clobbers AF BC DE HL
;@   cost ~3500
;@   stack 8
; ---------------------------------------------------------------------
ui_ticker_init:
        ld (ui_tk_text),hl
        ld (ui_tk_ptr),hl
        ld a,c
        ld (ui_tk_row),a
        ld a,$80
        ld (ui_tk_mask),a
        ld a,e
        push bc
        call ui2_row
        pop bc
        ld b,0
        ld de,$2001
        jp clear_rect

; ---------------------------------------------------------------------
; ui_ticker: scroll the ticker's row one pixel left, the text's next
; pixel column coming in at the right. Once a frame.
;@ ui_ticker()
;@   clobbers AF BC DE HL
;@   cost 8400..8600
;@   stack 2
; ---------------------------------------------------------------------
ui_ticker:
        ld hl,(ui_tk_ptr)
        ld a,(hl)
        or a
        jr nz,.c
        ld hl,(ui_tk_text)      ; the end: again from the start
        ld (ui_tk_ptr),hl
        ld a,(hl)
.c:     ld e,a                  ; DE = the glyph's first line
        ld d,GLYPHS/256
        ld a,(ui_tk_row)
        ld c,a
        ld b,31
        call cell_pix           ; HL = the row's last byte, first line
        ld a,(ui_tk_mask)
        ld c,a
        ld a,8                  ; lines
.line:  push af
        ld a,(de)
        and c
        add a,$FF               ; carry = the pixel
        ld b,32
.r:     rl (hl)
        dec l
        djnz .r
        ld a,l
        add a,32
        ld l,a
        inc h
        inc d
        pop af
        dec a
        jr nz,.line
        ld a,c                  ; the next column
        rrca
        ld (ui_tk_mask),a
        ret nc
        ld hl,(ui_tk_ptr)       ; the next character
        inc hl
        ld (ui_tk_ptr),hl
        ret

; ---------------------------------------------------------------------
; ui_controls: the next control method (in_mode: keyboard, Kempston,
; Sinclair 1, Sinclair 2, cursor, Fuller, mouse, round again); HL = its
; name (in_name). The mouse starts from where it is.
;@ ui_controls() -> HL=name:ptr<const char>
;@   clobbers AF B
;@   cost 100..500
; ---------------------------------------------------------------------
ui_controls:
        ld a,(in_mode)
        inc a
        cp CTRL_COUNT
        jr c,.m
        xor a
.m:     ld (in_mode),a
        cp CTRL_MOUSE
        jr nz,.n
        ld a,$FB
        in a,($DF)
        ld (in2_mx),a
        ld a,$FF
        in a,($DF)
        ld (in2_my),a
        ld a,CTRL_MOUSE
.n:     jp in_name

; ---------------------------------------------------------------------
; ui_redefine: ask for the five keys (right, left, down, up, fire), one
; a row from row: the control's name at column 10, a flashing "?" at
; 17 and then the key's name. A key given already is not taken twice.
; Then keyboard controls (in_mode = CTRL_KEYS). Waits for the keys
; (frame by frame) and for them to go up.
;@ ui_redefine(C=row:u8, E=colour:u8)
;@   clobbers AF AF' BC DE HL
;@   stack 10+
;@   requires interrupts on
; ---------------------------------------------------------------------
ui_redefine:
        ld a,c
        ld (ui_nrow),a
        ld a,e
        ld (ui_ncolour),a
        xor a
        ld (ui_at),a
        ld hl,ui2_controls
        ld (ui_name_at),hl
.ctl:   call ui2_place          ; B = 10, C = the row, E = the colour
        ld b,10
        ld hl,(ui_name_at)
        call print_str
        ld (ui_name_at),hl
        ld b,17
        ld a,e
        or $80                  ; flashing
        ld e,a
        ld a,"?"
        call print_glyph
        call ui2_release
.key:   call ui2_sync
        call scan_key
        cp $FF
        jr z,.key
        ld (ui_key),a
        call key_bits           ; D = the half-row, E = the bit
        ld hl,in_keys           ; an earlier control's key?
        ld a,(ui_at)
        or a
        jr z,.new
        ld b,a
.dup:   ld a,(hl)
        inc hl
        cp d
        jr nz,.nx
        ld a,(hl)
        cp e
        jr z,.key               ; taken: another
.nx:    inc hl
        djnz .dup
.new:   ld a,(ui_at)
        ld c,a
        ld a,(ui_key)
        call set_key
        ld a,(ui_key)
        call key_name
        call ui2_place
        ld b,17
        call print_str
        ld hl,ui_at
        inc (hl)
        ld a,(hl)
        cp 5
        jr c,.ctl
        xor a
        ld (in_mode),a
        jp ui2_release

; ui2_place: C = ui_nrow + ui_at, E = ui_ncolour.
;@ ui2_place() -> C=row:u8, E=colour:u8
;@   internal
;@   clobbers AF
;@   cost 52
ui2_place:
        ld a,(ui_at)
        ld c,a
        ld a,(ui_nrow)
        add a,c
        ld c,a
        ld a,(ui_ncolour)
        ld e,a
        ret

ui2_controls:
        db "RIGHT",0,"LEFT",0,"DOWN",0,"UP",0,"FIRE",0

; ui2_sync: wait for the next frame (idle_hook while waiting), not
; counted in `overruns`: a menu's wait for a key is no update late.
;@ ui2_sync()
;@   internal
;@   clobbers AF BC DE HL
;@   stack 2+
;@   requires interrupts on
ui2_sync:
        ld a,(frames)           ; (an interrupt after this: no wait)
        ld (last_frame),a
.w:     call idle_hook
        ld hl,frames
        ld a,(last_frame)
        cp (hl)
        jr z,.w
        ld a,(hl)
        ld (last_frame),a
        ret

; ui2_release: wait (frame by frame) until no key is down and the
; controls report nothing.
;@ ui2_release()
;@   internal
;@   clobbers AF BC DE HL
;@   stack 8+
;@   requires interrupts on
ui2_release:
        call ui2_sync
        call in_any
        jr nz,ui2_release
        ret

; ---------------------------------------------------------------------
; ui_name: edit name (0-terminated; its length stays) at column col,
; row row in colour, the character at the cursor flashing. Keyboard
; controls: letter and digit keys type, CAPS SHIFT goes back. Other
; controls, the letter wheel: up and down turn the character (A-Z, 0-9,
; space; held: repeats), fire or right go on, left back. ENTER, or the
; last character, ends it. Waits (frame by frame) until then.
;@ ui_name(HL=name:ptr<char>, B=col:u8, C=row:u8, E=colour:u8)
;@   clobbers AF AF' BC DE HL
;@   stack 12+
;@   requires interrupts on, a name of at least 1 character
; ---------------------------------------------------------------------
ui_name:
        ld (ui_name_at),hl
        ld a,b
        ld (ui_ncol),a
        ld a,c
        ld (ui_nrow),a
        ld a,e
        ld (ui_ncolour),a
        xor a
        ld (ui_at),a
        ld (ui_rep),a
        call ui2_release
        ld a,$FF
        ld (ui_key),a
        call read_input         ; (in_now: nothing new at the start)
.loop:  call ui2_show
        call ui2_sync
        call read_input
        call scan_key
        ld hl,ui_key
        cp (hl)
        ld (hl),a
        jr z,.wheel             ; no new key
        cp 30                   ; ENTER: done
        jr z,.done
        or a                    ; CAPS SHIFT: back
        jr z,.back
        ld c,a
        ld a,(in_mode)
        or a
        jr nz,.wheel            ; (joysticks on keys: the keys do not type)
        ld a,c
        cp $FF
        jr z,.loop
        call key_name           ; one character?
        inc hl
        ld a,(hl)
        or a
        jr nz,.loop
        dec hl
        ld a,(hl)
        jr .put
.wheel: ld a,(in_mode)
        or a
        jr z,.loop
        ld a,(in_new)
        and $11                 ; IN_FIRE, IN_RIGHT: the next
        jr nz,.next
        ld a,(in_new)
        and 2                   ; IN_LEFT
        jr nz,.back
        ld a,(in_now)
        and $0C                 ; IN_UP, IN_DOWN
        jr z,.loop
        ld c,a
        ld a,(in_new)
        and $0C
        ld a,12                 ; just pressed: turn, then wait 12
        jr nz,.turn
        ld hl,ui_rep
        dec (hl)
        jr nz,.loop
        ld a,4                  ; held: every 4
.turn:  ld (ui_rep),a
        call ui2_turn
        jr .loop
.put:   push af                 ; type A at the cursor, go on
        call ui2_char
        pop af
        ld (hl),a
.next:  ld hl,ui_at
        inc (hl)
        call ui2_char
        ld a,(hl)
        or a
        jr nz,.loop             ; the end: done
.done:  ld a,$FF                ; (no cursor)
        ld (ui_at),a
        call ui2_show
        jp ui2_release
.back:  ld hl,ui_at
        ld a,(hl)
        or a
        jp z,.loop
        dec (hl)
        jp .loop

; ui2_turn: the letter wheel: the character at the cursor on (C bit 3:
; IN_UP) or back: A-Z, 0-9, space, round again.
;@ ui2_turn(C=dir:u8)
;@   internal
;@   clobbers AF B HL
;@   cost 120..190
;@   stack 2
ui2_turn:
        call ui2_char           ; HL = the character
        ld a,(hl)
        bit 3,c                 ; up: on
        jr z,.down
        cp " "
        ld b,"A"
        jr z,.set
        cp "Z"
        ld b,"0"
        jr z,.set
        cp "9"
        ld b," "
        jr z,.set
        inc a
        ld (hl),a
        ret
.down:  cp " "
        ld b,"9"
        jr z,.set
        cp "0"
        ld b,"Z"
        jr z,.set
        cp "A"
        ld b," "
        jr z,.set
        dec a
        ld (hl),a
        ret
.set:   ld (hl),b
        ret

; ui2_char: HL = the name's character at the cursor.
;@ ui2_char() -> HL=place:ptr<char>
;@   internal
;@   clobbers AF
;@   cost 60..65
ui2_char:
        ld a,(ui_at)
        ld hl,(ui_name_at)
        add a,l
        ld l,a
        ret nc
        inc h
        ret

; ui2_show: draw the name, the cursor's character flashing.
;@ ui2_show()
;@   internal
;@   clobbers AF AF' BC D HL
;@   cost ~500 per char
;@   stack 10
ui2_show:
        ld hl,(ui_name_at)
        ld a,(ui_ncol)
        ld b,a
        ld a,(ui_nrow)
        ld c,a
        ld a,(ui_at)
        ld d,a                  ; D = characters before the cursor
.c:     ld a,(hl)
        or a
        ret z
        inc hl
        push hl
        push de
        ld h,a
        ld a,(ui_ncolour)
        ld e,a
        inc d
        dec d
        jr nz,.p
        or $80                  ; the cursor: flashing
        ld e,a
.p:     ld a,h
        call print_glyph
        pop de
        pop hl
        dec d
        inc b
        jr .c
