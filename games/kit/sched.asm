; =====================================================================
; Ferrite Game Kit 2 - task scheduler (fr_tasks, part of the frame
; family; optional). Routines that need not run every frame (a dial,
; a clock, the radar) are tasks with a period and a phase; the main loop
; calls fr_tasks once per update and each task runs on the frames where
; (frame + phase) is a multiple of its period. Stagger the phases and
; the work spreads evenly: four dials with period 4 and phases 0-3 cost
; one dial a frame.
;
;       call fr_tasks_init
;       ld hl,dial_speed        ; the task
;       ld e,4                  ; period: every 4th frame
;       ld c,0                  ; phase
;       call fr_task_add        ; HL = its entry (0: the table is full)
;   main:
;       ld a,4
;       call fr_update          ; A = elapsed frames
;       push af
;       call fr_begin
;       pop af
;       call fr_tasks           ; the due tasks draw
;       call db_end
;       jr main
;
; A task is called with A = the frames since it last ran (it moves its
; things that far), and may change every register (fr_tasks keeps its
; own IX; IY comes back as the task leaves it):
;@ callback task_fn(A=elapsed:u8)
;@   clobbers all
;
; Catching up: when the loop was late (fr_update's elapsed > 1) a task
; that came due runs once, with the whole elapsed time; its count goes
; on from there (it never runs twice to catch up).
;
; Two screens (128K double buffering): a task that draws runs on one
; screen only, so a task with FT_BOTH (the default) runs again on the
; next update, with A = 0: "the same state, on the other screen". A task
; that keeps one shadow per screen (fr_dirty) just brings that screen up
; to date. Period-1 tasks never need it.
;
; Skip what has not changed: a task compares its value with the screen's
; shadow (fr_dirty) and returns at once if it is the same.
;
; Overruns: a task during which the frame's deadline passed (the update
; after this one is due: fr_last + fr_rate) gets its `overruns` count
; increased (to 255), so the slow one is named. Its `budget` field is
; for the tools: the T-states it may take (tests compare).
;
;@ module sched uses frame
;@ config FR_TASKS 8
;@ reserve FR_TASK_TAB 10*FR_TASKS fast
;@ struct fr_task 10
;@   field routine:fn<task_fn> @0
;@   field period:u8 @2
;@   field count:i8 @3
;@   field flags:u8 @4
;@   field last:u8 @5
;@   field overruns:u8 @6
;@   field budget:u16 @8
;@ var fr_task_tab:fr_task[FR_TASKS] at FR_TASK_TAB
; =====================================================================

        IFNDEF FR_TASKS
FR_TASKS    equ 8
        ENDIF
;@ const FT_ON 1 flag
;@ const FT_BOTH 2 flag
;@ const FT_AGAIN 128 flag
FT_ON       equ 1               ; flags: the task runs
FT_BOTH     equ 2               ; run again on the other screen (128K)
FT_AGAIN    equ 128             ; (that run is pending)

; ---------------------------------------------------------------------
; fr_tasks_init: no tasks.
;@ fr_tasks_init()
;@   clobbers AF B HL
;@   cost 20..30 + 49..50 per task
; ---------------------------------------------------------------------
fr_tasks_init:
        ld hl,FR_TASK_TAB+4
        ld b,FR_TASKS
.c:     ld (hl),0               ; flags: free
        ld a,l
        add a,10
        ld l,a
        jr nc,.n
        inc h
.n:     djnz .c
        ret

; ---------------------------------------------------------------------
; fr_task_add: HL = the task's routine, E = its period (1-127), C = its
; phase: it first runs after period - (phase mod period) frames. Flags
; FT_ON + FT_BOTH. Returns HL = the entry (fr_task), 0 if all FR_TASKS
; are in use. Cost: per entry in use before the free one, and per step
; of phase mod period (phase / period + 1 steps): 300 T + ...; a full
; table 72 T + ...
;@ fr_task_add(HL=routine:fn<task_fn>, E=period:u8, C=phase:u8) -> HL=task:ptr<fr_task>
;@   clobbers AF BC DE
;@   cost 72..300 + 103 per entry + 16 per step
;@   requires 1 <= period <= 127
;@   stack 4
; ---------------------------------------------------------------------
fr_task_add:
        ex de,hl                ; DE = routine, L = period
        ld a,c
.m:     sub l                   ; phase mod period
        jr nc,.m
        neg                     ; period - (phase mod period), 1..period
        ld c,a
        ld b,l                  ; B = period
        ld hl,FR_TASK_TAB
        push bc
        ld b,FR_TASKS
.f:     push hl
        inc hl
        inc hl
        inc hl
        inc hl
        ld a,(hl)               ; flags 0: free
        pop hl
        or a
        jr z,.free
        ld a,l
        add a,10
        ld l,a
        jr nc,.n
        inc h
.n:     djnz .f
        pop bc
        ld hl,0                 ; full
        ret
.free:  pop bc
        push hl
        ld (hl),e               ; routine
        inc hl
        ld (hl),d
        inc hl
        ld (hl),b               ; period
        inc hl
        ld (hl),c               ; count
        inc hl
        ld (hl),FT_ON+FT_BOTH
        inc hl
        ld a,(frames)
        ld (hl),a               ; last
        inc hl
        xor a
        ld (hl),a               ; overruns
        inc hl
        ld (hl),a
        inc hl
        ld (hl),a               ; budget
        inc hl
        ld (hl),a
        pop hl
        ret

; ---------------------------------------------------------------------
; fr_tasks: A = the frames elapsed (fr_update's answer). Runs the tasks
; that are due (and the second-screen runs pending), in table order.
; About 100 T per task that does not run, 250 T plus the task for one
; that does.
;@ fr_tasks(A=elapsed:u8)
;@   clobbers AF B DE HL IY alt
;@   stack 12+
;@   requires interrupts on
;@ patch fr_tasks.call -> task_fn
; ---------------------------------------------------------------------
fr_tasks:
        ld (fr_el),a
        ld a,(fr_last)          ; the next update's frame: the deadline
        ld hl,fr_rate
        add a,(hl)
        ld (fr_due),a
        push ix
        ld ix,FR_TASK_TAB
        ld b,FR_TASKS
.t:     push bc
        ld a,(ix+4)
        rrca
        jr nc,.next             ; off
        bit 6,a                 ; FT_AGAIN (bit 7, rotated)
        jr z,.cnt
        res 7,(ix+4)
        xor a                   ; the other screen: elapsed 0
        call .run
.cnt:   ld a,(fr_el)
        ld b,a
        ld a,(ix+3)
        sub b                   ; count - elapsed
        jr z,.due
        jp p,.wait
.due:   add a,(ix+2)            ; + period
        jr z,.late
        jp p,.cnt2
.late:  ld a,(ix+2)             ; still not ahead: once, then a full period
.cnt2:  ld (ix+3),a
        ld a,(frames)
        ld b,a
        sub (ix+5)              ; the frames since its last run
        ld (ix+5),b
        call .run
        ld a,(ix+2)
        dec a
        jr z,.next              ; period 1: both screens anyway
        bit 1,(ix+4)
        jr z,.next
        ld a,(db_on)
        or a
        jr z,.next
        set 7,(ix+4)            ; run again on the other screen
        jr .next
.wait:  ld (ix+3),a
.next:  pop bc
        ld de,10
        add ix,de
        djnz .t
        pop ix
        ret

; .run: call the task (A = elapsed); count an overrun if the deadline
; passed during it.
.run:   ld l,(ix+0)
        ld h,(ix+1)
        ld (.call+1),hl
        ld c,a
        ld a,(fr_due)
        ld b,a
        ld a,(frames)
        sub b                   ; negative: before the deadline
        rla
        push af
        push ix
        ld a,c
.call:  call 0                  ; (the task, patched)
        pop ix
        pop af
        ret nc                  ; already late before it: not its fault
        ld a,(fr_due)
        ld b,a
        ld a,(frames)
        sub b
        ret m
        ld a,(ix+6)             ; late now: this task overran
        inc a
        ret z
        ld (ix+6),a
        ret

; ---------------------------------------------------------------------
; fr_dirty: HL = a task's shadows (one byte per screen: what the screen
; shows), A = the value now. Returns A = the value the screen being
; drawn shows, NZ if it differs (the shadow then holds the new value).
;@ fr_dirty(HL=shadows:ptr, A=value:u8) -> A=old:u8, NZ=changed:bool
;@   clobbers C HL
;@   cost 61..89
; ---------------------------------------------------------------------
fr_dirty:
        ld c,a
        ld a,(db_on)
        or a
        jr z,.s
        ld a,(draw_buf)
        add a,l
        ld l,a
        jr nc,.s
        inc h
.s:     ld a,(hl)
        ld (hl),c
        cp c
        ret
