; =====================================================================
; Ferrite Game Kit 2 - banks (bk_): data and code in the 128K's other
; RAM banks, paged in at $C000 for a moment: copy, decompress (ZX0) and
; call. On a 48K the same calls work with everything in main RAM (the
; bank number is only stored). The bank that was paged is put back.
;
;       ld a,3                  ; bank 3
;       ld hl,$C000             ; the packed room there
;       ld de,ROOM              ; unpacked below $C000
;       call bk_unzx0
;
; Paging goes through page_c000 (core.asm): no DI, the screen bit kept.
; Sources must be at $C000-$FFFF in the bank, destinations below $C000
; (or in the bank itself).
; Resources by number (K4): bankres.asm (bk_table, bk_load).
;
;@ module bank uses core
; =====================================================================

; ---------------------------------------------------------------------
; bk_dzx0: ZX0 (version 2, forward) decompressor: HL = packed data,
; DE = destination; returns HL after the packed data, DE after the
; output. The same instructions as zx-pack's loader routine (dzx0,
; Ferrite's own code from the format description; tests/bank.rs checks
; the bytes match): T-states as zx_pack::routines::dzx0_tstates, about
; 75 per output byte. It keeps the last offset in its own code (runs
; from RAM). Below, zx-pack's comments as they are:
;
;   In:   HL = compressed data, DE = destination.
;   Out:  HL = byte after the compressed data, DE = byte after the output.
;   Uses: AF, BC (no IX/IY, no shadow registers, 2 stack levels).
;
; The last offset is kept negated in the operand of the LD HL,nn at
; .off (self-modifying), so a copy costs PUSH/LD/ADD/LDIR/POP and the
; routine must run from RAM. A holds the bit buffer: bits are shifted out
; at the top and a sentinel 1 marks its end (A = 0 after a shift: load
; the next byte). Block flags and the first Elias gamma flag are read
; inline; longer Elias codes go through .flag/.more.
;@ bk_dzx0(HL=src:ptr, DE=dst:ptr) -> HL=src_end:ptr, DE=dst_end:ptr
;@   clobbers AF BC
;@   cost 600..800 + 21..150 per byte
;@   stack 2
; ---------------------------------------------------------------------
bk_dzx0:
        ld bc,$FFFF             ; last offset = 1
        ld (.off+1),bc
        ld a,$80                ; empty bit buffer
.lit:   ld bc,1                 ; literal length
        add a,a
        jr nz,.l1
        ld a,(hl)
        inc hl
        rla
.l1:    call nc,.more           ; flag 0: more Elias bits follow
        ldir                    ; copy the literals
        add a,a                 ; after a literal: 0 = last offset, 1 = new
        jr nz,.l2
        ld a,(hl)
        inc hl
        rla
.l2:    jr c,.new
        ld bc,1                 ; length of the copy
        add a,a
        jr nz,.l3
        ld a,(hl)
        inc hl
        rla
.l3:    call nc,.more
.copy:  push hl
.off:   ld hl,$FFFF             ; minus the last offset (patched)
        add hl,de
        ldir
        pop hl
        add a,a                 ; after a copy: 0 = literal, 1 = new offset
        jr nz,.l4
        ld a,(hl)
        inc hl
        rla
.l4:    jr nc,.lit
.new:   ld c,$FE                ; Elias(MSB+1), data bits stored inverted:
        call .flag              ; C = ~(MSB+1)
        inc c                   ; C = -(MSB+1), 0 for the end marker (256)
        ret z
        ld b,c
        ld c,(hl)               ; 7 offset bits (inverted) + first length bit
        inc hl
        rr b                    ; carry is 1 (the Elias stop bit)
        rr c                    ; BC = -offset, carry = first length flag
        ld (.off+1),bc
        ld bc,1                 ; length - 1
        call nc,.more
        inc bc
        jr .copy
.flag:  add a,a                 ; Elias gamma flag: 1 = stop
        jr nz,.f1
        ld a,(hl)
        inc hl
        rla
.f1:    ret c
.more:  add a,a                 ; data bit
        jr nz,.m1
        ld a,(hl)
        inc hl
        rla
.m1:    rl c
        rl b
        jr .flag

; ---------------------------------------------------------------------
; bk_unzx0: decompress from bank A: HL = packed data (in the bank, at
; $C000-$FFFF), DE = destination (below $C000).
;@ bk_unzx0(A=bank:u8, HL=src:ptr, DE=dst:ptr) -> HL=src_end:ptr, DE=dst_end:ptr
;@   clobbers AF BC
;@   cost 600..1300 + 21..150 per byte
;@   stack 6
; ---------------------------------------------------------------------
bk_unzx0:
        ld c,a
        ld a,(bank_port)
        push af                 ; the bank paged now
        ld a,c
        call page_c000
        call bk_dzx0
        pop af
        jp page_c000

; bk_copy: copy BC bytes from HL to DE with bank A paged at $C000 (one
; side in the bank, the other below $C000).
;@ bk_copy(A=bank:u8, HL=src:ptr, DE=dst:ptr, BC=length:u16)
;@   clobbers AF BC DE HL
;@   cost 216..456 + 21 per byte
;@   stack 6
;@   requires length > 0
bk_copy:
        push af                 ; the bank
        ld a,(bank_port)
        ex (sp),hl              ; HL = the bank and F, the source kept
        ld l,h
        ld h,a                  ; H = the bank paged now, L = the new one
        ld a,l
        ex (sp),hl
        call page_c000
        ldir
        pop af                  ; the bank that was paged
        jp page_c000

; bk_call: call the routine at HL with bank A paged at $C000 (cold code
; kept in a bank), then page back the bank that was there. The routine
; gets BC, DE, IX, IY as they are and returns BC, DE, HL, IX, IY; A and
; HL going in, and AF coming back, are not passed. Nested calls work
; (a banked routine may bk_call another bank). It adds 222 T to the
; routine on a 48K, 462 T on a 128K (flat memory).
;@ bk_call(A=bank:u8, HL=routine:fn<banked>)
;@   clobbers all
;@   stack 6+
;@ patch bk_call.go -> banked
; The routine's shape (anything; it runs with its bank at $C000):
;@ callback banked()
;@   clobbers all
bk_call:
        ld (.go+1),hl
        ld l,a
        ld a,(bank_port)
        push af                 ; the bank paged now
        ld a,l
        call page_c000
.go:    call 0                  ; (the routine, patched)
        pop af
        jp page_c000
