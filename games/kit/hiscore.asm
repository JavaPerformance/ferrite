; =====================================================================
; Ferrite Game Kit - hiscore (hs_): a hi-score table of HS_N entries,
; each a packed BCD score (HS_BYTES bytes, most significant first, as
; the base Kit's bcd_add and print_bcd keep them) and a name of HS_NAME
; letters, best first.
;
;       ld hl,my_scores         ; HS_N entries to start with
;       call hs_init
;       ...
;       ld hl,score             ; game over: does it go in?
;       call hs_check           ; A = rank 0..HS_N-1, $FF: no
;       cp $FF
;       jr z,.no
;       push af
;       ld hl,name              ; the player's initials (ui_name)
;       ...
;       pop af
;       ld hl,score
;       ld de,name
;       call hs_insert          ; the lower entries move down
;       ld bc,10*256+8          ; column 10, row 8
;       ld de,$4647             ; the new entry yellow, the rest white
;       call hs_show
;
; The table is hs_tab (HS_TAB): save and load it with sav_ (save.asm)
; as it is, HS_N * HS_SIZE bytes.
;
;@ module hiscore uses core screen util
;@ config HS_N 5
;@ config HS_BYTES 3
;@ config HS_NAME 3
;@ config HS_GAP 2
;@ reserve HS_TAB HS_N*(HS_BYTES+HS_NAME) any
;@ reserve HS_VARS 2 any
; =====================================================================

;@ const HS_SIZE
HS_SIZE     equ HS_BYTES+HS_NAME        ; bytes an entry
;@ struct hs_entry HS_SIZE
;@   field score:u8[HS_BYTES] @0
;@   field name:char[HS_NAME] @HS_BYTES
;@ var hs_tab:hs_entry[HS_N] at HS_TAB
;@ var hs_mark:u8 readonly by hs_insert
hs_tab      equ HS_TAB
hs_mark     equ HS_VARS+0       ; the entry hs_insert wrote last ($FF none)
hs2_rank    equ HS_VARS+1       ; scratch

; ---------------------------------------------------------------------
; hs_init: the table from defaults (HS_N entries, best first); no
; entry marked.
;@ hs_init(HL=defaults:ptr<const hs_entry>)
;@   clobbers AF BC DE HL
;@   cost 45 + 21 per byte
; ---------------------------------------------------------------------
hs_init:
        ld de,HS_TAB
        ld bc,HS_N*HS_SIZE
        ldir
        ld a,$FF
        ld (hs_mark),a
        ret

; ---------------------------------------------------------------------
; hs_check: the rank score (HS_BYTES of packed BCD, most significant
; first) would take: 0 = best, ... HS_N-1; $FF if it beats no entry (a
; score equal to an entry goes below it).
;@ hs_check(HL=score:ptr<const u8>) -> A=rank:u8
;@   clobbers F C DE
;@   cost 180..1140
;@   stack 6
; ---------------------------------------------------------------------
hs_check:
        ld de,HS_TAB
        ld c,0
.r:     push hl
        push de
        push bc
        ld b,HS_BYTES
.b:     ld a,(de)               ; entry < score: the rank
        cp (hl)
        jr c,.got
        jr nz,.no
        inc hl
        inc de
        djnz .b
.no:    pop bc                  ; (equal or more: below it)
        pop hl
        ld de,HS_SIZE
        add hl,de
        ex de,hl
        pop hl
        inc c
        ld a,c
        cp HS_N
        jr nz,.r
        ld a,$FF
        ret
.got:   pop bc
        pop de
        pop hl
        ld a,c
        ret

; ---------------------------------------------------------------------
; hs_insert: put score (HS_BYTES BCD) and name (HS_NAME characters) in
; at rank (hs_check's; $FF or more: nothing); the entries below move
; down one and the last drops out. hs_mark = rank.
;@ hs_insert(A=rank:u8, HL=score:ptr<const u8>, DE=name:ptr<const char>)
;@   clobbers AF BC DE HL
;@   cost 120..520 + 21 per byte
;@   stack 6
; ---------------------------------------------------------------------
hs_insert:
        cp HS_N
        ret nc
        ld (hs_mark),a
        push de
        push hl
        ld (hs2_rank),a
        ld b,a                  ; bytes below the rank's entry to move:
        ld a,HS_N-1             ; (HS_N-1-rank) * HS_SIZE
        sub b
        jr z,.put
        ld b,a
        ld hl,0
        ld de,HS_SIZE
.m:     add hl,de
        djnz .m
        ld b,h
        ld c,l
        ld hl,HS_TAB+(HS_N-1)*HS_SIZE-1
        ld de,HS_TAB+HS_N*HS_SIZE-1
        lddr
.put:   ld a,(hs2_rank)
        call hs2_entry
        ex de,hl                ; DE = the entry
        pop hl                  ; the score
        ld bc,HS_BYTES
        ldir
        pop hl                  ; the name
        ld bc,HS_NAME
        ldir
        ret

; hs2_entry: HL = entry A of the table. Clobbers F, B, DE.
;@ hs2_entry(A=rank:u8) -> HL=entry:ptr<hs_entry>
;@   internal
;@   clobbers AF B DE
;@   cost 45..350
hs2_entry:
        ld hl,HS_TAB
        or a
        ret z
        ld b,a
        ld de,HS_SIZE
.e:     add hl,de
        djnz .e
        ret

; ---------------------------------------------------------------------
; hs_show: print the table at column col, row row, an entry every
; HS_GAP rows: "1 ABC 012345" (the rank, the name, the score's digits)
; in colour, the marked entry (hs_mark) in mark.
;@ hs_show(B=col:u8, C=row:u8, E=colour:u8, D=mark:u8)
;@   clobbers AF AF' C HL
;@   cost ~2900 per entry
;@   stack 22
; ---------------------------------------------------------------------
hs_show:
        ld hl,HS_TAB
        xor a
.e:     push af                 ; the rank
        push de
        push bc
        ld e,a
        ld a,(hs_mark)
        cp e
        ld a,e
        pop bc
        pop de
        push de
        jr nz,.c
        ld e,d                  ; marked
.c:     push bc
        push hl
        add a,"1"
        cp "9"+1
        jr c,.d
        ld a,"0"                ; (the tenth)
.d:     push de
        call print_glyph
        pop de
        inc b
        inc b
        pop hl
        push hl
        push de
        ld de,HS_BYTES          ; the name, after the score
        add hl,de
        pop de
        ld a,HS_NAME
.n:     push af
        ld a,(hl)
        inc hl
        push hl
        push de
        call print_glyph
        pop de
        pop hl
        inc b
        pop af
        dec a
        jr nz,.n
        inc b
        pop hl                  ; the score
        push hl
        ld a,HS_BYTES
        call print_bcd
        pop hl
        ld de,HS_SIZE
        add hl,de
        pop bc
        ld a,c
        add a,HS_GAP
        ld c,a
        pop de
        pop af
        inc a
        cp HS_N
        jr nz,.e
        ret

; (the configuration's limits; at the end, where [kit] strip does not take it for
; code running into the first routine)
        assert HS_N >= 1 && HS_N <= 10 && HS_BYTES >= 1 && HS_BYTES <= 4 && HS_NAME >= 1 && HS_NAME <= 10
