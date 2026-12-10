; =====================================================================
; Ferrite Game Kit - core: machine detection, IM2 interrupts, the frame
; counter, frame-synchronised main loop, 128K paging and the double
; buffer (bank 5 / bank 7 screens).
; =====================================================================
;@ module core
;@ reserve KIT_VARS 256 page fast
;@ config IM2_PAGE $BE
;@ config STACK_TOP IM2_PAGE*256
;@ config STACK_SIZE 512
;@ config MIRROR_START $DB00
;@ reserve MIRROR_BUF 1024 contended
;
; Configuration: EQUs the game defines before including the kit.
;   KIT_VARS    256 bytes of RAM for the kit's variables (not loaded,
;               cleared by kit_init). Must not be in $C000-$FFFF.
;   IM2_PAGE    high byte of the IM2 vector table (257 bytes at
;               IM2_PAGE*256). The ISR jump sits at (IM2_PAGE+1)*$101.
;               Choose $80-$BE so I never points at contended memory.
;   STACK_TOP   initial stack pointer (below $C000).
;
; Memory model on the 128K (double buffering):
;   bank 5 = screen 0 at $4000, bank 7 = screen 1, paged at $C000 only
;   while drawing into it. Code and data used while drawing (sprites,
;   glyphs, the kit's draw routines) live below $C000 or in the
;   "mirror" ($DB00-$FFFF, copied into bank 7 by kit_mirror so it is the
;   same whichever bank is paged). Everything else runs with bank 0.
;
; Kit variables (offsets from KIT_VARS):
;@ var frames:u16 volatile readonly by kit_isr
;@ var overruns:u16 readonly by frame_sync
;@ var machine:u8 readonly by kit_init
;@ const MACHINE_48K
;@ const MACHINE_128K
;@ var scr_hi:u8 readonly by db_begin
;@ var border:u8
frames      equ KIT_VARS+0      ; word: +1 every interrupt
last_frame  equ KIT_VARS+2      ; byte: frames (low) at the last frame_sync
overruns    equ KIT_VARS+3      ; word: frame_sync reached after the interrupt
machine     equ KIT_VARS+5      ; 0 = 48K, 1 = 128K (paging works)
MACHINE_48K equ 0               ; machine's values (EQUs only)
MACHINE_128K equ 1
bank_port   equ KIT_VARS+6      ; $7FFD's RAM bank (bits 0-2) and ROM (bit 4) bits
isr_hook    equ KIT_VARS+7      ; 3 bytes: JP addr, called by the ISR
idle_hook   equ KIT_VARS+10     ; 3 bytes: JP addr, waits for the interrupt
scr_hi      equ KIT_VARS+13     ; $40 = drawing into screen 0, $C0 = screen 1
draw_buf    equ KIT_VARS+14     ; 0/1: buffer being drawn (hidden when double)
db_on       equ KIT_VARS+15     ; 1 = double buffering active
flip_req    equ KIT_VARS+16     ; 1 = show draw_buf at the next db_flip
border      equ KIT_VARS+17     ; border colour (bits 0-2) for port $FE
isr_time    equ KIT_VARS+18     ; scratch for the ISR
bank_scr    equ KIT_VARS+19     ; $7FFD's screen bit: 0 = bank 5, 8 = bank 7
        IFDEF SPR_EXT
isr_sp      equ KIT_VARS+20     ; word: SP the interrupt found (Sprites)
        ENDIF
; KIT_VARS+32.. is used by the other kit modules (see their headers).
;
; The hooks are a JP (or a RET) in the variables. A routine a game puts
; in one may change at most what the hook's contract says. An isr_hook
; that pages must leave bank_port as it found it and $7FFD = bank_port
; OR bank_scr (see "Paging" below):
;@ isr_hook()
;@   internal
;@   clobbers all
;@   stack ?
;@ idle_hook()
;@   internal
;@   clobbers AF BC DE HL
;@   stack ?
;@   requires interrupts on

; ---------------------------------------------------------------------
; kit_init: call once with interrupts off and SP set. Clears the kit
; variables, detects the machine, builds the IM2 table and enables
; interrupts (IM 2). Hooks start as: ISR = nothing, idle = HALT.
; Out: machine set.
;@ kit_init()
;@   setup 10
;@   clobbers AF BC DE HL
;@   stack 2
;@   ei
;@   requires interrupts off, SP set
; ---------------------------------------------------------------------
kit_init:
        di
        ld hl,KIT_VARS
        ld de,KIT_VARS+1
        ld bc,255
        ld (hl),0
        ldir
        ld a,$C9                ; RET
        ld (isr_hook),a
        ld a,$C3                ; JP idle_halt
        ld (idle_hook),a
        ld hl,idle_halt
        ld (idle_hook+1),hl
        ld a,$40
        ld (scr_hi),a
        call kit_detect
        ; IM2 table: 257 bytes of IM2_PAGE+1 -> ISR at (IM2_PAGE+1)*$101
        ld hl,IM2_PAGE*256
        ld de,IM2_PAGE*256+1
        ld bc,256
        ld (hl),IM2_PAGE+1
        ldir
        ld a,$C3
        ld ((IM2_PAGE+1)*$101),a
        ld hl,kit_isr
        ld ((IM2_PAGE+1)*$101+1),hl
        ld a,IM2_PAGE
        ld i,a
        im 2
        ei
        ret

; idle_halt: the idle hook kit_init installs: HALT until the interrupt.
;@ idle_halt()
;@   internal
;@   inline
;@   requires interrupts on
idle_halt:
        halt
        ret

; ---------------------------------------------------------------------
; kit_detect: 128K paging test. Writes to $C000 with bank 1 paged; if
; bank 0's byte is unchanged, paging works (128K/+2/+2A/+3, not a 48K
; or a 128K locked in 48K mode). Leaves bank 0 paged, ROM 1, screen 0.
;@ kit_detect()
;@   internal
;@   clobbers AF BC DE HL
; ---------------------------------------------------------------------
kit_detect:
        ld bc,$7FFD
        ld a,$10
        out (c),a               ; bank 0 (48K: no effect)
        ld hl,$C000
        ld e,(hl)               ; bank 0's byte
        ld a,$11
        out (c),a               ; bank 1
        ld d,(hl)               ; bank 1's byte (48K: the same RAM)
        ld a,e
        cpl
        ld (hl),a               ; write into "bank 1"
        ld a,$10
        out (c),a               ; bank 0
        ld a,(hl)
        cp e
        ld (hl),e               ; 48K: put the byte back
        ld a,0
        jr nz,.done             ; changed: same RAM, a 48K
        ld a,$11
        out (c),a
        ld (hl),d               ; restore bank 1
        ld a,$10
        out (c),a
        ld a,1
.done:  ld (machine),a
        ld a,$10
        ld (bank_port),a
        ret

; ---------------------------------------------------------------------
; The interrupt service routine (IM 2). Saves every register, counts
; the frame and calls isr_hook (music / sound). 325 T to the RETI with
; isr_hook = RET (the IM 2 acknowledge and the JP to it add 29 T), plus
; the hook's. Stack: 22 bytes plus the hook's.
; With SPR_EXT (Sprites, sprite_frames.asm) it runs on its own stack
; (SPR_ISTACK) instead: the CPU's push of the return address is the
; only write below the interrupted SP, and that word is put back as DE
; holds it. A POP-reading blit that keeps DE = the word it popped last
; (the bytes now below SP) can then run with interrupts on: nothing it
; reads is changed. 492 T to the final JP with isr_hook = RET.
;@ kit_isr()
;@   internal
;@   ei
;@   stack 22+
; ---------------------------------------------------------------------
kit_isr:
        IFDEF SPR_EXT
        ld (isr_sp),sp          ; SP -> the return address
        ld sp,SPR_ISTACK+SPR_ISTACK_SIZE
        push af
        push hl
        ld hl,(isr_sp)
        ld a,(hl)               ; the return address into the JP below,
        ld (.ret+1),a           ; and DE back where the CPU pushed it
        ld (hl),e
        inc hl
        ld a,(hl)
        ld (.ret+2),a
        ld (hl),d
        ELSE
        push af
        push hl
        ENDIF
        ld hl,(frames)
        inc hl
        ld (frames),hl
        push bc
        push de
        push ix
        push iy
        ex af,af'
        push af
        exx
        push bc
        push de
        push hl
        call isr_hook
        pop hl
        pop de
        pop bc
        exx
        pop af
        ex af,af'
        pop iy
        pop ix
        pop de
        pop bc
        pop hl
        pop af
        IFDEF SPR_EXT
        ld sp,(isr_sp)
        inc sp                  ; SP as the interrupt found it
        inc sp
        ei
.ret:   jp 0                    ; (the return address, written above)
        ELSE
        ei
        reti
        ENDIF

; ---------------------------------------------------------------------
; frame_sync: wait for the next frame (50 Hz). If the interrupt has
; already happened since the last call, the main loop overran: count it
; in `overruns` and return at once (no frame is skipped twice).
; Clobbers AF, HL and what idle_hook may change (the kit's beeper hook
; uses BC, DE). Stack: 2 bytes plus the hook's.
;@ frame_sync()
;@   frame begin 10
;@   clobbers AF BC DE HL
;@   requires interrupts on
;@   stack 2+
; ---------------------------------------------------------------------
frame_sync:
        ld hl,frames
        ld a,(last_frame)
        cp (hl)
        jr nz,.late
.wait:  call idle_hook              ; HALT, or the beeper idle loop
        ld hl,frames
        ld a,(last_frame)
        cp (hl)
        jr z,.wait
        ld a,(hl)
        ld (last_frame),a
        ret
.late:  ld a,(hl)
        ld (last_frame),a
        ld hl,(overruns)
        inc hl
        ld (overruns),hl
        ret

; wait_frames: B = number of frames to wait (frame_sync B times).
;@ wait_frames(B=frames:u8)
;@   clobbers AF B DE HL
;@   requires interrupts on
;@   stack 6+
wait_frames:
        push bc
        call frame_sync
        pop bc
        djnz wait_frames
        ret

; ---------------------------------------------------------------------
; Paging (128K). Port $7FFD always holds bank_port OR bank_scr:
;   bank_port  the RAM bank at $C000 (bits 0-2) and ROM 1 (bit 4), the
;              48 BASIC ROM. Only page_c000 writes it.
;   bank_scr   the screen bit, 0 or 8. Only show_screen writes it.
; Interrupts stay on. A DI longer than the interrupt pulse (36 T on the
; 128K, 32 T on the +2A/+3) can swallow the frame interrupt; the Kit's
; old DI ... EI here lost it when entered 68-88 T before it on the 128K
; (21 entry points; 68-92 T, 25, on the +2A/+3,
; and tests/paging.rs in ferrite-games). Instead page_c000 and
; show_screen change their variable with one store, then page_out
; writes the port from both and writes it again if bank_scr changed
; meanwhile (an interrupt that flipped the screen). An interrupt can
; come anywhere in them: none turns interrupts off or on, so they also
; work with interrupts off.
; The rule for an isr_hook that pages:
;   * leave bank_port as it was: save it, page with page_c000 and
;     page_c000 the saved bank before returning; or OUT $7FFD yourself
;     and finish with page_out;
;   * flip the screen only with show_screen, and only if the main
;     program never calls show_screen or db_flip (one writer each).
; All are safe on a 48K (variables only; page_out's OUT reaches nothing).
;
; page_c000: A = RAM bank (0-7) to page at $C000, keeping the screen.
;@ page_c000(A=bank:u8)
;@   clobbers AF
;@   cost 55..175
;@   stack 2
; ---------------------------------------------------------------------
page_c000:
        and 7
        or $10                  ; ROM 1, as kit_detect leaves it
        ld (bank_port),a        ; one store: an interrupt sees old or new
        ld a,(machine)
        or a
        ret z
        ; (on into page_out)

; page_out: write bank_port OR bank_scr to $7FFD; again if bank_scr
; changed after it was read (an interrupt flipped the screen). It writes
; the port as the variables say: what an isr_hook that paged by itself
; calls before returning.
;@ page_out()
;@   internal
;@   clobbers AF
;@   cost 126
;@   stack 2
page_out:
        push bc
        ld c,$FD
.again: ld a,(bank_port)
        ld b,a
        ld a,(bank_scr)
        or b
        ld b,$7F                ; BC = $7FFD
        out (c),a
        ld b,a
        ld a,(bank_scr)         ; still the screen just written?
        xor b
        and 8
        jr nz,.again
        pop bc
        ret

; ---------------------------------------------------------------------
; Double buffering. On a 128K with db_on = 1, the game draws into the
; hidden screen and shows it at the next frame:
;
;   main:   call frame_sync
;           call db_flip        ; show the frame drawn last time (top border)
;           call db_begin       ; page the hidden screen, set scr_hi
;           ... draw (sprites, background changes, HUD) ...
;           call db_end         ; bank 0 back, request the flip
;           ... game logic ...
;           jr main
;
; On a 48K (or db_on = 0) they draw on screen 0 and never flip.
; ---------------------------------------------------------------------

; db_enable: A = 1 to double-buffer (only takes effect on a 128K), 0 off.
; Both screens must hold the same picture (see kit_copy_screen).
;@ db_enable(A=enable:u8)
;@   start 20 A=1
;@   clobbers AF B
;@   stack 4
;@   requires both screens hold the same picture
db_enable:
        ld b,a
        ld a,(machine)
        and b
        ld (db_on),a
        xor a
        ld (flip_req),a
        ld (draw_buf),a
        call show_screen        ; show screen 0
        ld a,(db_on)
        ld (draw_buf),a         ; draw into screen 1 first
        ret

; show_screen: A = 0 to display bank 5, 1 to display bank 7 (128K),
; keeping the bank at $C000. Interrupts stay on (see page_c000).
;@ show_screen(A=which:u8)
;@   clobbers AF
;@   cost 60..190
;@   stack 2
show_screen:
        rlca
        rlca
        rlca
        and 8                   ; bit 3
        ld (bank_scr),a         ; one store
        ld a,(machine)
        or a
        ret z
        jp page_out

; db_flip: if a frame was finished (db_end), display it and draw into
; the other screen next. Call right after frame_sync. Clobbers AF.
;@ db_flip()
;@   frame begin 20
;@   clobbers AF
;@   cost 28..302
;@   stack 4
db_flip:
        ld a,(flip_req)
        or a
        ret z
        xor a
        ld (flip_req),a
        ld a,(draw_buf)
        call show_screen
        ld a,(draw_buf)
        xor 1
        ld (draw_buf),a
        ret

; db_begin: select the screen to draw into: scr_hi = $40 / $C0, and
; page bank 7 at $C000 when drawing into screen 1. Clobbers AF.
;@ db_begin()
;@   frame begin 30
;@   clobbers AF
;@   cost 59..260
;@   stack 2
db_begin:
        ld a,(db_on)
        or a
        jr z,.single
        ld a,(draw_buf)
        or a
        jr z,.single
        ld a,$C0
        ld (scr_hi),a
        ld a,7
        jp page_c000
.single:
        ld a,$40
        ld (scr_hi),a
        ret

; db_end: drawing done: page bank 0, scr_hi = $40, request the flip.
; Clobbers AF.
;@ db_end()
;@   frame end 10
;@   clobbers AF
;@   cost 28..251
;@   stack 2
db_end:
        ld a,(db_on)
        or a
        ret z
        ld a,1
        ld (flip_req),a
        ld a,$40
        ld (scr_hi),a
        xor a
        jp page_c000

; db_other: switch drawing to the other screen (to draw something on
; both: draw, call db_other, draw again, call db_other). Only with
; db_on; returns NZ if it switched. Clobbers AF.
;@ db_other() -> NZ=switched:bool
;@   clobbers AF
;@   cost 28..290
;@   stack 4
db_other:
        ld a,(db_on)
        or a
        ret z
        ld a,(scr_hi)
        xor $80
        ld (scr_hi),a
        cp $C0
        ld a,7
        jr z,.p
        xor a
.p:     call page_c000
        or 1                    ; NZ
        ret

; ---------------------------------------------------------------------
; kit_copy_screen: copy screen 0 (bank 5) to screen 1 (bank 7) on a
; 128K, so both buffers start with the same picture. 6912 bytes, about
; 145000 T (LDIR). Clobbers: AF, BC, DE, HL.
;@ kit_copy_screen()
;@   start 10
;@   clobbers AF BC DE HL
;@   stack 4
; ---------------------------------------------------------------------
kit_copy_screen:
        ld a,(machine)
        or a
        IFNDEF SPR_EXT
        IFDEF SPR_BACKDROP
        IFDEF SPR_CELLS
        jp z,spr_cstart         ; snapshot before the first timed update
        ENDIF
        ENDIF
        ENDIF
        ret z
        ld a,7
        call page_c000
        ld hl,$4000
        ld de,$C000
        ld bc,6912
        ldir
        xor a
        jp page_c000

; ---------------------------------------------------------------------
; kit_mirror: copy MIRROR_START..$FFFF from bank 0 into bank 7 (128K),
; through a buffer, so data there (glyphs, sprites) reads the same with
; either bank paged. Call once at start. Uses the 1024-byte buffer at
; MIRROR_BUF (below $C000). Clobbers: AF, BC, DE, HL.
;@ kit_mirror()
;@   setup 20
;@   clobbers AF BC DE HL
;@   stack 6
;@   requires kit_init called, MIRROR_BUF free
; ---------------------------------------------------------------------
kit_mirror:
        ld a,(machine)
        or a
        ret z
        ld hl,MIRROR_START
.chunk: push hl
        xor a
        call page_c000
        pop hl
        push hl
        ld de,MIRROR_BUF
        ld bc,1024
        ldir
        ld a,7
        call page_c000
        pop de
        push de
        ld hl,MIRROR_BUF
        ld bc,1024
        ldir
        pop hl
        ld bc,1024
        add hl,bc
        jr nc,.chunk            ; until it wraps past $FFFF
        xor a
        jp page_c000
