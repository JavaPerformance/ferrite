; The six games share keys, character output, and a 32 by 14 cell stage.
; Each game provides its own scenery, patterns, colours and simulation.
; The upper, uncontended RAM holds the compositor. Kit games keep bank 0
; mapped while playing. Red Tarn uses C000-CFFF for its separate ghost trace.
wanted      equ $d000
seen        equ $d200
play_state  equ $7000       ; 0 introduction, 1 playing, 2 won, 3 lost
edition     equ $7001
lives       equ $7002
points      equ $7003
tick        equ $7004
held        equ $7005       ; right left down up fire (bits 0..4)
pressed     equ $7006
paper_ink   equ $7007
scan_y      equ $7008
game_data   equ $7100
VIEW_TOP    equ 5
VIEW_ROWS   equ 14
        org $8000
start:  di
        ld sp,$bdf0
        IFDEF USE_KIT
        call kit_init
        call input_init
        ELSE
        im 1
        ei
        ENDIF
        xor a
        ld (held),a
        call introduction
game_loop:
        call wait_refresh
        call keyboard
        ld a,$fb                 ; R always returns to the instructions
        in a,($fe)
        bit 3,a
        jr nz,.mode
        ld a,(play_state)
        or a
        call nz,introduction
        jr game_loop
.mode:  ld a,(play_state)
        cp 1
        jr z,.playing
        ld a,(pressed)
        bit 4,a
        jr z,game_loop
        ld a,3
        ld (lives),a
        ld a,1
        ld (edition),a
        call begin_stage
        jr game_loop
.playing:
        ld hl,tick
        inc (hl)
        call game_step
        ld a,(play_state)
        cp 1
        jr nz,game_loop
        call present
        jr game_loop

wait_refresh:
        IFDEF USE_KIT
        jp frame_sync
        ELSE
        halt
        ret
        ENDIF

keyboard:
        IFDEF USE_KIT
        call read_input
        ELSE
        ld a,$df
        in a,($fe)
        cpl
        and 3
        ld b,a
        ld a,$fd
        in a,($fe)
        bit 0,a
        jr nz,.up
        set 2,b
.up:    ld a,$fb
        in a,($fe)
        bit 0,a
        jr nz,.space
        set 3,b
.space: ld a,$7f
        in a,($fe)
        bit 0,a
        jr nz,.read
        set 4,b
.read:  ld a,b
        ENDIF
        ld b,a
        ld a,(held)
        cpl
        and b
        ld (pressed),a
        ld a,b
        ld (held),a
        ret

introduction:
        xor a
        ld (play_state),a
        call clear_screen
        call banner
        ld hl,brief
        ld d,5
        call paragraph
        ld de,$1502
        ld hl,start_text
        jp write_text
start_text: db "SPACE   START A NEW GAME",0
win_text: db "ALL THREE CHAPTERS COMPLETE",0
lost_text: db "THE RUN HAS ENDED",0
again_text: db "SPACE   TRY AGAIN",0
status_text: db "STAGE      LIFE      SCORE",0
begin_stage:
        ld a,1
        ld (play_state),a
        xor a
        ld (tick),a
        ld (points),a
        call clear_screen
        call banner
        ld hl,status_text
        ld de,$0301
        call write_text
        ld hl,controls
        ld d,20
        call paragraph
        call game_init
        jp present
banner: ld hl,game_title
        ld de,$0101
        jp write_text
; Called once for a miss. The game continues from its current position.
miss:   ld hl,lives
        dec (hl)
        ret nz
        ld a,3
        ld hl,lost_text
        jr ending
; A stage's goal has been achieved.
advance:
        ld hl,edition
        inc (hl)
        ld a,(hl)
        cp 4
        jp c,begin_stage
        ld a,2
        ld hl,win_text
ending: ld (play_state),a
        push hl
        call clear_screen
        call banner
        pop hl
        ld de,$0902
        call write_text
        ld hl,again_text
        ld de,$0c02
        jp write_text
clear_screen:
        xor a
        out ($fe),a
        ld hl,$4000
        ld de,$4001
        ld bc,6143
        ld (hl),a
        ldir
        ld a,TEXT_COLOUR
        ld (paper_ink),a
        ld hl,$5800
        ld de,$5801
        ld bc,767
        ld (hl),a
        ldir
        ld hl,seen
        ld de,seen+1
        ld bc,VIEW_ROWS*32-1
        ld (hl),255
        ldir
        ret
; NUL-terminated lines followed by 255. Text begins at column 1.
paragraph:
.next:  ld a,(hl)
        cp 255
        ret z
        ld e,1
        push de
        call write_text
        pop de
        inc d
        jr .next
write_text:
        ld a,(hl)
        inc hl
        or a
        ret z
        push hl
        push de
        call rom_char
        pop de
        pop hl
        inc e
        jr write_text
rom_char:
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        ld bc,$3c00
        add hl,bc
        ld a,(paper_ink)
        jp cell_blit

; One character cell. HL points at eight scan lines, DE is row/column.
cell_blit:
        push hl
        ld b,a
        ld a,d
        rrca
        rrca
        rrca
        and $e0
        or e
        ld l,a
        ld a,d
        rrca
        rrca
        rrca
        and 3
        add a,$58
        ld h,a
        ld (hl),b
        ld a,d
        and $18
        or $40
        ld h,a
        pop de
        ld b,8
.line:  ld a,(de)
        ld (hl),a
        inc de
        inc h
        djnz .line
        ret

; A = pattern number, D/E = stage row/column. Out-of-bounds drawings clip.
place:  ld b,a
        ld a,e
        cp 32
        ret nc
        ld a,d
        cp VIEW_ROWS
        ret nc
        ld l,d
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld d,0
        add hl,de
        ld de,wanted
        add hl,de
        ld (hl),b
        ret

present:
        ld hl,scenery
        ld de,wanted
        ld bc,VIEW_ROWS*32
        ; Copy a scan row in two blocks of sixteen. LDI costs 16 T, while
        ; repeating LDIR itself costs 21 T for each byte except the last.
.copy16:
        ldi
        ldi
        ldi
        ldi
        ldi
        ldi
        ldi
        ldi
        ldi
        ldi
        ldi
        ldi
        ldi
        ldi
        ldi
        ldi
        jp pe,.copy16
        call game_draw
        IF FRAME_DIV = 2
        ; The two-refresh games compose after the input interrupt, then
        ; begin writing at the next interrupt, ahead of the first ULA fetch.
        call wait_refresh
        ENDIF
        ld a,VIEW_TOP
        ld (scan_y),a
        ld hl,seen
        ld de,wanted
.row:   ld b,32
.cell:  ld a,(de)
        cp (hl)
        jr z,.next
        ld (hl),a
        push bc
        push de
        push hl
        ld l,a
        ld h,0
        ld de,colours
        add hl,de
        ld c,(hl)
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        ld de,patterns
        add hl,de
        ld a,32
        sub b
        ld e,a
        ld a,(scan_y)
        ld d,a
        ld a,c
        call cell_blit
        pop hl
        pop de
        pop bc
.next:  inc de
        inc hl
        djnz .cell
        ld a,(scan_y)
        inc a
        ld (scan_y),a
        cp VIEW_TOP+VIEW_ROWS
        jr nz,.row
        ld a,(edition)
        ld de,$0307
        call digit
        ld a,(lives)
        ld de,$0311
        call digit
        ld a,(points)
        ld de,$031c
digit:  add a,48
        jp rom_char

; Look up a byte table at HL, indexed by A.
lookup: ld e,a
        ld d,0
        add hl,de
        ld a,(hl)
        ret
; Absolute difference between A and B.
distance: sub b
        ret nc
        neg
        ret
