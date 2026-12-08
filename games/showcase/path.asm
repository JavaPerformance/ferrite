; =====================================================================
; Glimmerwood: path-finding for the autopilot (attract mode).
;
; A breadth-first search over Pip's positions on the 8-pixel grid: node
; (cx, cy) is his sprite at (cx * 8, cy * 8), free when none of the 2x2
; cells under his hitbox is solid (exactly the game's collision test at
; those positions; every passage he fits through is two cells wide, so
; the grid misses none). The search starts at every lantern the
; autopilot wants (the nodes from which Pip touches it) and spreads
; outwards; PF_DIST then holds each node's distance + 1 ($FF blocked,
; 0 not reached), and from anywhere Pip follows the distances down to
; the nearest wanted lantern: round hedges and through the mazes.
;
; The blocked nodes are worked out once per garden (pf_map, in
; level_start). The search runs in the frame's idle time: the kit's idle
; hook (called while frame_sync waits for the interrupt) first works out
; which way Pip should press this frame (pf_steer: as soon as the search
; has reached his node, its distances there are final), then searches
; on, a node at a time (about 300 T), until the interrupt has come; so
; the game loop pays nothing, and the next frame starts at most a node
; late. On the 48K it gives way to beeper effects, which need that time.
; Deterministic: the same game, frame for frame, finds the same paths.
; =====================================================================
PF_DIST  equ $5B00          ; 21 rows (cy 2-22) x 32 nodes (RAM free at run time)
PF_SIZE  equ 21*32
PF_Q     equ $F700          ; queue: 128 node addresses (after the sprites:
        assert sprites_end <= PF_Q ; only used in idle time, when bank 0 is paged)
pf_on    equ GVARS+128      ; 1 = the autopilot is playing
pf_state equ GVARS+129      ; 0 idle, 1 clearing, 2 seeding, 3 searching
pf_want  equ GVARS+130      ; lanterns wanted (bits 0-5; bit 7: to recharge), 0 none
pf_job   equ GVARS+131      ; the set being searched for
pf_have  equ GVARS+132      ; the set PF_DIST is complete for ($FF none)
pf_qh    equ GVARS+133      ; queue head and tail (byte offsets in PF_Q)
pf_qt    equ GVARS+134
pf_cur   equ GVARS+137      ; word: clearing pointer
pf_sl    equ GVARS+139      ; seeding: lantern, dx, dy
pf_sx    equ GVARS+140
pf_sy    equ GVARS+141
pf_steer equ GVARS+142      ; input bits towards the goal; $FE there; $FF unknown
pf_sfr   equ GVARS+143      ; frame pf_steer was worked out for
pf_fr    equ GVARS+144
pf_orig  equ GVARS+145      ; word: the kit's idle routine
pf_pd    equ GVARS+147      ; Pip's node's distance + 1 (valid while pf_steer < $FF)

; pf_init: hook the idle time (once, after snd_init).
pf_init:
        ld hl,(idle_hook+1)
        ld (pf_orig),hl
        ld hl,pf_idle
        ld (idle_hook+1),hl
; pf_reset: the end of a game (or a new garden): nothing wanted.
pf_reset:
        xor a
        ld (pf_on),a
        ld (pf_state),a
        ld (pf_want),a
        dec a
        ld (pf_have),a
        ld (pf_steer),a
        ret

; pf_map: a new garden (its tile map built): forget everything, and mark
; the blocked nodes ($FF; the others 0). About 160 kT.
pf_map:
        call pf_reset
        ld hl,PF_DIST
        ld bc,PF_SIZE
.n:     push bc
        call pf_blocked
        ld a,0
        jr z,.f
        dec a
.f:     ld (hl),a
        inc hl
        pop bc
        dec bc
        ld a,b
        or c
        jr nz,.n
        ret

; pf_blocked: NZ if node HL (in PF_DIST) is blocked: one of its four
; cells (TILEMAP + 64 + the same offset, +1, +32, +33) is solid.
; Keeps HL. Clobbers AF, BC, DE.
pf_blocked:
        push hl
        ld bc,TILEMAP+64-PF_DIST
        add hl,bc
        ld b,glyph_flags/256
        ld c,(hl)
        ld a,(bc)
        inc hl
        ld c,(hl)
        ld e,a
        ld a,(bc)
        or e
        ld de,32
        add hl,de
        ld e,a
        ld c,(hl)
        ld a,(bc)
        or e
        dec hl
        ld e,a
        ld c,(hl)
        ld a,(bc)
        or e
        pop hl
        and 1
        ret

; ---------------------------------------------------------------------
; Idle time (everything from pf_idle to pf_end: the frame budget test
; counts it as waiting, like the beeper's idle loop).
; ---------------------------------------------------------------------
pf_idle:
        ld a,(pf_on)
        or a
        jr z,.orig
        ld a,(machine)
        or a
        jr nz,.go
        ld a,(snd_period)       ; 48K: a beeper effect needs the time
        or a
        jr nz,.orig
.go:    push bc
        push iy
        ld a,(frames)
        ld (pf_fr),a
.step:  call pf_step            ; C: nothing left to do
        jr c,.done
        ld a,(pf_fr)
        ld hl,frames
        cp (hl)
        jr z,.step
        pop iy
        pop bc
        ret
.done:  pop iy
        pop bc
.orig:  ld hl,(pf_orig)
        jp (hl)

; pf_step: some work: until the interrupt, or a piece. C if there was
; nothing to do.
pf_step:
        ld a,(pf_want)
        ld b,a
        ld a,(pf_state)
        or a
        jr nz,.busy
        ld a,(pf_have)
        cp b
        jr nz,.start
        or a
        scf
        ret z                   ; nothing wanted
        jp pf_steer_calc        ; the field is complete: steering only
.busy:  ld a,(pf_job)
        cp b
        jr z,.run
.start: ld a,$FF                ; (re)start for the set wanted
        ld (pf_steer),a
        ld a,b
        ld (pf_job),a
        or a
        jr nz,.new
        ld (pf_have),a          ; nothing wanted: nothing to find
        jr .state
.new:   ld a,$FF
        ld (pf_have),a
        ld hl,PF_DIST
        ld (pf_cur),hl
        ld a,1
.state: ld (pf_state),a
        or a                    ; NC
        ret
.run:   ld a,(pf_state)
        dec a
        jr z,.clear
        dec a
        jr z,.seed
        ; 3: searching; this frame's steering first (once Pip's node is
        ; reached its distance and its neighbours' are final)
        call pf_steer_calc
        ret nc
        jp pf_search
        ; 1: distances back to 0 (blocked nodes stay $FF), 16 at a time
        ; until the interrupt
.clear: ld hl,(pf_cur)
.c0:    ld b,16
.c:     ld a,(hl)
        inc a
        jr z,.c1
        ld (hl),0
.c1:    inc hl
        djnz .c
        ld a,h
        cp (PF_DIST+PF_SIZE)/256
        jr c,.more
        ld a,l
        cp (PF_DIST+PF_SIZE)&255
        jr nc,.cleared
.more:  ld a,(pf_fr)
        ld b,a
        ld a,(frames)
        cp b
        jr z,.c0
        ld (pf_cur),hl
        or a                    ; (NC: more to do)
        ret
.cleared:
        xor a
        ld (pf_sl),a
        ld (pf_qh),a
        ld (pf_qt),a
        ld a,-2
        ld (pf_sx),a
        ld (pf_sy),a
        ld a,2
        ld (pf_state),a
        or a
        ret
        ; 2: the nodes around each wanted lantern get 1, a node a piece
.seed:  ld a,(g_nlant)
        ld c,a
        ld a,(pf_sl)
        cp c
        jr nc,.seeded
        ld b,a
        inc b
        ld a,(pf_job)
.bit:   rrca                    ; bit (lantern) into the carry
        djnz .bit
        jr nc,.nextl
        ld a,(pf_sl)
        call lant_iy
        ld a,(iy+L_ROW)
        ld hl,pf_sy
        add a,(hl)
        cp 3
        jr c,.nexts
        cp 22
        jr nc,.nexts
        sub 2
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl               ; (cy - 2) * 32
        ld a,(iy+L_COL)
        ld de,pf_sx
        ex de,hl
        add a,(hl)
        ex de,hl
        cp 1
        jr c,.nexts
        cp 30
        jr nc,.nexts
        ld e,a
        ld d,PF_DIST/256
        add hl,de
        ld a,(hl)
        or a
        jr nz,.nexts            ; blocked, or already in
        ld b,1
        call pf_visit
.nexts: ld hl,pf_sx             ; dx -2..2, then dy -2..2
        inc (hl)
        ld a,(hl)
        cp 3
        jr nz,.sret
        ld (hl),-2
        inc hl
        inc (hl)
        ld a,(hl)
        cp 3
        jr nz,.sret
        ld (hl),-2
.nextl: ld hl,pf_sl
        inc (hl)
.sret:  ld a,(pf_fr)            ; on until the interrupt
        ld b,a
        ld a,(frames)
        cp b
        jr z,.seed
        or a
        ret
.seeded:
        ld a,3
        ld (pf_state),a
        or a
        ret

; pf_search: breadth first, node after node until the interrupt (or the
; end: then the field is complete). NC.
pf_search:
        ld a,(pf_fr)
        ld c,a
.node:  ld a,(pf_qh)            ; the next node from the queue
        ld hl,pf_qt
        cp (hl)
        jr z,.found
        ld l,a
        ld h,PF_Q/256
        ld e,(hl)
        inc l
        ld d,(hl)
        inc l
        ld a,l
        ld (pf_qh),a
        ex de,hl
        ld a,(hl)               ; its neighbours get its value + 1
        inc a
        cp $FF
        jr nz,.d
        dec a                   ; (254 at most)
.d:     ld b,a
        inc hl                  ; right
        call .vis
        dec hl                  ; left
        dec hl
        call .vis
        ld de,33                ; down
        add hl,de
        call .vis
        ld de,-64               ; up
        add hl,de
        call .vis
        ld a,(frames)
        cp c
        jr z,.node
        or a
        ret
.found: ld a,(pf_job)
        ld (pf_have),a
        xor a
        ld (pf_state),a
        ret
.vis:   ld a,(hl)               ; not reached yet (and not blocked)?
        or a
        ret nz
; pf_visit: node HL gets B and joins the queue (unless it is full).
; Keeps BC, HL.
pf_visit:
        ld (hl),b
        ld a,(pf_qt)
        ld e,a
        add a,2
        ld d,a
        ld a,(pf_qh)
        cp d
        ret z
        ld a,d
        ld (pf_qt),a
        ld d,PF_Q/256
        ex de,hl
        ld (hl),e
        inc l
        ld (hl),d
        ex de,hl
        ret

; pf_steer_calc: once a frame, which way Pip should press: towards the
; neighbour of his node with the smallest distance, keeping in line with
; the grid across the way he goes (so he fits the next gap). C if
; already done this frame.
pf_steer_calc:
        ld a,(frames)
        ld hl,pf_sfr
        cp (hl)
        scf
        ret z
        ld (hl),a
        ld a,$FF
        ld (pf_steer),a
        ; his node: the nearest grid position; if that is not reached
        ; (he is past it, by a wall), the one before it, across or down
        ld bc,$0404
        call .node
        jr c,.got
        ld bc,$0004
        call .node
        jr c,.got
        ld bc,$0400
        call .node
        jr c,.got
        ld bc,$0000
        call .node
        jr c,.got
        or a                    ; lost: unknown (NC)
        ret
.got:   ld (pf_pd),a
        cp 2
        jr nc,.go
        ld a,$FE                ; there
        ld (pf_steer),a
        or a
        ret
.go:    ld c,a                  ; best so far
        ld b,0
        inc hl
        ld e,IN_RIGHT
        call .try
        dec hl
        dec hl
        ld e,IN_LEFT
        call .try
        inc hl
        ld de,32
        add hl,de
        ld e,IN_DOWN
        call .try
        ld de,-64
        add hl,de
        ld e,IN_UP
        call .try
        ld a,b
        or a
        ret z                   ; (NC)
        ; line up across the way: x or y on the node's grid line
        ld a,(pf_cx)
        add a,a
        add a,a
        add a,a
        ld c,a
        ld a,(ENT+E_X)
        ld e,IN_LEFT|IN_RIGHT
        bit 2,b                 ; going down or up: line up x
        jr nz,.line
        bit 3,b
        jr nz,.line
        ld a,(pf_cy)
        add a,a
        add a,a
        add a,a
        ld c,a
        ld a,(ENT+E_Y)
        ld e,IN_UP|IN_DOWN
.line:  sub c                   ; offset from the line
        jr z,.set
        jp m,.neg
        cp 2
        jr c,.set
        ld a,e
        and IN_LEFT|IN_UP       ; too far right / down
        jr .add
.neg:   cp -1
        jr nc,.set
        ld a,e
        and IN_RIGHT|IN_DOWN
.add:   or b
        ld b,a
.set:   ld a,b
        ld (pf_steer),a
        or a
        ret
.try:   ld a,(hl)               ; a nearer neighbour? (C = best, B = bits)
        dec a
        cp $FE
        ret nc                  ; not reached, or blocked
        inc a
        cp c
        ret nc
        ld c,a
        ld b,e
        ret
; .node: B, C = added to Pip's x, y before rounding down to the grid
; -> C and A = its value if reached (HL = node, pf_cx/pf_cy), else NC.
.node:  ld a,(ENT+E_Y)
        add a,c
        rrca
        rrca
        rrca
        and $1F
        ld (pf_cy),a
        sub 2
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld a,(ENT+E_X)
        add a,b
        rrca
        rrca
        rrca
        and $1F
        ld (pf_cx),a
        or l
        ld l,a
        ld a,h
        add a,PF_DIST/256
        ld h,a
        ld a,(hl)
        or a
        ret z                   ; not reached (NC)
        cp $FF
        ret                     ; C unless blocked
pf_cx:  db 0
pf_cy:  db 0
pf_end:

