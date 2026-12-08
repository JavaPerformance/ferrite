; zxc runtime: the heap (C malloc/calloc/realloc/free, M2's BASIC strings).
;
; A fixed region __zxc_heap..__zxc_heap_end (placed by the driver: size
; from [compile] heap, default 4768 bytes) managed as an address-ordered
; first-fit free list with coalescing. Every block starts with a 2-byte
; header: its size in bytes, header included, always even and at least 4;
; bit 0 set = in use. A free block's next 2 bytes link to the next free
; block (0 = none), in address order, so neighbours merge on free.
;
;   used:  [size|1][payload ...]          malloc returns the payload
;   free:  [size  ][next free][...]
;
; The list head and an "initialised" flag are zeroed data (__zxc_heap_head,
; __zxc_heap_ready): the first malloc makes the whole region one free block.
;
; With [compile] checks (__ZXC_CHECKS = 1) misuse stops the program with a
; report (__zxc_report, code in __zxc_report_code): 1 = out of memory
; (malloc, calloc and realloc; without checks they return NULL), 2 = free
; or realloc of something that is not an allocated block (a double free,
; a pointer not from malloc, or one moved by realloc).
;
; NOT interrupt-safe: an interrupt routine must not allocate or free while
; the main program may be doing so (the free list is updated in several
; steps). Keep allocation out of ISRs and Kit hooks.

; ---------------------------------------------------------------------
; __zxc_malloc: HL = a block of at least HL bytes, or 0 (out of memory).
;@ __zxc_malloc(HL=n:u16) -> HL=p:ptr
;@   clobbers AF BC DE
;@   stack 4
;@   cost ~200 + 69 per block
; ---------------------------------------------------------------------
__zxc_malloc:
        ld a,(__zxc_heap_ready)
        or a
        jr nz,.ready
        push hl
        call __zxc_heap_init
        pop hl
.ready: ld bc,3                 ; block size = (n + 2 + 1) & ~1, at least 4
        add hl,bc
        jr c,__zxc_heap_oom
        ld a,l
        and $FE
        ld c,a
        ld b,h
        ld a,b
        or a
        jr nz,.sized
        ld a,c
        cp 4
        jr nc,.sized
        ld c,4
.sized: ld de,__zxc_heap_head   ; DE = the link to the block looked at
.walk:  ex de,hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        dec hl                  ; DE = block, HL = its link
        ld a,d
        or e
        jr z,__zxc_heap_oom     ; end of the list
        push hl
        ex de,hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        dec hl
        ex de,hl                ; HL = its size, DE = block
        or a
        sbc hl,bc
        jr nc,.fits
        pop hl
        inc de
        inc de                  ; the link in this block
        jr .walk
.fits:  ld a,h                  ; HL = what would be left
        or a
        jr nz,.split
        ld a,l
        cp 4
        jr nc,.split
        add hl,bc               ; too little to keep: take the whole block
        ld b,h
        ld c,l
        pop hl                  ; its link = the block's next
        push de
        inc de
        inc de
        ld a,(de)
        ld (hl),a
        inc de
        inc hl
        ld a,(de)
        ld (hl),a
        pop hl
        jr .mark
.split: pop af                  ; the free block keeps the front (shrinks),
        ex de,hl                ; the new block is its tail
        ld (hl),e
        inc hl
        ld (hl),d
        dec hl
        add hl,de
.mark:  ld a,c                  ; HL = block, BC = its size
        or 1
        ld (hl),a
        inc hl
        ld (hl),b
        inc hl
        ret

; Out of memory: NULL, or the report with checks.
__zxc_heap_oom:
    IF __ZXC_CHECKS
        ld a,1
        jp __zxc_report
    ELSE
        ld hl,0
        ret
    ENDIF

; The whole region as one free block.
__zxc_heap_init:
        ld hl,__zxc_heap
        ld (__zxc_heap_head),hl
        ld de,(__zxc_heap_end-__zxc_heap)&$FFFE
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        xor a
        ld (hl),a
        inc hl
        ld (hl),a
        inc a
        ld (__zxc_heap_ready),a
        ret

; ---------------------------------------------------------------------
; __zxc_free: give back the block at HL (from malloc; 0 is ignored).
;@ __zxc_free(HL=p:ptr)
;@   clobbers AF BC DE HL
;@   stack 6
;@   cost ~180 + 59 per block
; ---------------------------------------------------------------------
__zxc_free:
        ld a,h
        or l
        ret z
        dec hl
        dec hl                  ; HL = the block
    IF __ZXC_CHECKS
        call __zxc_heap_used
    ENDIF
        res 0,(hl)
        ex de,hl                ; DE = block
        ld hl,__zxc_heap_head
.walk:  ld c,(hl)               ; find the link L whose block N is the
        inc hl                  ; first free block after this one
        ld b,(hl)
        dec hl
        ld a,b
        or c
        jr z,.place
        ld a,c
        sub e
        ld a,b
        sbc a,d
        jr nc,.place
        ld h,b
        ld l,c
        inc hl
        inc hl
        jr .walk
.place:                         ; HL = L, BC = N, DE = block
    IF __ZXC_CHECKS
        call __zxc_heap_inside
    ENDIF
        ld (hl),e
        inc hl
        ld (hl),d               ; L -> block
        dec hl
        ex de,hl
        inc hl
        inc hl
        ld (hl),c
        inc hl
        ld (hl),b               ; block -> N
        dec hl
        dec hl
        dec hl
        push de
        call __zxc_heap_merge   ; the block absorbs N if adjacent
        pop hl
        ld de,__zxc_heap_head
        or a
        sbc hl,de
        ret z                   ; L is the head: no block before
        add hl,de
        dec hl
        dec hl                  ; the previous free block absorbs this one
        ; fall through

; If the free block HL ends where its next free block starts, absorb it.
; Keeps HL; clobbers AF BC DE.
__zxc_heap_merge:
        push hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld c,(hl)
        inc hl
        ld b,(hl)               ; DE = size, BC = next
        pop hl
        ld a,b
        or c
        ret z
        push hl
        add hl,de
        or a
        sbc hl,bc
        pop hl
        ret nz
        push hl
        ld h,b
        ld l,c
        ld a,(hl)
        add a,e
        ld e,a
        inc hl
        ld a,(hl)
        adc a,d
        ld d,a                  ; DE = both sizes
        inc hl
        ld c,(hl)
        inc hl
        ld b,(hl)               ; BC = next's next
        pop hl
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld (hl),c
        inc hl
        ld (hl),b
        dec hl
        dec hl
        dec hl
        ret

; ---------------------------------------------------------------------
; __zxc_realloc: resize the block HL to DE bytes: HL = the block (moved
; if it had to grow; the contents kept), or 0 when out of memory (the old
; block stays). realloc(0, n) = malloc(n); realloc(p, 0) frees p, gives 0.
;@ __zxc_realloc(HL=p:ptr, DE=n:u16) -> HL=q:ptr
;@   clobbers AF BC DE
;@   stack 10
;@   cost ~500 + 21 per byte
; ---------------------------------------------------------------------
__zxc_realloc:
        ld a,h
        or l
        jr nz,.have
        ex de,hl
        jp __zxc_malloc
.have:  ld a,d
        or e
        jr nz,.size
        call __zxc_free
        ld hl,0
        ret
.size:
    IF __ZXC_CHECKS
        push de
        dec hl
        dec hl
        call __zxc_heap_used
        inc hl
        inc hl
        pop de
    ENDIF
        push hl
        dec hl
        ld a,(hl)
        dec hl
        ld l,(hl)
        ld h,a
        res 0,l
        dec hl
        dec hl                  ; HL = what the block holds
        or a
        sbc hl,de
        jr c,.move
        pop hl                  ; it fits: same block
        ret
.move:  add hl,de
        push hl                 ; bytes to keep
        ex de,hl
        call __zxc_malloc
        ld a,h
        or l
        jr nz,.copy
        pop bc
        pop bc
        ret
.copy:  pop bc
        pop de
        push hl
        push de
        ex de,hl
        ldir
        pop hl
        call __zxc_free
        pop hl
        ret

; ---------------------------------------------------------------------
; __zxc_calloc: HL x DE bytes, zeroed (0 if the product overflows or
; there is no room).
;@ __zxc_calloc(HL=n:u16, DE=size:u16) -> HL=p:ptr
;@   clobbers AF BC DE
;@   stack 8
;@   cost ~600 + 21 per byte
; ---------------------------------------------------------------------
__zxc_calloc:
        ld b,h
        ld c,l
        ld hl,0
        ld a,16
.mul:   add hl,hl
        jr c,.oom
        sla e
        rl d
        jr nc,.next
        add hl,bc
        jr c,.oom
.next:  dec a
        jr nz,.mul
        push hl
        call __zxc_malloc
        pop bc
        ld a,h
        or l
        ret z
        ld a,b
        or c
        ret z
        push hl
        ld d,h
        ld e,l
        ld (hl),0
        dec bc
        ld a,b
        or c
        jr z,.done
        inc de
        ldir
.done:  pop hl
        ret
.oom:   jp __zxc_heap_oom

    IF __ZXC_CHECKS
; Checked mode: HL (a block) must be an allocated block of the heap.
; Keeps HL; clobbers AF DE.
__zxc_heap_used:
        ld a,(__zxc_heap_ready)
        or a
        jr z,.bad
        ld de,__zxc_heap
        push hl
        or a
        sbc hl,de
        pop hl
        jr c,.bad
        ld de,__zxc_heap_end
        push hl
        or a
        sbc hl,de
        pop hl
        jr nc,.bad
        bit 0,(hl)
        ret nz
.bad:   ld a,2
        jp __zxc_report

; Checked mode, in free: the block (DE) must not be the free block N (BC)
; nor inside the free block before the link HL. Keeps BC DE HL.
__zxc_heap_inside:
        ld a,c
        cp e
        jr nz,.notn
        ld a,b
        cp d
        jr z,__zxc_heap_used.bad
.notn:  push hl
        push bc
        ld bc,__zxc_heap_head
        or a
        sbc hl,bc
        jr z,.ok                ; no block before
        add hl,bc
        dec hl
        dec hl                  ; the previous free block
        ld c,(hl)
        inc hl
        ld b,(hl)
        dec hl
        add hl,bc               ; its end
        or a
        sbc hl,de
        jr z,.ok
        jr nc,__zxc_heap_used.bad   ; ends after the block starts
.ok:    pop bc
        pop hl
        ret
    ENDIF
