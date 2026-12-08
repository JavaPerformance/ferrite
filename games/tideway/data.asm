; Tideway: the course. A segment (road_seg): len
; (slots of 4 m), curve, slope (the climb's change a slot: 8 slots of
; -1 then 8 of +1 go down 64 units, 8 m, and level out), the road's
; half width (units of 1/8 m), flags (ROAD_TUNNEL, ROAD_NOLINE), the
; object (1 a marker pole, 2 a post box: the island's delivery), its
; lateral place and the slots between them. Every climb is undone, so
; the lap closes: the islands at 0 (Holm's hill +36), the causeways
; down at -64 (Sule to Varde -81): the tide floods them first.
; After SULE the road forks (ROAD_JUMP records, road.asm): the high road
; over the ridge (+100, dry, 118 slots) or the low sands (-81, 105
; slots, the first to flood). Both branches open as twins (the other
; road's offset, flags bits 4-7, +-2 then +-4 a slot); the van takes the
; one it is nearer to (main.c, road_refork) until they are 16 m apart
; (offset 32, FS_COMMIT), then they part (+-7 a slot to 95, 47 m) and
; join again before VARDE.

POLE        equ 1
BOX         equ 2
OUT2        equ $20             ; the other road's offset: +2 a slot (to the right)
OUT4        equ $40
OUT7        equ $70
IN7         equ $90             ; -7
IN2         equ $E0             ; -2

course:
        ; NESS: the village road out of the harbour
        db 16,  0,  0, 44, 0, 0, 0, 0
        db 14,  4,  0, 44, 0, 0, 0, 0
        db 10,  0,  0, 44, 0, 0, 0, 0
        db 14, -4,  0, 44, 0, 0, 0, 0
        ; the causeway to HOLM: poles on the seaward edges
        db  8,  0, -1, 40, 0, POLE, 58, 4
        db  8,  0,  1, 40, 0, POLE, -58, 4
        db 30,  2,  0, 40, 0, POLE, 58, 4
        db 20, -2,  0, 40, 0, POLE, -58, 4
        db  8,  0,  1, 40, 0, POLE, 58, 4
        db  8,  0, -1, 40, 0, POLE, -58, 4
        ; HOLM: the post box, the hill and its tunnel, a hairpin
        db 12,  0,  0, 44, 0, BOX, -64, 12
        db  6,  0,  1, 44, 0, 0, 0, 0
        db  6,  0, -1, 44, 0, 0, 0, 0
        db 16,  0,  0, 40, ROAD_TUNNEL, 0, 0, 0
        db  6,  0, -1, 44, 0, 0, 0, 0
        db  6,  0,  1, 44, 0, 0, 0, 0
        db 12, -5,  0, 44, 0, 0, 0, 0
        ; the causeway to SULE
        db  8,  0, -1, 38, 0, POLE, -58, 4
        db  8,  0,  1, 38, 0, POLE, 58, 4
        db 24, -3,  0, 38, 0, POLE, -58, 4
        db 16,  3,  0, 38, 0, POLE, 58, 4
        db  8,  0,  1, 38, 0, POLE, -58, 4
        db  8,  0, -1, 38, 0, POLE, 58, 4
        ; SULE
        db 10,  0,  0, 44, 0, BOX, 64, 10
        db 12,  5,  0, 44, 0, 0, 0, 0
        db  8,  0,  0, 44, 0, 0, 0, 0
        db 12, -3,  0, 44, 0, 0, 0, 0
        ; the fork: the high road (on, the sands to its right) or the low
        ; sands (the jump's, the high road to their left)
        db  1,  0,  1,  0, ROAD_JUMP
        dw sands
        db 0
        db 12,  0,  0, 40, OUT2, 0, 0, 0        ; (the twins: offset 24,
        db  2,  0,  0, 40, OUT4, 0, 0, 0        ; then 32: committed)
        db  9,  2,  0, 40, OUT7, POLE, -58, 8   ; the sands fall away (95)
        db 10,  3,  1, 40, 0, POLE, -58, 8      ; up to the ridge
        db 10, -2, -1, 40, 0, POLE, 58, 8
        db 16, -4,  0, 40, 0, POLE, -58, 8      ; the ridge road, dry
        db 14,  4,  0, 40, 0, POLE, 58, 8
        db 10,  0, -1, 40, 0, POLE, -58, 8      ; and down
        db 10,  0,  1, 40, 0, POLE, 58, 8
        db  9,  0,  0, 40, IN7, 0, 0, 0         ; the sands come back
        db 16,  0,  0, 40, IN2, 0, 0, 0         ; and join
        db  1,  0,  0,  0, ROAD_JUMP
        dw joined
        db 0
sands:  ; the low sands to VARDE, the lowest causeway
        db 12,  0,  0, 40, IN2, 0, 0, 0
        db  2,  0,  0, 40, $C0, 0, 0, 0
        db  9,  0, -1, 36, IN7, POLE, 56, 4
        db  9,  0,  1, 36, 0, POLE, -56, 4
        db 20,  1,  0, 36, ROAD_NOLINE, POLE, 56, 4
        db 10, -1,  0, 36, ROAD_NOLINE, POLE, -56, 4
        db  9,  0,  1, 36, 0, POLE, 56, 4
        db  9,  0, -1, 36, 0, POLE, -56, 4
        db  9,  0,  0, 40, OUT7, 0, 0, 0
        db 16,  0,  0, 40, OUT2, 0, 0, 0
joined:
        ; VARDE
        db 10,  0,  0, 44, 0, BOX, -64, 10
        db 16, -4,  0, 44, 0, 0, 0, 0
        db 10,  4,  0, 44, 0, 0, 0, 0
        ; the causeway home to NESS
        db  8,  0, -1, 40, 0, POLE, 58, 4
        db  8,  0,  1, 40, 0, POLE, -58, 4
        db 30,  0,  0, 40, 0, POLE, 58, 4
        db  8,  0,  1, 40, 0, POLE, -58, 4
        db  8,  0, -1, 40, 0, POLE, 58, 4
        ; NESS again: the post box on the quay
        db 10,  0,  0, 44, 0, BOX, -64, 10
        db 0

isle_names:
        db "NESS ",0
        db "HOLM ",0
        db "SULE ",0
        db "VARDE",0
