;
; Ferrite Game Kit - bankres: resources by number (K4).
;
; zx-pack's resource table (zx_pack::banks, label BK_RES: 6 bytes a
; resource: the bank or $FF for main RAM, the address, the stored length,
; flags, bit 0 ZX0) is given to bk_table once; bk_load copies a resource,
; or unpacks it (ZX0), from its bank or from main RAM, to where it is
; wanted. map.asm loads its rooms this way. bank.asm's routines do the
; paging and the unpacking (bk_copy, bk_unzx0, bk_dzx0).
;
;@ module bankres uses core bank
; =====================================================================

; bk_table: HL = the resource table (BK_RES in the asm zx_pack::banks
; makes): bk_load finds resources there. 6 bytes a resource: the bank
; ($FF: main RAM), the address, the stored length, flags (bit 0: ZX0).
;@ bk_table(HL=table:ptr)
;@   cost 26
bk_table:
        ld (bk_load.tab+1),hl
        ret

; bk_load: A = resource number, DE = destination (below $C000): copy it
; there, or unpack it (ZX0), from its bank or from main RAM; DE comes
; back after it. Carry: the resource is in a bank and this is a 48K (the
; tape's bank blocks were not loaded): nothing done.
; Cost: 260-700 T + 21 T a byte copied, or bk_dzx0's 21-150 T a byte.
;@ bk_load(A=res:u8, DE=dst:ptr) -> NC=loaded:bool
;@   clobbers AF BC DE HL
;@   cost 150..800 + 21..150 per byte
;@   stack 8
;@   requires bk_table called
bk_load:
        ld l,a
        ld h,0
        ld b,h
        ld c,l
        add hl,hl
        add hl,bc
        add hl,hl               ; 6 bytes an entry
.tab:   ld bc,0                 ; (bk_table)
        add hl,bc
        ld a,(hl)               ; the bank
        inc hl
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
        push bc                 ; the source
        ld c,(hl)
        inc hl
        ld b,(hl)               ; the stored length
        inc hl
        bit 0,(hl)              ; ZX0?
        pop hl
        jr nz,.zx0
        ld (.bk+1),a
        ld a,b
        or c
        ret z                   ; empty (NC)
.bk:    ld a,0
        cp $FF
        jr z,.ram
        ld a,(machine)
        or a
        scf
        ret z                   ; in a bank, on a 48K
        ld a,(.bk+1)
        call bk_copy
        or a
        ret
.ram:   ldir
        ret
.zx0:   cp $FF
        jr z,.zram
        ld c,a
        ld a,(machine)
        or a
        scf
        ret z
        ld a,c
        call bk_unzx0
        or a
        ret
.zram:  call bk_dzx0
        or a
        ret
