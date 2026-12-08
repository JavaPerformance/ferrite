' alloc.bas: zxc's own alloc library, written from zxbc's public
' documentation of its alloc.bas and its observed behaviour: blocks of
' the heap BASIC's strings live in (its size: [compile] heap).
'
' allocate(n): the address of n bytes, 0 if no free block is that big.
' callocate(n): the same, the bytes zeroed. deallocate(addr) gives a
' block back (0 does nothing). reallocate(addr, n): the block grown or
' shrunk to n bytes, moved (its bytes kept) if it must grow and cannot
' in place; 0 if there is no room, and then (as zxbc's does) the block
' is given back: use the address no more. (zxbc's can still grow a block
' into free blocks next to it when no single free block is big enough;
' zxc's cannot.) reallocate(0, n) is allocate(n), reallocate(addr, 0)
' gives the block back and is 0. memavail(): the free bytes; maxavail(): the largest
' block allocate can give now. (The numbers are zxc's heap's: each block
' takes 2 bytes more, rounded up to an even size.)
#pragma once
#pragma push(case_insensitive)
#pragma case_insensitive = true

DECLARE FUNCTION zxcMalloc(n AS UInteger) AS UInteger CONTRACT "__zxc_malloc(HL=n:u16) -> HL=p:u16 clobbers AF BC DE"
DECLARE FUNCTION zxcCalloc(n AS UInteger, size AS UInteger) AS UInteger CONTRACT "__zxc_calloc(HL=n:u16, DE=size:u16) -> HL=p:u16 clobbers AF BC DE"
DECLARE FUNCTION zxcRealloc(addr AS UInteger, n AS UInteger) AS UInteger CONTRACT "__zxc_realloc(HL=addr:u16, DE=n:u16) -> HL=p:u16 clobbers AF BC DE"
DECLARE SUB zxcFree(addr AS UInteger) CONTRACT "__zxc_free(HL=addr:u16) clobbers AF BC DE HL"

' The free blocks' sizes less their headers: the sum (largest = 0) or
' the largest (1).
FUNCTION FASTCALL zxcHeapFree(largest AS UByte) AS UInteger
    ASM
        ld (.kind),a
        ld a,(__zxc_heap_ready)
        or a
        jr nz,.walk
        ld hl,__zxc_heap_end    ; not used yet: all of it is one block
        ld de,__zxc_heap
        or a
        sbc hl,de
        res 0,l
        dec hl
        dec hl
        jr .done
.walk:  ld hl,(__zxc_heap_head)
        ld de,0                 ; DE = the sum or the largest so far
.next:  ld a,h
        or l
        jr z,.end
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl                  ; HL = the link to the next free block
        dec bc
        dec bc                  ; BC = the block's bytes
        push hl
        ld h,d
        ld l,e
        ld a,(.kind)
        or a
        jr nz,.max
        add hl,bc
        jr .keep
.max:   or a
        sbc hl,bc
        add hl,bc               ; carry: BC is larger
        jr nc,.keep
        ld h,b
        ld l,c
.keep:  ex de,hl
        pop hl
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        jr .next
.end:   ex de,hl
        jr .done
.kind:  defb 0
.done:
    END ASM
END FUNCTION

FUNCTION memavail() AS UInteger
    RETURN zxcHeapFree(0)
END FUNCTION

FUNCTION maxavail() AS UInteger
    RETURN zxcHeapFree(1)
END FUNCTION

FUNCTION allocate(n AS UInteger) AS UInteger
    IF n > zxcHeapFree(1) THEN RETURN 0
    RETURN zxcMalloc(n)
END FUNCTION

FUNCTION callocate(n AS UInteger) AS UInteger
    IF n > zxcHeapFree(1) THEN RETURN 0
    RETURN zxcCalloc(n, 1)
END FUNCTION

SUB deallocate(addr AS UInteger)
    zxcFree(addr)
END SUB

FUNCTION reallocate(addr AS UInteger, n AS UInteger) AS UInteger
    DIM have AS UInteger
    IF addr = 0 THEN RETURN allocate(n)
    have = (PEEK(UInteger, addr - 2) bAND $FFFE) - 2
    IF n > have AND n > zxcHeapFree(1) THEN
        zxcFree(addr)
        RETURN 0
    END IF
    RETURN zxcRealloc(addr, n)
END FUNCTION

#pragma pop(case_insensitive)
