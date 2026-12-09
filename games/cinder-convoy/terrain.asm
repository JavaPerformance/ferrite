; Cinder Convoy. The elevated railway service road, drawn 2 scanlines at a time.
; X 24..231 is the carriageway. Only bitmap lines 0..159 and their colour cells
; belong to this renderer. Actors must be erased before the road advances.
;
; Paint the original deck once, then compile the differences between
; neighbouring pairs of lines. Scrolling writes only the bytes whose value
; changes, including the last pair crossing the top of the playfield.

;@ terrain_init()
;@   clobbers AF BC DE HL
terrain_init:
        push ix
        xor a
        ld (terrain_phase),a
        ld de,$5800
        ld a,20
.attr:  ld hl,terrain_colours
        ld bc,32
        ldir
        dec a
        jr nz,.attr

        xor a
.road:  push af
        ld l,a
        ld h,terrain_pair_lo/256
        ld e,(hl)
        inc h
        ld d,(hl)
        push de
        ld hl,terrain_cross_section
        ld bc,32
        ldir
        pop de
        inc d
        ld hl,terrain_cross_section
        ld bc,32
        ldir
        pop af
        inc a
        cp 80
        jr nz,.road

        ld ix,terrain_marks
.mark:  ld a,(ix+0)
        cp 255
        jr z,.joints
        ld b,(ix+1)
        ld c,(ix+2)
        ld e,(ix+3)
        ld d,(ix+4)
.body:  push af
        call terrain_xor_pair
        pop af
        inc a
        djnz .body
        ld de,5
        add ix,de
        jr .mark
.joints:
        ld ix,terrain_joints
.joint: ld a,(ix+0)
        cp 255
        jr z,.bake
        ld l,a
        ld h,terrain_pair_lo/256
        ld a,(hl)
        inc h
        ld h,(hl)
        or (ix+1)
        ld l,a
        ld b,(ix+2)
        ld c,(ix+3)
.beam:  ld a,(hl)
        xor c
        ld (hl),a
        inc h
        ld (hl),a
        dec h
        inc l
        djnz .beam
        ld de,4
        add ix,de
        jr .joint
.bake:  call terrain_bake
        pop ix
        ret

; Compile a count and (byte column, new value) pairs for every two
; scanlines. Read the previous pair as the value arriving on the next step.
; Both scanlines in a painted pair are identical.
terrain_bake:
        ld ix,terrain_changes
        xor a
.row:   push af
        ld l,a
        ld h,terrain_pair_lo/256
        ld e,(hl)
        inc h
        ld d,(hl)
        add a,79
        ld l,a
        ld h,terrain_pair_lo/256
        ld a,(hl)
        inc h
        ld h,(hl)
        ld l,a
        push ix
        inc ix
        ld b,32
        ld c,0
.scan:  ld a,(de)
        cp (hl)
        jr z,.same
        ld a,l
        and 31
        ld (ix+0),a
        ld a,(hl)
        ld (ix+1),a
        inc ix
        inc ix
        inc c
.same:  inc e
        inc l
        djnz .scan
        pop hl
        ld (hl),c
        pop af
        inc a
        cp 80
        jr nz,.row
        ret

;@ terrain_step()
;@   clobbers AF BC DE HL
terrain_step:
        push ix
        ld a,(terrain_phase)
        ld ixh,a
        ld ixl,80
        ld de,terrain_changes
.row:   ld a,(de)
        inc de
        or a
        jr z,.next
        ld b,a
        ld a,ixh
        ld l,a
        ld h,terrain_pair_lo/256
        ld c,(hl)
        inc h
        ld h,(hl)
.byte:  ld a,(de)
        inc de
        or c
        ld l,a
        ld a,(de)
        inc de
        ld (hl),a
        inc h
        ld (hl),a
        dec h
        djnz .byte
.next:  inc ixh
        dec ixl
        jr nz,.row
        ld a,(terrain_phase)
        inc a
        cp 80
        jr c,.store
        xor a
.store: ld (terrain_phase),a
        pop ix
        ret

; A = pair of scanlines in the doubled address table, C = left byte column,
; E and D = left and right stencil bits. BC and DE survive both sides.
terrain_xor_pair:
        ld l,a
        ld h,terrain_pair_lo/256
        ld a,(hl)
        inc h
        ld h,(hl)
        or c
        ld l,a
        ld a,e
        xor (hl)
        ld (hl),a
        inc h
        ld a,e
        xor (hl)
        ld (hl),a
        ld a,l
        xor 31
        ld l,a
        ld a,d
        xor (hl)
        ld (hl),a
        dec h
        ld a,d
        xor (hl)
        ld (hl),a
        ret

terrain_phase:   db 0

; Blue outer rail, cyan cable trunk and amber marker rail. Fixed attribute
; columns let the actors restore their underlying colours from a snapshot.
terrain_colours:
        db $41,$05,$46,$05,$05,$05,$05
        rept 18
        db $0d
        endr
        db $05,$05,$05,$05,$46,$05,$41

terrain_cross_section:
        db $49,$42,$18,$84,$00,$00,$42
        rept 18
        db 0
        endr
        db $42,$00,$00,$21,$18,$42,$92

; Start and height are in 2-pixel units, followed by a byte column counted
; inwards from the rail, then the stencils for that column and its opposite.
; Each 160-pixel revolution has a different sequence along the two verges.
terrain_marks:
        ; Cast flanges above and below the pairs of armoured cable boxes.
        db  0,2,0,$b6,$6d
        db  0,2,1,$bd,$bd
        db  2,8,0,$24,$24
        db  2,8,1,$18,$18
        db  3,1,1,$a5,$81
        db  6,1,1,$a5,$81
        db  9,1,1,$a5,$81
        db 10,2,0,$b6,$6d
        db 10,2,1,$bd,$bd
        db 14,1,0,$36,$6c
        db 18,2,1,$18,$18
        db 23,1,0,$36,$6c
        db 30,2,0,$b6,$6d
        db 30,2,1,$bd,$bd
        db 32,9,0,$24,$24
        db 32,9,1,$18,$18
        db 33,1,1,$81,$a5
        db 36,1,1,$81,$a5
        db 39,1,1,$81,$a5
        db 41,2,0,$b6,$6d
        db 41,2,1,$bd,$bd
        db 51,1,0,$36,$6c
        db 56,2,1,$18,$18
        db 64,1,0,$36,$6c
        db 72,2,1,$18,$18
        ; Diagonal caution stripes and the guide lights by each flange.
        db  2,1,2,$fc,$3f
        db  3,1,2,$7e,$7e
        db  4,1,2,$3f,$fc
        db  7,1,2,$fc,$3f
        db  8,1,2,$7e,$7e
        db  9,1,2,$3f,$fc
        db 15,8,2,$40,$02
        db 33,1,2,$fc,$3f
        db 34,1,2,$7e,$7e
        db 35,1,2,$3f,$fc
        db 38,1,2,$fc,$3f
        db 39,1,2,$7e,$7e
        db 40,1,2,$3f,$fc
        db 49,7,2,$40,$02
        db 66,7,2,$40,$02
        ; Reflectors, intermittent wheel guides and two offset drain covers.
        db  4,3,3,$1c,$38
        db 25,3,3,$1c,$38
        db 45,3,3,$1c,$38
        db 65,3,3,$1c,$38
        db 13,5,7,$20,$00
        db 34,4,7,$00,$04
        db 54,5,7,$20,$00
        db 74,4,7,$00,$04
        db 18,1,5,$7e,$00
        db 19,3,5,$4a,$00
        db 22,1,5,$7e,$00
        db 60,1,5,$00,$7e
        db 61,3,5,$00,$52
        db 64,1,5,$00,$7e
        ; Small paired road studs and a surveyor's datum in the central lane.
        db  5,1,11,$18,$18
        db 28,1,13,$08,$00
        db 43,1,10,$00,$08
        db 58,1,11,$18,$18
        db 69,1,15,$07,$00
        db 70,1,15,$04,$00
        ; Offset longitudinal joints divide the welded plates. Some plates
        ; extend across the centre line and some meet the roadside drains.
        db  0,16,10,$08,$00
        db 16,23,13,$10,$00
        db 39,23, 9,$04,$00
        db 62,18,12,$08,$00
        db  0,27,11,$00,$10
        db 27,22, 8,$00,$20
        db 49,23,13,$00,$20
        db 72, 8,11,$00,$10
        ; A staggered maintenance hatch and the opposite track's cable access.
        db 23, 8, 9,$40,$00
        db 23, 8,11,$04,$00
        db 24, 1, 9,$0c,$00
        db 29, 1,11,$30,$00
        db 25, 1,10,$7c,$00
        db 27, 1,10,$7c,$00
        db 50, 9, 8,$00,$02
        db 50, 9,10,$00,$40
        db 52, 1, 9,$00,$3e
        db 54, 1, 9,$00,$3e
        db 56, 1, 9,$00,$3e
        ; Rail-side service bays with grilles, hinges and corner lugs.
        db  7,12, 4,$40,$00
        db  7,12, 5,$04,$00
        db  9, 1, 4,$1f,$00
        db 11, 1, 5,$f0,$00
        db 13, 1, 4,$1f,$00
        db 15, 1, 5,$f0,$00
        db 17, 1, 4,$1f,$00
        db 35,13, 4,$00,$02
        db 35,13, 5,$00,$20
        db 37, 1, 4,$00,$f8
        db 39, 1, 5,$00,$0f
        db 41, 1, 4,$00,$f8
        db 43, 1, 5,$00,$0f
        db 45, 1, 4,$00,$f8
        ; Offset locating pins in the wide joints.
        db  1,1, 8,$60,$00
        db  2,1,15,$00,$06
        db 17,1,12,$18,$00
        db 28,1,12,$00,$18
        db 40,1, 8,$60,$00
        db 50,1,12,$00,$18
        db 63,1,11,$18,$00
        db 73,1, 8,$00,$06
terrain_marks_end:
        db 255

; A joint is a single two-pixel strip. Pair, first column, byte count,
; stencil. Dotted, interrupted welds let the traffic and shots read clearly.
terrain_joints:
        db  0, 7, 9,$dd
        db  1,16, 7,$ee
        db 16, 7, 7,$ee
        db 27,15,10,$dd
        db 39, 7,10,$dd
        db 49,16, 9,$ee
        db 62, 7, 6,$ee
        db 72,14,11,$dd
        ; Hatch lips are solid, distinguishing them from welded plate edges.
        db 23, 9, 3,$7e
        db 31, 9, 3,$7e
        db 50,21, 3,$7e
        db 59,21, 3,$7e
        db  7, 4, 2,$7e
        db 19, 4, 2,$7e
        db 35,26, 2,$7e
        db 48,26, 2,$7e
terrain_joints_end:
        db 255

; Two copies make the top wrap free in the drawing routine. The high bytes
; sit exactly one page above the low bytes for the same pair index.
        align 256
terrain_pair_lo:
        rept 2
        rept 2
        db 0,0,0,0,32,32,32,32,64,64,64,64,96,96,96,96
        db 128,128,128,128,160,160,160,160,192,192,192,192,224,224,224,224
        endr
        db 0,0,0,0,32,32,32,32,64,64,64,64,96,96,96,96
        endr
        align 256
terrain_pair_hi:
        rept 2
        rept 8
        db $40,$42,$44,$46
        endr

        rept 8
        db $48,$4a,$4c,$4e
        endr
        rept 4
        db $50,$52,$54,$56
        endr
        endr

; One count byte per pair, at most two changed columns at each end of a
; paired stencil, or eleven at each end of a joint. Each change occupies
; two bytes. This bound also holds if the current artwork is rearranged.
terrain_changes:
        defs 80+8*((terrain_marks_end-terrain_marks)/5)+44*((terrain_joints_end-terrain_joints)/4)
