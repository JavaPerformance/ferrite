; =====================================================================
; Ferrite Game Kit 2 - ulaplus (up_): the ULAplus 64-colour palette,
; with a silent fallback: without ULAplus the standard 15 colours show
; and nothing else changes (the same attributes, the same picture).
;
;       call up_detect          ; A = 1 if ULAplus answers
;       ld hl,my_palette        ; 64 entries, G3 R3 B2 (U5.2 exports them)
;       call up_load            ; A = 1 shown, 0 = no ULAplus (fallback)
;       ...
;       call up_off             ; the standard colours again
;
; ULAplus: register select at $BF3B, data at $FF3B. Registers 0-63 are
; the palette: four colour sets (CLUTs) of 16, ink 0-7 then paper 0-7,
; chosen by an attribute's FLASH and BRIGHT bits (set = FLASH*2+BRIGHT).
; Register 64 ($40) is the mode: 1 = palette on. Entries are GRB 3:3:2.
;
; Editor hook (the U5.2 palette editor's live preview): the studio
; writes up_pal (64 bytes) and sets up_dirty = 1; the game's frame loop
; calls up_frame, which loads it (only when changed: 33 T otherwise).
; up_save reads the palette back from the chip into memory, so the
; game can store the player's choice (sav_ in K5).
;
;@ module ulaplus
;@ reserve UP_VARS 68 any
; =====================================================================

;@ var up_have:u8 readonly
;@ var up_dirty:u8
;@ var up_pal:u8[64]
up_have     equ UP_VARS+0       ; 1: ULAplus answered (up_detect)
up_dirty    equ UP_VARS+1       ; 1: up_pal changed, up_frame loads it
up_on       equ UP_VARS+2       ; 1: the palette is shown
up_pal      equ UP_VARS+4       ; 64 entries (G3 R3 B2)

; ---------------------------------------------------------------------
; up_detect: A = 1 if ULAplus answers (also up_have), else 0. Palette
; entry 0 is written $5A and $A5 and read back, each 10 times 37 T apart
; (without ULAplus, $FF3B reads the floating bus or $FF: never both
; values all ten times), then left 0. The mode is left off.
;@ up_detect() -> A=present:u8
;@   clobbers F BC DE L
;@   cost 300..1900
;@   stack 2
; ---------------------------------------------------------------------
up_detect:
        ld e,$5A
        call .one
        jr nz,.no
        ld e,$A5
        call .one
        jr nz,.no
        ld e,0
        call .one
        ld a,1
        jr .done
.no:    xor a
.done:  ld (up_have),a
        ld bc,$BF3B             ; mode off
        ld l,$40
        out (c),l
        ld b,$FF
        ld l,0
        out (c),l
        ret
; entry 0 = E, read back 10 times: Z if every read matched
.one:   ld bc,$BF3B
        xor a
        out (c),a               ; register 0
        ld b,$FF
        out (c),e
        ld d,10
.r:     in a,(c)                ; 12
        cp e                    ; 4
        ret nz                  ; 5
        dec d                   ; 4
        jr nz,.r                ; 12
        ret

; ---------------------------------------------------------------------
; up_load: HL = 64 palette entries: copied into up_pal and, with
; ULAplus, written to the chip and shown (A = 1). Without it A = 0 and
; the standard colours stay (the fallback).
;@ up_load(HL=palette:ptr<const u8>) -> A=shown:u8
;@   clobbers F BC DE HL
;@   cost 1400..3300
; up_apply: the same from up_pal.
;@ up_apply() -> A=shown:u8
;@   clobbers F BC E HL
;@   cost 30..1900
; ---------------------------------------------------------------------
up_load:
        ld de,up_pal
        ld bc,64
        ldir
up_apply:
        xor a
        ld (up_dirty),a
        ld a,(up_have)
        or a
        ret z                   ; no ULAplus: the fallback
        ld hl,up_pal
        ld e,0
.w:     ld bc,$BF3B             ; 10
        out (c),e               ; 12
        ld b,$FF                ; 7
        ld a,(hl)               ; 7
        out (c),a               ; 12
        inc hl                  ; 6
        inc e                   ; 4
        bit 6,e                 ; 8
        jr z,.w                 ; 12  (78 T an entry)
        ld b,$BF
        out (c),e               ; $40: the mode
        ld b,$FF
        ld a,1
        out (c),a
        ld (up_on),a
        ret

; ---------------------------------------------------------------------
; up_off: the standard colours (the mode off); the palette is kept.
;@ up_off()
;@   clobbers AF BC
;@   cost 70
; ---------------------------------------------------------------------
up_off:
        xor a
        ld (up_on),a
        ld bc,$BF3B
        ld a,$40
        out (c),a
        ld b,$FF
        xor a
        out (c),a
        ret

; ---------------------------------------------------------------------
; up_save: HL = 64 bytes: the palette read back from the chip (A = 1),
; or up_pal without ULAplus (A = 0).
;@ up_save(HL=dst:ptr<u8>) -> A=chip:u8
;@   clobbers F BC DE HL
;@   cost 1400..4300
; ---------------------------------------------------------------------
up_save:
        ld a,(up_have)
        or a
        jr nz,.chip
        ex de,hl
        ld hl,up_pal
        ld bc,64
        ldir
        ret                     ; A = 0
.chip:  ld e,0
.r:     ld bc,$BF3B
        out (c),e
        ld b,$FF
        in a,(c)
        ld (hl),a
        inc hl
        inc e
        bit 6,e
        jr z,.r
        ld a,1
        ret

; ---------------------------------------------------------------------
; up_frame: the editor hook: if up_dirty, load up_pal (up_apply). Once a
; frame (main loop), A = 1 if it loaded.
;@ up_frame() -> A=loaded:u8
;@   clobbers F BC E HL
;@   cost 33..1950
;@   stack 2
; ---------------------------------------------------------------------
up_frame:
        ld a,(up_dirty)
        or a
        ret z
        call up_apply
        ld a,1
        ret
