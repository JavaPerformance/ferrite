; =====================================================================
; Ferrite Game Kit - multi (mc_): an 8x2 multicolour band. Inside the
; band every cell has four attributes, one per two pixel lines, so a
; 16-column title or HUD band shows colour bars, gradients and lettering
; with no 8x8 clash. It races the beam on the 48K, the 128K/+2, the
; +2A/+3 and the Pentagon (early and late ULAs), and falls back to plain
; 8x8 colours on a turbo CPU (guard.asm) or an unknown model.
;
;       call fr_detect          ; A = the model (frame.asm)
;       push af
;       ld hl,my_band           ; MC_ROWS x 4 slots x 16 attributes
;       call mc_load
;       pop af
;       call mc_on              ; last of the ISR hooks: A = 1 racing,
;                               ; 0 = the plain fallback (mc_static)
;       ...                     ; the band is redrawn by every interrupt
;       call mc_off             ; the hook goes, the plain colours stay
;
; The band: columns MC_COL..MC_COL+15 of character rows MC_ROW ..
; MC_ROW+MC_ROWS-1. MC_BUF holds, for each row, four slots of 16
; attributes (lines 0-1, 2-3, 4-5, 6-7): 64 bytes a row.
;
; How: mc_isr is the first ISR hook (call mc_on after snd_init and
; fr_init: they chain theirs behind it). It waits for the beam, then for
; each slot reads 16 attributes into AF BC DE HL and their alternates
; (POP) and writes them (PUSH, right to left) in the horizontal blank
; before the slot's first line: the line above has been read and the
; next one not yet. A slot takes exactly two lines (448 T on 224-T lines,
; 456 on 228-T lines; only a 4-T padding step differs per model), so the
; writes stay in the blank all the way down. The window is 72 T wide
; and the band aims at its middle (MC_AIM), so the interrupt's own
; jitter (0-3 T from a HALT, up to 23 T from a long instruction) and a
; late ULA (+1 T) do not matter. MC_ENTRY is the T-state at which the
; ISR reaches mc_isr: 220 for the Kit's IM 2 routine without Sprites
; (tests/peripherals.rs measures it).
;
; Cost: interrupts stay off from the interrupt to the band's last line,
; MC_ENTRY + about P + (8 (MC_ROW + MC_ROWS) - 1) L T (P the first pixel
; line's T-state: 14,336 48K, 14,362 128K/+3, 17,988 Pentagon; L the
; line: 224 or 228): a band at rows 1-3 takes the first 21.5 kT of a
; 48K frame. The main loop has the rest.
;
;@ module multi uses core guard
;@ config MC_ROW 1
;@ config MC_ROWS 3
;@ config MC_COL 8
;@ config MC_ENTRY 220
;@ config MC_AIM 62
;@ reserve MC_VARS 16 fast
;@ reserve MC_BUF MC_ROWS*64 fast
; =====================================================================

;@ var mc_active:u8 readonly
mc_active   equ MC_VARS+0       ; 1: the band races the beam
mc_k        equ MC_VARS+1       ; slots left in this row
mc_left     equ MC_VARS+2       ; rows left
mc_sp       equ MC_VARS+3       ; word: SP the ISR had
mc_next     equ MC_VARS+5       ; 3 bytes: the hook that was there

MC_S0       equ 7               ; the first wait's NOP sled
MC_S        equ 12              ; a slot's NOP sled
MC_N        equ 6               ; a slot's DJNZ count (78 T)
; A slot is 390 + 13 MC_N - 4 k T: k = 5 for 448, 3 for 456.
MC_ATTR     equ $5800+32*MC_ROW+MC_COL+16

; Per model: the first wait (26-T loops, word), its sled skip, the
; slot's sled skip. The first PUSH of slot 0 comes MC_AIM T after the
; beam has started the band's line above: W0 = P + (8 MC_ROW - 1) L +
; 4 MC_COL + MC_AIM; from mc_isr to it: 98 + (26 n - 5) + 12 + 4 (MC_S0 -
; k0) + (13 MC_N + 14 + 4 MC_S - 4 k) + 108 T, so 26 n - 4 k0 = MC_W..
; Measured (tests/peripherals.rs): every MC_AIM from 28 to 96 works on the
; 48K, 128K and +3, early and late; the Pentagon's ULA reads 26 T later,
; so its aim is 26 more.
MC_W48      equ 14336+(8*MC_ROW-1)*224+4*MC_COL+MC_AIM-MC_ENTRY-(98-5+12+4*MC_S0+13*MC_N+14+4*MC_S-4*5+108)
MC_W128     equ 14362+(8*MC_ROW-1)*228+4*MC_COL+MC_AIM-MC_ENTRY-(98-5+12+4*MC_S0+13*MC_N+14+4*MC_S-4*3+108)
MC_WPENT    equ 17988+(8*MC_ROW-1)*224+4*MC_COL+MC_AIM+26-MC_ENTRY-(98-5+12+4*MC_S0+13*MC_N+14+4*MC_S-4*5+108)
mc_models:
        dw MC_W48/26+1
        db (28-MC_W48%26)/4,5
        dw MC_W128/26+1
        db (28-MC_W128%26)/4,3
        dw MC_W128/26+1
        db (28-MC_W128%26)/4,3
        dw MC_WPENT/26+1
        db (28-MC_WPENT%26)/4,5
        assert MC_ROWS >= 1 && MC_ROWS <= 8 && MC_COL <= 16
        assert MC_ROW+MC_ROWS <= 24 && MC_ROW >= 1
        assert MC_W48 > 0 && MC_W128 > 0 && MC_WPENT > 0

; ---------------------------------------------------------------------
; mc_load: copy the band's attributes (MC_ROWS x 64 bytes: per row four
; slots of 16, lines 0-1 first) from HL into MC_BUF. The next interrupt
; shows them (racing), or call mc_static (the fallback).
;@ mc_load(HL=src:ptr<const u8>)
;@   clobbers F BC DE HL
;@   cost 21 per byte + 37
; ---------------------------------------------------------------------
mc_load:
        ld de,MC_BUF
        ld bc,MC_ROWS*64
        ldir
        ret

; ---------------------------------------------------------------------
; mc_on: A = the model (fr_detect: 0 48K, 1 128K/+2, 2 +2A/+3, 3
; Pentagon, 4 TC2048 as a 48K). Checks the CPU (tg_check, a frame or
; two); on a Spectrum's 3.5 MHz the band races the beam from the next
; interrupt (A = 1); on a turbo CPU or another model it shows each
; cell's first slot instead (mc_static, A = 0). Call it after snd_init
; and fr_init. Again: only the model is set again.
;@ mc_on(A=model:u8) -> A=racing:u8
;@   clobbers F BC DE HL
;@   stack 2
;@   requires kit_init called, interrupts on, code in $8000-$BFFF
; ---------------------------------------------------------------------
mc_on:
        cp 4
        jr nz,.m
        xor a                   ; TC2048: the 48K's timing
.m:     cp 4
        jr nc,.off
        ld e,a
        call tg_check
        or a
        jr nz,.off
        ld a,e
        add a,a
        add a,a
        add a,mc_models&255
        ld l,a
        ld a,mc_models/256
        adc a,0
        ld h,a
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld (mc_isr.i0+1),de     ; the first wait
        ld a,(hl)
        inc hl
        ld (mc_isr.if+1),a      ; its sled skip
        ld a,(hl)
        ld (mc_isr.sf+1),a      ; the slot's
        ld a,(mc_active)
        or a
        jr nz,.on
        di
        ld hl,isr_hook          ; the hook that was there, then ours
        ld de,mc_next
        ld bc,3
        ldir
        ld hl,mc_isr
        ld (isr_hook+1),hl
        ld a,$C3
        ld (isr_hook),a
        ld a,1
        ld (mc_active),a
        ei
.on:    ld a,1
        ret
.off:   call mc_off
        xor a
        ret

; ---------------------------------------------------------------------
; mc_off: the band stops racing (the hook that was there comes back)
; and shows each cell's first slot (mc_static).
;@ mc_off()
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
mc_off:
        ld a,(mc_active)
        or a
        jr z,mc_static
        di
        ld hl,mc_next
        ld de,isr_hook
        ld bc,3
        ldir
        xor a
        ld (mc_active),a
        ei
; mc_static: the plain picture: each cell of the band gets its first
; slot's attribute (lines 0-1) for all eight lines.
;@ mc_static()
;@   clobbers AF BC DE HL
;@   cost 390 per row + 38
; ---------------------------------------------------------------------
mc_static:
        ld hl,MC_BUF
        ld de,MC_ATTR-16
        ld a,MC_ROWS
.r:     ld bc,16
        ldir
        ld bc,48                ; the next row's first slot
        add hl,bc
        ld c,16                 ; and the next attribute row
        ex de,hl
        add hl,bc
        ex de,hl
        dec a
        jr nz,.r
        ret

; ---------------------------------------------------------------------
; mc_isr: the ISR hook (interrupts off): the band, then the hook that
; was there. Every path takes the same time (the slot loop is exact).
;@ mc_next()
;@   internal
;@   clobbers all
;@   stack ?
;@ mc_isr()
;@   internal
;@   clobbers all
;@   stack 0+
; ---------------------------------------------------------------------
mc_isr:
        ld (mc_sp),sp           ; 20
        ld ix,MC_BUF            ; 14
        ld iy,MC_ATTR           ; 14
        ld a,4                  ; 7
        ld (mc_k),a             ; 13
        ld a,MC_ROWS            ; 7
        ld (mc_left),a          ; 13  (98 T to here with the next LD)
.i0:    ld hl,1                 ; 10  (patched: the first wait)
.iw:    dec hl                  ; 6
        ld a,h                  ; 4
        or l                    ; 4
        jr nz,.iw               ; 12  (26 n - 5 T)
.if:    jr .if0                 ; 12  (patched: NOPs skipped)
.if0:
        rept MC_S0
        nop
        endr
; A slot: wait, read 16 attributes, write them in the blank, next.
.slot:  ld b,MC_N               ; 7
.sd:    djnz .sd                ; 13 MC_N - 5
.sf:    jr .sf0                 ; 12  (patched: NOPs skipped)
.sf0:
        rept MC_S
        nop
        endr
        ld sp,ix                ; 10  read: bytes 0-7, then 8-15
        pop af
        pop bc
        pop de
        pop hl
        exx
        ex af,af'
        pop af
        pop bc
        pop de
        pop hl
        ld sp,iy                ; 10  (108 T)
        push hl                 ; columns 15, 14 first
        push de
        push bc
        push af
        exx
        ex af,af'
        push hl
        push de
        push bc
        push af                 ; columns 1, 0 (96 T)
        ld de,16                ; 10
        add ix,de               ; 15
        ld hl,mc_k              ; 10
        dec (hl)                ; 11
        jr z,.nr                ; 7 / 12
        ld a,(0)                ; 13  (the same time as the row step)
        ld a,(0)                ; 13
        ld a,(0)                ; 13
        ld a,0                  ; 7
        ld a,0                  ; 7
        nop                     ; 4
        nop                     ; 4
        jp .slot                ; 10
.nr:    ld (hl),4               ; 10
        ld de,32                ; 10
        add iy,de               ; 15
        ld hl,mc_left           ; 10
        dec (hl)                ; 11
        jp nz,.slot             ; 10
        ld sp,(mc_sp)
        jp mc_next
