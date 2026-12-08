; =====================================================================
; The Ferrite hardware test tape (docs/studio/HWTEST.md, README.md).
; Runs on any Spectrum with 48K or more (the loader stops a 16K with
; "This program needs 48K") and reports, one line per test, how the
; machine behaves where the Kit and the emulator depend on exact
; timing: which Spectrum (fr_detect, with its evidence), the frame and
; interrupt lengths, the floating bus, the contention pattern, the EAR
; read-back (Issue 2 / 3), gx_clear_view's PUSH clear with the interrupt
; inside it, interrupt-safe paging (fr_page), a beam-raced border
; pattern and a sound sweep. A summary code at the bottom compares a
; run with Ferrite's own result for that model (README.md lists them).
;
; It calls Kit routines (core, frame, pixel) and never changes them.
;
; How the timings are measured. Everything runs from uncontended RAM
; ($8000-$BFFF). For each sample a measuring interrupt routine (misr,
; patched into the Kit's IM 2 jump for the duration) waits an exact
; number of T-states (cdelay: 24 T steps, vdelay: 1 T steps), runs an
; action (an IN, a read of contended memory, the beam race), waits
; again, then opens a one-instruction interrupt window (EI; NOP; DI:
; the interrupt is taken only if it is active at the end of the NOP),
; waits again and reads contended memory four times, which locks the
; CPU to the ULA's 8 T contention cycle (so every sample starts at the
; same point of the frame whatever the action took), and HALTs. Sweeping
; the window's position one T-state at a time finds the interrupt's
; edges, and with them where in the frame each action happened.
; Frame lengths are multiples of 4 T, so the HALT keeps its phase.
; tests/hwtest.rs in ferrite-games checks the cycle accounting with
; breakpoints (every sample starts at the same T-state, the actions run
; at the T-states planned).
; =====================================================================

; ---- memory map ------------------------------------------------------
GX_TAB      equ $B200           ; pixel tables, 1280 bytes (page)
KIT_VARS    equ $5B00           ; 256 bytes of kit variables (page), where
                                ; the Kit 2 demos have them (fr_detect's
                                ; counts no longer depend on it: K3, see
                                ; docs/studio/HWTEST.md).
FR_VARS     equ $B900           ; frame variables, 16 bytes
V           equ $B920           ; this program's variables (224 bytes)
STACK_TOP   equ $BE00           ; stack $BA00-$BDFF
IM2_PAGE    equ $BE             ; IM2 table $BE00-$BF00, ISR jump $BFBF
VEC         equ (IM2_PAGE+1)*$101
MIRROR_BUF  equ $5E00           ; (kit_mirror is not used)
MIRROR_START equ $DB00
BUF         equ $C000           ; the PUSH clear test's buffer, 8 KB
TAB         equ $E000           ; the samples: 10 bytes each (1290)
RES         equ $E600           ; their results: hit, value (256)
FONT        equ $E700           ; the ROM's font, copied (768)
SIG         equ $FFF0           ; the paging test's bank signatures

; ---- variables -------------------------------------------------------
s_sp        equ V+0             ; the sweep's stack pointer
s_tp        equ V+2             ; the next sample
s_rp        equ V+4             ; where its results go
s_left      equ V+6             ; samples left
s_dec       equ V+7             ; 1 (0: for ever, the beam race)
s_step      equ V+8             ; 10 (0: the same sample again)
s_hit       equ V+10            ; the window took the interrupt
s_val       equ V+11            ; A after the action
p_act       equ V+12            ; the action
p_probe     equ V+14            ; the window (or none)
p_ra        equ V+16            ; the realigning reads' address ($4000)
s_port      equ V+18            ; act_in's port
e_isr       equ V+20            ; word: T-state of misr's first instruction
acc         equ V+22            ; 24-bit arithmetic
tA          equ V+25            ; a sample's plan: the action's T-state,
tP          equ V+28            ; the window routine's, the realign's
tR          equ V+31
lact        equ V+34            ; the action's length
targ        equ V+36            ; its argument
s_bp        equ V+37            ; building the samples
s_cnt       equ V+39
prow        equ V+40            ; printing
pcol        equ V+41
pz          equ V+42
sc_n        equ V+43            ; scan's answers
sc_i        equ V+44
sc_first    equ V+45
sc_last     equ V+46
tmp         equ V+47            ; 3 bytes
c_k         equ V+50            ; the PUSH clear test
c_f0        equ V+51
c_insp      equ V+52
c_lost      equ V+53
c_bad       equ V+54
c_in        equ V+55
pg_herr     equ V+56            ; the paging test
pg_bank     equ V+57
pg_lost     equ V+58
pg_bad      equ V+59
pg_want     equ V+60
r_kcrc      equ V+61            ; word: the Kit's code CRC
r_bcrc      equ V+63            ; word: the program's
r_evff      equ V+65            ; port $FF in the top border
r_sp0       equ V+66            ; word: fr_detect's spins, bank 0
r_sp4       equ V+68            ; word: and bank 4
r_e         equ V+70
r_h0        equ V+71            ; the contention test's calibration
a_txt       equ V+72            ; word: a variant's name
a_w1        equ V+74
a_w2        equ V+75
a_n         equ V+76
a_w1b       equ V+77
pg_f0       equ V+78
a_p         equ V+79
MP          equ V+80            ; 32 bytes: this model's parameters
R_BLK       equ V+112           ; the results the summary code covers:
r_model     equ R_BLK+0         ; fr_detect's answer
r_fl        equ R_BLK+1         ; 3: frame length
r_il        equ R_BLK+4         ; interrupt length
r_tfb       equ R_BLK+5         ; word: the floating bus's first byte
r_fbv       equ R_BLK+7         ; 8 bytes from it
r_d         equ R_BLK+15        ; 10: contention from cs-1
r_ear       equ R_BLK+25        ; EAR bits for OUT 0, 8, 16, 24
r_st        equ R_BLK+26        ; 7 letters: P(ass) F(ail) S(kip)
R_END       equ R_BLK+33
; attached hardware (after the summary code; none of it is in R_BLK)
hw_ay       equ V+146           ; AY chips answering: 0, 1, 2 (TurboSound)
hw_ula      equ V+147           ; 1: ULAplus
hw_div      equ V+148           ; 1: DivMMC (or DivIDE)
hw_ms       equ V+149           ; 1: Kempston mouse
hw_cpu      equ V+150           ; the CPU's speed in multiples of 3.5 MHz
hw_spins    equ V+151           ; 3: spins of 24 T from one interrupt to
                                ; the next
hw_mhz      equ V+154           ; word: MHz x 10
hw_crc0     equ V+156           ; word: the ROM's CRC (the DivMMC probe)
hw_good     equ V+158           ; the mouse probe's good frames
hw_k        equ V+159           ; and frames left
hw_txt      equ V+160           ; 11: "A1U0D0M0C1", 0

; the model parameters (mparams, 32 bytes each)
MP_FL       equ 0               ; 3: frame length
MP_LL       equ 3               ; line length
MP_IL       equ 5               ; interrupt length
MP_CS       equ 6               ; first contended T-state (early)
MP_FBX      equ 8               ; IN A,(C) start that reads the first
                                ; screen byte (0: no floating bus test)
MP_PORT     equ 10              ; the floating bus port
MP_CSEQ     equ 12              ; expected contention from cs-2 (11)
MP_FBP      equ 14              ; expected floating bus bytes (8)
MP_NAME     equ 16
MP_CODE     equ 18
MP_RA       equ 20              ; realign: line 20 of the picture
MP_BTA      equ 22              ; the beam race's start
MP_PV       equ 24              ; its line padding (vdelay)
MP_GV       equ 25              ; its band step (vdelay)
MP_LB       equ 26              ; its length
MP_FB0      equ 28              ; the first byte expected

ROW_MODEL   equ 3
ROW_FRAME   equ 5
ROW_FBUS    equ 7
ROW_CONT    equ 9
ROW_EAR     equ 11
ROW_CLEAR   equ 12
ROW_PAGE    equ 13
ROW_SOUND   equ 14
ROW_BEAM    equ 15
ROW_CODE    equ 18
ROW_HW      equ 16              ; attached hardware
ROW_CPU     equ 17
ROW_HWCODE  equ 19

CLR_RUNS    equ 24              ; PUSH clear runs
PG_LEN      equ 4006            ; act_pg's length with the interrupt

        org $8000

; =====================================================================
start:  di
        ld sp,STACK_TOP
        ld hl,V
        ld de,V+1
        ld bc,223
        ld (hl),0
        ldir
        ld hl,r_st
        ld b,7
.st:    ld (hl),'-'
        inc hl
        djnz .st
        ld hl,mparams           ; (a 48K until fr_detect says)
        ld de,MP
        ld bc,32
        ldir
        ld hl,kit_begin         ; the code as loaded (gx_clear_view
        ld de,kit_end           ; changes itself)
        call crc16
        ld (r_kcrc),hl
        ld hl,$8000
        ld de,prog_end
        call crc16
        ld (r_bcrc),hl
        call kit_init           ; IM 2, interrupts on; ROM 1 on a 128K
        ld hl,$3D00             ; the 48 BASIC ROM's font
        ld de,FONT
        ld bc,768
        ldir
        call gx_init
        xor a
        out ($fe),a
        call cls
        call header
        call int_check
        jp c,no_ints
        call t_model
        call t_timing
        call t_ear
        call t_clear
        call t_page
        call t_sound
        call summary
        jp t_hw                 ; (then t_beam)

; No interrupts at all: say so and stop (no test that needs them runs).
no_ints:
        ld b,ROW_FRAME
        ld a,'F'
        ld (r_st+1),a
        call pst
        ld bc,ROW_FRAME*256+11
        call at
        ld hl,s_noint
        call pstr
        call summary
        jr $

; int_check: carry if the frame counter does not move (about 37 frames).
int_check:
        ld a,(frames)
        ld b,a
        ld de,0
.w:     ld a,(frames)
        cp b
        jr nz,.ok
        dec de
        ld a,d
        or e
        jr nz,.w
        scf
        ret
.ok:    or a
        ret

; =====================================================================
; Machine identification: fr_detect, and the evidence it uses.
t_model:
        ld b,ROW_MODEL
        ld a,'R'
        call pst
        call fr_detect
        cp 5
        jr c,.k
        xor a                   ; (a 16K never runs this)
.k:     ld (r_model),a
        add a,a
        add a,a
        add a,a
        add a,a
        add a,a
        ld l,a
        ld h,0
        ld de,mparams
        add hl,de
        ld de,MP
        ld bc,32
        ldir
        ld a,(machine)
        or a
        jr nz,.pg
        halt                    ; no paging: port $FF in the top border,
        xor a                   ; as fr_detect reads it
        out ($ff),a
        in a,($ff)
        ld (r_evff),a
        jr .show
.pg:    ld a,(isr_hook)         ; paging: its spins per frame with bank
        push af                 ; 0 and bank 4 at $C000
        ld a,$C9
        ld (isr_hook),a
        xor a
        call fr_detect.count
        ld (r_sp0),hl
        ld a,4
        call fr_detect.count
        ld (r_sp4),hl
        xor a
        call page_c000
        pop af
        ld (isr_hook),a
.show:  ld a,'P'
        ld (r_st),a
        ld b,ROW_MODEL
        call pst
        ld bc,ROW_MODEL*256+11
        call at
        ld hl,(MP+MP_NAME)
        call pstr
        ld bc,(ROW_MODEL+1)*256+1
        call at
        ld a,(machine)
        or a
        jr nz,.ev
        ld hl,s_nopage
        call pstr
        ld a,(r_evff)
        jp phex8
.ev:    ld hl,s_spins
        call pstr
        ld hl,(r_sp0)
        call pdec16
        ld a,'/'
        call pch
        ld hl,(r_sp4)
        jp pdec16

; =====================================================================
; The timings: frame and interrupt (one sweep), floating bus, contention.
t_timing:
        ld b,ROW_FRAME
        ld a,'R'
        call pst
        call sw_ab
        call an_ab
        call sw_c
        jp sw_d

; ---- frame length, interrupt length, the ISR's entry -----------------
; Windows ending at FL-8..FL+55 (one frame after misr starts) and at
; 2FL-8..2FL+7 (two frames), planned with misr at T 30. The first window
; taken in each gives FL - e and 2FL - e exactly; the run of taken
; windows the interrupt's length.
sw_ab:  ld a,30
        ld (e_isr),a
        xor a
        ld (e_isr+1),a
        call tb_begin
        ld hl,act_none
        ld (p_act),hl
        ld hl,pr_win
        ld (p_probe),hl
        ld hl,10
        ld (lact),hl
        ld de,2000
        call acc_setw
        ld hl,tA
        call acc_st
        ld hl,MP+MP_FL
        call acc_ld
        ld de,42
        call acc_subw
        ld hl,tP
        call acc_st
        ld hl,MP+MP_FL
        call acc_ld
        ld de,(MP+MP_RA)
        call acc_addw
        ld hl,tR
        call acc_st
        call addsmp             ; the first sample sets the phase
        ld b,64
.a:     push bc
        call addsmp
        ld hl,tP
        call inc24
        pop bc
        djnz .a
        ld hl,MP+MP_FL
        call acc_ld
        call acc_add
        ld de,42
        call acc_subw
        ld hl,tP
        call acc_st
        ld hl,MP+MP_FL
        call acc_ld
        call acc_add
        ld de,(MP+MP_RA)
        call acc_addw
        ld hl,tR
        call acc_st
        ld b,16
.b:     push bc
        call addsmp
        ld hl,tP
        call inc24
        pop bc
        djnz .b
        jp run_sweep

an_ab:  ld hl,RES+2
        ld b,64
        call scan
        ld a,(sc_first)
        ld (a_w1),a
        ld a,(sc_last)
        ld (a_w2),a
        ld a,(sc_n)
        ld (a_n),a
        ld hl,RES+2+128
        ld b,16
        call scan
        ld a,(sc_first)
        ld (a_w1b),a
        ld a,(a_w1)             ; both edges inside their sweeps
        or a
        jp z,.bad
        cp 63
        jp nc,.bad
        ld a,(a_w1b)
        or a
        jp z,.bad
        cp 15
        jp nc,.bad
        ld a,(a_w2)
        cp 63
        jp nc,.bad
        ld hl,a_w1
        sub (hl)
        inc a
        ld (r_il),a
        ld hl,a_n
        cp (hl)
        jp nz,.bad              ; not one run of windows
        ld hl,MP+MP_FL          ; FL = FLx + w1b - w1
        call acc_ld
        ld a,(a_w1b)
        call acc_adda
        ld a,(a_w1)
        ld e,a
        ld d,0
        call acc_subw
        ld hl,r_fl
        call acc_st
        ld a,(a_w1)             ; e = 38 + w1b - 2 w1
        add a,a
        ld b,a
        ld a,(a_w1b)
        add a,38
        sub b
        ld (r_e),a
        ld (e_isr),a
        ld a,'F'                ; PASS: the documented lengths, misr
        ld (r_st+1),a           ; 29-32 T after the interrupt
        ld hl,r_fl
        ld de,MP+MP_FL
        call cmp3
        jr nz,.show
        ld a,(r_il)
        ld hl,MP+MP_IL
        cp (hl)
        jr nz,.show
        ld a,(r_e)
        cp 29
        jr c,.show
        cp 33
        jr nc,.show
        ld a,'P'
        ld (r_st+1),a
.show:  ld a,(r_st+1)
        ld b,ROW_FRAME
        call pst
        ld bc,ROW_FRAME*256+11
        call at
        ld hl,r_fl
        call pdec24
        ld hl,s_tint
        call pstr
        ld a,(r_il)
        call pdec8
        ld hl,s_t
        call pstr
        ld bc,(ROW_FRAME+1)*256+1
        call at
        ld hl,s_isr
        call pstr
        ld a,(r_e)
        jp pdec8
.bad:   ld a,'F'
        ld (r_st+1),a
        ld b,ROW_FRAME
        call pst
        ld bc,ROW_FRAME*256+11
        call at
        ld hl,s_noedge
        call pstr
        ld hl,MP+MP_FL          ; go on with the documented length
        ld de,r_fl
        ld bc,3
        ldir
        ret

; ---- floating bus ----------------------------------------------------
; IN A,(C) started at FBX-6 .. FBX+17 (one per frame): the first that
; reads the first bitmap byte, and the 8 bytes from there.
sw_c:   ld hl,(MP+MP_FBX)
        ld a,h
        or l
        jp z,.skip
        ld b,ROW_FBUS
        ld a,'R'
        call pst
        call tb_begin
        ld hl,act_in
        ld (p_act),hl
        ld hl,pr_none
        ld (p_probe),hl
        ld hl,42
        ld (lact),hl
        ld hl,(MP+MP_PORT)
        ld (s_port),hl
        ld de,(MP+MP_FBX)
        call acc_setw
        ld de,26                ; 6 early; the IN is 20 T into act_in
        call acc_subw
        ld hl,tA
        call acc_st
        ld de,400
        call acc_addw
        ld hl,tP
        call acc_st
        ld de,(MP+MP_RA)
        call acc_setw
        ld hl,tR
        call acc_st
        call addsmp
        ld b,24
.a:     push bc
        call addsmp
        ld hl,tA
        call inc24
        ld hl,tP
        call inc24
        pop bc
        djnz .a
        call run_sweep
        ld hl,RES+3             ; the values of samples 1..24
        ld a,(MP+MP_FB0)
        ld c,a
        ld b,0
.f:     ld a,(hl)
        cp c
        jr z,.got
        inc hl
        inc hl
        inc b
        ld a,b
        cp 17
        jr c,.f
        ld hl,RES+3+12          ; not seen: show what FBX itself read
        ld b,6
.got:   ld a,b
        ld (a_p),a
        push hl
        ld hl,(MP+MP_FBX)
        ld de,-6
        add hl,de
        ld e,b
        ld d,0
        add hl,de
        ld (r_tfb),hl
        pop hl
        ld de,r_fbv
        ld b,8
.c:     ld a,(hl)
        ld (de),a
        inc hl
        inc hl
        inc de
        djnz .c
        ld a,'F'
        ld (r_st+2),a
        ld hl,s_bad
        ld (a_txt),hl
        ld hl,(MP+MP_FBP)       ; the bytes as expected
        ld de,r_fbv
        ld b,8
.k:     ld a,(de)
        cp (hl)
        jr nz,.show
        inc hl
        inc de
        djnz .k
        ld a,(a_p)              ; and at FBX (early) or FBX+1 (late)
        ld hl,s_early
        cp 6
        jr z,.ok
        ld hl,s_late
        cp 7
        jr nz,.show
.ok:    ld (a_txt),hl
        ld a,'P'
        ld (r_st+2),a
.show:  ld a,(r_st+2)
        ld b,ROW_FBUS
        call pst
        ld bc,ROW_FBUS*256+11
        call at
        ld hl,(r_tfb)
        call pdec16
        ld a,' '
        call pch
        ld hl,(a_txt)
        call pstr
        ld bc,(ROW_FBUS+1)*256+1
        call at
        ld hl,r_fbv
        ld b,8
.v:     ld a,(hl)
        call phex8
        ld a,' '
        call pch
        inc hl
        djnz .v
        ret
.skip:  ld a,'S'
        ld (r_st+2),a
        ld b,ROW_FBUS
        call pst
        ld bc,ROW_FBUS*256+11
        call at
        ld hl,s_nofb
        jp pstr

; ---- contention ------------------------------------------------------
; A read of $4000 whose memory cycle starts at cs-1 .. cs+8 (cs: the
; documented first contended T-state of an early machine), then windows
; ending at FL-8 .. FL+1: the number taken is 2 + the read's wait. The
; same with an uncontended read ($8000) first: the calibration.
sw_d:   ld b,ROW_CONT
        ld a,'R'
        call pst
        call tb_begin
        ld hl,act_rd
        ld (p_act),hl
        ld hl,pr_win
        ld (p_probe),hl
        ld hl,43
        ld (lact),hl
        ld hl,r_fl
        call acc_ld
        ld de,(MP+MP_RA)
        call acc_addw
        ld hl,tR
        call acc_st
        ld a,$80                ; the control: $8000 at cs
        ld (targ),a
        ld de,(MP+MP_CS)
        call acc_setw
        ld de,30
        call acc_subw
        ld hl,tA
        call acc_st
        call tp_first
        call addsmp
        ld b,10
.c:     push bc
        call addsmp
        ld hl,tP
        call inc24
        pop bc
        djnz .c
        ld a,$40                ; $4000 at cs-1 .. cs+8
        ld (targ),a
        ld de,(MP+MP_CS)
        call acc_setw
        ld de,31
        call acc_subw
        ld hl,tA
        call acc_st
        ld b,10
.p:     push bc
        call tp_first
        ld b,10
.w:     push bc
        call addsmp
        ld hl,tP
        call inc24
        pop bc
        djnz .w
        ld hl,tA
        call inc24
        pop bc
        djnz .p
        call run_sweep
        ld hl,RES+2
        ld b,10
        call scan
        ld a,(sc_n)
        ld (r_h0),a
        ld hl,RES+22
        ld de,r_d
        ld b,10
.q:     push bc
        push de
        ld b,10
        call scan
        pop de
        ld a,(r_h0)
        ld c,a
        ld a,(sc_n)
        sub c
        ld (de),a
        inc de
        pop bc
        djnz .q
        ld a,'F'
        ld (r_st+3),a
        ld hl,s_bad
        ld (a_txt),hl
        ld hl,(MP+MP_CSEQ)      ; early: the expected from cs-1
        inc hl
        ld de,r_d
        call cmp10
        ld hl,s_early
        jr z,.ok
        ld hl,(MP+MP_CSEQ)      ; late: one T-state later
        ld de,r_d
        call cmp10
        ld hl,s_late
        jr nz,.show
.ok:    ld (a_txt),hl
        ld a,(r_model)          ; calibrated (the Pentagon has nothing
        cp 3                    ; to lock its phase to: relative only)
        jr z,.pass
        ld a,(r_h0)
        cp 2
        jr nz,.show
.pass:  ld a,'P'
        ld (r_st+3),a
.show:  ld a,(r_st+3)
        ld b,ROW_CONT
        call pst
        ld bc,ROW_CONT*256+11
        call at
        ld hl,r_d               ; the first T-state with a wait
        ld b,0
.z:     ld a,(hl)
        or a
        jr nz,.cs
        inc hl
        inc b
        ld a,b
        cp 10
        jr c,.z
        ld hl,s_none
        call pstr
        jr .seq
.cs:    ld hl,(MP+MP_CS)
        dec hl
        ld e,b
        ld d,0
        add hl,de
        call pdec16
        ld a,' '
        call pch
        ld hl,(a_txt)
        call pstr
.seq:   ld bc,(ROW_CONT+1)*256+1
        call at
        ld hl,r_d
        ld b,10
.d:     ld a,(hl)
        cp 10
        jr c,.dg
        ld a,'?'-'0'
.dg:    add a,'0'
        call pch
        ld a,' '
        call pch
        inc hl
        djnz .d
        ret

tp_first:
        ld hl,r_fl
        call acc_ld
        ld de,42
        call acc_subw
        ld hl,tP
        jp acc_st

; =====================================================================
; EAR read-back: OUT 0, 8, 16, 24 to port $FE, then bit 6 of IN from it.
; Issue 3: 0011, Issue 2: 0111, +2A/+3: 0000.
t_ear:  ld b,ROW_EAR
        ld a,'R'
        call pst
        ld hl,ear_out
        ld c,0
        ld b,4
.l:     push bc
        ld a,(hl)
        out ($fe),a
        push hl
        ld hl,150               ; 3,600 T to settle
        call cdelay
        pop hl
        ld a,$ff
        in a,($fe)
        pop bc
        and $40
        add a,$c0               ; carry = bit 6
        rl c
        inc hl
        djnz .l
        xor a
        out ($fe),a
        ld a,c
        ld (r_ear),a
        ld a,(r_model)
        cp 2
        ld a,(r_ear)
        jr nz,.n2
        ld hl,s_noecho
        or a
        jr z,.pass
        jr .fail
.n2:    ld hl,s_issue3
        cp 3
        jr z,.pass
        ld hl,s_issue2
        cp 7
        jr z,.pass
.fail:  ld hl,s_bad
        ld a,'F'
        jr .show
.pass:  ld a,'P'
.show:  ld (r_st+4),a
        push hl
        ld b,ROW_EAR
        call pst
        ld bc,ROW_EAR*256+11
        call at
        pop hl
        call pstr
        ld a,' '
        call pch
        ld a,(r_ear)            ; its 4 bits, OUT 0's first
        rlca
        rlca
        rlca
        rlca
        ld c,a
        ld b,4
.b:     rlc c
        ld a,'0'
        adc a,0
        call pch
        djnz .b
        ret
ear_out: db $00,$08,$10,$18

; =====================================================================
; gx_clear_view under interrupts: the rows 64-191 of an 8 KB buffer at
; $C000 (screen layout) cleared with the frame interrupt arriving 2,000
; to 25,000 T after the call; the Kit's ISR and a hook that notes
; whether the interrupted SP was in the buffer (inside the PUSH loop).
; The view must be all zero, everything else unchanged, one interrupt.
t_clear:
        ld b,ROW_CLEAR
        ld a,'R'
        call pst
        ld a,$C0
        call gx_target
        ld hl,gx_view
        ld (hl),0
        inc hl
        ld (hl),64
        inc hl
        ld (hl),255
        inc hl
        ld (hl),191
        call clr_fill_all
        xor a
        ld (c_lost),a
        ld (c_bad),a
        ld (c_in),a
        ld (c_k),a
        ld hl,clr_hook
        ld (isr_hook+1),hl
        ld a,$C3
        ld (isr_hook),a
.loop:  xor a
        ld (c_insp),a
        halt
        ld a,(frames)
        ld (c_f0),a
        ld hl,r_fl              ; start 2,000 + 1,000 k T before the
        call acc_ld             ; interrupt (about)
        ld de,2400
        call acc_subw
        ld a,(c_k)
        or a
        jr z,.m2
        ld b,a
.m:     ld de,1000
        call acc_subw
        djnz .m
.m2:    ld hl,(acc)
        ld a,(acc+2)
        ld c,a
        call split
        push af
        call cdelay
        pop af
        call vdelay
        xor a
        call gx_clear_view
        ld de,6000              ; the interrupt: wait at most 5 frames
.w:     ld a,(frames)
        ld hl,c_f0
        sub (hl)
        jr nz,.g
        dec de
        ld a,d
        or e
        jr nz,.w
.g:     cp 1
        jr z,.one
        ld hl,c_lost
        inc (hl)
.one:   ld a,(c_insp)
        ld hl,c_in
        add a,(hl)
        ld (hl),a
        call clr_check
        jr z,.ok
        ld hl,c_bad
        inc (hl)
.ok:    call clr_fill_view
        ld hl,c_k
        inc (hl)
        ld a,(hl)
        cp CLR_RUNS
        jp c,.loop
        ld a,$C9
        ld (isr_hook),a
        ld a,$40
        call gx_target
        ld hl,gx_view+1         ; the whole screen again
        ld (hl),0
        ld a,'F'
        ld hl,c_lost
        ld b,(hl)
        inc hl
        ld c,(hl)               ; c_bad
        inc hl
        ld e,(hl)               ; c_in
        ld a,b
        or c
        ld a,'F'
        jr nz,.st
        ld a,e
        or a
        ld a,'F'
        jr z,.st
        ld a,'P'
.st:    ld (r_st+5),a
        ld b,ROW_CLEAR
        call pst
        ld bc,ROW_CLEAR*256+11
        call at
        ld a,(c_in)
        call pdec8
        ld hl,s_inpush
        call pstr
        ld a,(c_lost)
        call pdec8
        ld a,(c_bad)
        or a
        ret z
        ld hl,s_badbuf
        call pstr
        ld a,(c_bad)
        jp pdec8

; The ISR hook (inside kit_isr: 20 bytes of registers, the hook's call
; and the interrupt's return address above SP).
clr_hook:
        ld hl,24
        add hl,sp
        ld a,h
        cp $C0
        ret c
        cp $E0
        ret nc
        ld a,1
        ld (c_insp),a
        ret

clr_fill_all:
        ld hl,BUF
        ld b,$E0
        jr clr_fill
clr_fill_view:
        ld hl,$C800
        ld b,$D8
clr_fill:
        ld a,l
        add a,h
        xor $A5
        ld (hl),a
        inc hl
        ld a,h
        cp b
        jr nz,clr_fill
        ret

; clr_check: Z if $C800-$D7FF is zero and the rest holds the pattern.
clr_check:
        ld hl,BUF
.a:     ld a,l
        add a,h
        xor $A5
        cp (hl)
        ret nz
        inc hl
        ld a,h
        cp $C8
        jr nz,.a
.b:     ld a,(hl)
        or a
        ret nz
        inc hl
        ld a,h
        cp $D8
        jr nz,.b
.c:     ld a,l
        add a,h
        xor $A5
        cp (hl)
        ret nz
        inc hl
        ld a,h
        cp $E0
        jr nz,.c
        ret

; =====================================================================
; Interrupt-safe paging (128K): fr_page entered 296 down to 41 T before
; the interrupt, one T-state apart (256 samples of the engine; act_pg),
; while the Kit's ISR hook pages bank 3 in and out (as the Kit's rule
; says). Each time exactly one interrupt must come, and bank_port and
; the RAM at $C000 (a signature at $FFF0 in each bank) must be the bank
; asked for.
t_page: ld b,ROW_PAGE
        ld a,'R'
        call pst
        ld a,(machine)
        or a
        jp z,.skip
        ld hl,pg_banks6
        ld b,6
.s:     push bc
        ld a,(hl)
        push hl
        push af
        call page_c000
        pop af
        add a,$B0
        ld (SIG),a
        pop hl
        inc hl
        pop bc
        djnz .s
        xor a
        call page_c000
        xor a
        ld (pg_lost),a
        ld (pg_bad),a
        ld (pg_herr),a
        ld (pg_bank),a
        ld hl,pg_hook
        ld (isr_hook+1),hl
        ld a,$C3
        ld (isr_hook),a
        ld hl,r_fl              ; fr_page's call 296 T before the
        call acc_ld             ; interrupt, 88 T into act_pg
        ld de,296+88
        call acc_subw
        ld hl,tA
        call acc_st
        call pg_sweep           ; 128 entries
        call pg_sweep           ; and 128 more
        ld a,$C9
        ld (isr_hook),a
        xor a
        call page_c000
        ld a,(pg_herr)          ; the hook's wrong banks count as bad
        ld hl,pg_bad
        add a,(hl)
        ld (hl),a
        ld hl,pg_lost
        or (hl)
        ld a,'P'
        jr z,.st
        ld a,'F'
.st:    ld (r_st+6),a
        ld b,ROW_PAGE
        call pst
        ld bc,ROW_PAGE*256+11
        call at
        ld hl,s_pgx
        call pstr
        ld a,(pg_lost)
        call pdec8
        ld hl,s_pgbad
        call pstr
        ld a,(pg_bad)
        jp pdec8
.skip:  ld a,'S'
        ld (r_st+6),a
        ld b,ROW_PAGE
        call pst
        ld bc,ROW_PAGE*256+11
        call at
        ld hl,s_nopg
        jp pstr

; pg_sweep: 128 samples from tA on, one T-state apart, the banks asked
; for in turn 1, 4, 6, 7, 0; the realigning reads in the next frame.
pg_sweep:
        call tb_begin
        ld hl,act_pg
        ld (p_act),hl
        ld hl,pr_none
        ld (p_probe),hl
        ld hl,PG_LEN
        ld (lact),hl
        ld hl,r_fl
        call acc_ld
        ld de,(MP+MP_RA)
        call acc_addw
        ld hl,tR
        call acc_st
        ld a,1
        ld (targ),a
        call pg_tp
        call addsmp             ; the first sample sets the phase
        ld b,128
.a:     push bc
        ld a,(pg_bank)
        ld e,a
        ld d,0
        ld hl,pg_targets
        add hl,de
        ld a,(hl)
        ld (targ),a
        ld a,(pg_bank)
        inc a
        cp 5
        jr c,.b
        xor a
.b:     ld (pg_bank),a
        call pg_tp
        call addsmp
        ld hl,tA
        call inc24
        pop bc
        djnz .a
        jp run_sweep

; tP: the (unused) window routine 300 T after the action's planned end.
pg_tp:  ld hl,tA
        call acc_ld
        ld de,PG_LEN+300
        call acc_addw
        ld hl,tP
        jp acc_st

; act_pg: the engine's action for the paging test (interrupts on while
; fr_page runs; its interrupt goes to the Kit's ISR and the hook). Bank
; 0 at $C000 again at the end: the samples are there.
act_pg: ld hl,kit_isr           ; 10
        ld (VEC+1),hl           ; 16
        ld a,(frames)           ; 13
        ld (pg_f0),a            ; 13
        ld a,(ix+9)             ; 19  the bank asked for
        ld (pg_want),a          ; 13
        ei                      ; 4
.pg:    call fr_page            ; 88 T in
        ld hl,100               ; 2,427 T: the interrupt and its hook
        call cdelay             ; are over
        di
        ld a,(frames)
        ld hl,pg_f0
        sub (hl)
        cp 1
        jr z,.n1
        ld hl,pg_lost
        inc (hl)
.n1:    ld a,(bank_port)
        and 7
        ld hl,pg_want
        cp (hl)
        jr nz,.bad
        add a,$B0
        ld hl,SIG
        cp (hl)
        jr z,.ok
.bad:   ld hl,pg_bad
        inc (hl)
.ok:    xor a
        jp page_c000

pg_hook:
        ld a,3
        call fr_page
        ld d,a
        ld a,(SIG)
        cp $B3
        jr z,.ok
        ld hl,pg_herr
        inc (hl)
.ok:    ld a,d
        jp fr_page
pg_targets: db 1,4,6,7,0
pg_banks6:  db 0,1,3,4,6,7

; =====================================================================
; Sound (by ear): a falling beeper sweep, then an AY tone sweep where
; there is one.
t_sound:
        ld b,ROW_SOUND
        ld a,'R'
        call pst
        ld hl,300
.s:     ld b,3
.c:     ld a,$10
        out ($fe),a
        push hl
.d1:    dec hl
        ld a,h
        or l
        jr nz,.d1
        pop hl
        xor a
        out ($fe),a
        push hl
.d2:    dec hl
        ld a,h
        or l
        jr nz,.d2
        pop hl
        djnz .c
        ld de,-4
        add hl,de
        ld a,h
        or a
        jr nz,.s
        ld a,l
        cp 20
        jr nc,.s
        ld hl,s_beeper
        ld a,(r_model)
        dec a
        cp 3
        jr nc,.show             ; AY: 128K, +2A/+3, Pentagon
        ld a,7
        ld e,$3E                ; tone A only
        call ay
        ld a,8
        ld e,15
        call ay
        ld hl,800
.a:     ld a,0
        ld e,l
        call ay
        ld a,1
        ld e,h
        call ay
        halt
        ld de,-24
        add hl,de
        ld a,h
        or a
        jr nz,.a
        ld a,l
        cp 40
        jr nc,.a
        ld a,8
        ld e,0
        call ay
        ld hl,s_beepay
.show:  push hl
        ld b,ROW_SOUND
        ld a,'-'
        call pst
        ld bc,ROW_SOUND*256+11
        call at
        pop hl
        jp pstr

ay:     ld bc,$FFFD
        out (c),a
        ld b,$BF
        out (c),e
        ret

; =====================================================================
; The summary code: model, the seven tests' letters, a CRC of the
; measured values.
summary:
        ld hl,R_BLK
        ld de,R_END
        call crc16
        push hl
        ld bc,ROW_CODE*256
        call at
        ld hl,s_code
        call pstr
        ld hl,(MP+MP_CODE)
        call pstr
        ld a,'-'
        call pch
        ld hl,r_st
        ld b,7
.l:     ld a,(hl)
        call pch
        inc hl
        djnz .l
        ld a,'-'
        call pch
        pop hl
        call phex16
        ld hl,$5800+ROW_CODE*32
        ld b,32
.a:     ld (hl),$4F             ; bright white on blue
        inc hl
        djnz .a
        ld bc,20*256
        call at
        ld hl,s_photo1
        call pstr
        ld bc,21*256
        call at
        ld hl,s_photo2
        jp pstr

; =====================================================================
; The beam race, for ever: 8 bands of 4 lines in the top border, each a
; bar switched on 1 T-state later than the band above. The border
; changes in steps of 4 T (8 pixels), so the bars' left ends make a
; staircase whose steps fall on bands that depend on the timing to the
; T-state (README.md: compare with Ferrite's picture for your model).
t_beam: ld b,ROW_BEAM
        ld a,'-'
        call pst
        ld bc,ROW_BEAM*256+11
        call at
        ld hl,s_beam
        call pstr
        call tb_begin
        ld hl,act_beam
        ld (p_act),hl
        ld hl,pr_none
        ld (p_probe),hl
        ld hl,(MP+MP_LB)
        ld (lact),hl
        ld de,(MP+MP_BTA)
        call acc_setw
        ld hl,tA
        call acc_st
        ld de,(MP+MP_LB)
        call acc_addw
        ld de,300
        call acc_addw
        ld hl,tP
        call acc_st
        ld de,(MP+MP_RA)
        call acc_setw
        ld hl,tR
        call acc_st
        call addsmp
        ld hl,TAB
        ld (s_tp),hl
        ld hl,RES
        ld (s_rp),hl
        ld a,1
        ld (s_left),a
        xor a
        ld (s_dec),a            ; never done
        ld hl,0
        ld (s_step),hl          ; the same sample every frame
        ld hl,$4000
        ld (p_ra),hl
        jp sweep

; act_beam: 40 lines from here (8 bands: 4 lines with a bar, a gap line
; 1 T-state longer than a line), each exactly MP_LL T-states.
act_beam:
        ld iy,bm_cols           ; 14
        ld d,8                  ; 7
.band:  ld e,4                  ; 7
.line:  ld a,(iy+0)             ; 19
        out ($fe),a             ; 11  the bar
        nop                     ; 24
        nop
        nop
        nop
        nop
        nop
        xor a                   ; 4
        out ($fe),a             ; 11  black
        ld a,(MP+MP_PV)         ; 13
        call vdelay             ; 107 + LL - 203
        dec e                   ; 4
        jp nz,.line             ; 10
        ld a,(MP+MP_GV)         ; 13
        call vdelay             ; 107 + LL - 150
        inc iy                  ; 10
        dec d                   ; 4
        jp nz,.band             ; 10
        ret                     ; 10
bm_cols: db 6,5,6,5,6,5,6,5

; =====================================================================
; The sample engine. A sample (10 bytes at TAB): n1, v1, n2, v2, n3, v3
; (delays of 24 n + v T), the action's argument. From misr's first
; instruction (T e of frame k):
;   action at        e + 268 + 24 n1 + v1
;   window routine   action + its length + 241 + 24 n2 + v2
;                    (the window's NOP ends 34 T into it)
;   realign reads    window + 558 + 24 n3 + v3
; then HALT. Results: (window taken, A after the action) per sample.
; ---------------------------------------------------------------------

; tb_begin: start a list of samples.
tb_begin:
        ld hl,TAB
        ld (s_bp),hl
        xor a
        ld (s_cnt),a
        ld (targ),a
        ret

; addsmp: append the sample tA, tP, tR (T-states from the interrupt of
; the frame misr starts in), lact, targ.
addsmp: ld hl,tA
        call acc_ld
        ld de,(e_isr)
        call acc_subw
        ld de,268
        call acc_subw
        call emit
        ld hl,tP
        call acc_ld
        ld hl,tA
        call acc_sub
        ld de,(lact)
        call acc_subw
        ld de,241
        call acc_subw
        call emit
        ld hl,tR
        call acc_ld
        ld hl,tP
        call acc_sub
        ld de,558
        call acc_subw
        ld a,(tR)               ; 0-3 T more so that misr to HALT, tR - e
        ld hl,e_isr             ; + 32, is 3 mod 4: the HALT keeps its
        sub (hl)                ; phase without contention (Pentagon)
        ld b,a
        ld a,3
        sub b
        and 3
        call acc_adda
        call emit
        ld hl,(s_bp)
        ld a,(targ)
        ld (hl),a
        inc hl
        ld (s_bp),hl
        ld hl,s_cnt
        inc (hl)
        ret

; emit: acc (at least 48) as n (word), v (byte) at s_bp.
emit:   ld hl,(acc)
        ld a,(acc+2)
        ld c,a
        call split
        ex de,hl
        ld hl,(s_bp)
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld (hl),a
        inc hl
        ld (s_bp),hl
        ret

; split: C:HL = D (48 or more) -> HL = n, A = v: D = 24 n + v, v 24-47.
split:  xor a
        ld b,24
.l:     add hl,hl
        rl c
        rla
        cp 24
        jr c,.n
        sub 24
        inc l
.n:     djnz .l
        dec hl
        add a,24
        ret

; run_sweep: run the samples listed, one or more frames each.
run_sweep:
        ld hl,TAB
        ld (s_tp),hl
        ld hl,RES
        ld (s_rp),hl
        ld a,(s_cnt)
        ld (s_left),a
        ld a,1
        ld (s_dec),a
        ld hl,10
        ld (s_step),hl
        ld hl,$4000
        ld (p_ra),hl
sweep:  di
        ld (s_sp),sp
        ld hl,misr
        ld (VEC+1),hl
        xor a
        ld (s_hit),a
        ei
        halt
        jr $                    ; (the interrupt goes to misr)

misr:   ld sp,(s_sp)            ; 20
        ld ix,(s_tp)            ; 20
        ld l,(ix+0)             ; 19
        ld h,(ix+1)             ; 19
        call cdelay             ; 27 + 24 n1
        ld a,(ix+2)             ; 19
        call vdelay             ; 107 + v1
        ld hl,(p_act)           ; 16
        call jphl               ; 17 + 4: the action
        ld (s_val),a            ; 13
        ld l,(ix+3)             ; 19
        ld h,(ix+4)             ; 19
        call cdelay             ; 27 + 24 n2
        ld a,(ix+5)             ; 19
        call vdelay             ; 107 + v2
        ld hl,(p_probe)         ; 16
        call jphl               ; 17 + 4: the window, 146
        ld l,(ix+6)             ; 19
        ld h,(ix+7)             ; 19
        call cdelay             ; 27 + 24 n3
        ld a,(ix+8)             ; 19
        call vdelay             ; 107 + v3
        ld hl,(s_rp)            ; 16
        ld a,(s_hit)            ; 13
        ld (hl),a               ; 7
        inc l                   ; 4
        ld a,(s_val)            ; 13
        ld (hl),a               ; 7
        inc l                   ; 4
        ld (s_rp),hl            ; 16
        xor a                   ; 4
        ld (s_hit),a            ; 13
        ld bc,(s_step)          ; 20
        add ix,bc               ; 15
        ld (s_tp),ix            ; 20
        ld a,(s_left)           ; 13
        ld hl,s_dec             ; 10
        sub (hl)                ; 7
        ld (s_left),a           ; 13
        jp z,sw_done            ; 10
        ld hl,(p_ra)            ; 16
mis_ra: ld a,(hl)               ; 7 + wait: in line 20 of the picture,
        ld a,(hl)               ; contended reads end on the ULA's
        ld a,(hl)               ; 8 T cycle, whatever came before
        ld a,(hl)
        ei
        halt

sw_done:
        ld hl,kit_isr
        ld (VEC+1),hl
        ei
        ret

jphl:   jp (hl)

; ---- actions (ending with RET) ---------------------------------------
act_none:
        ret                     ; 10
act_in: ld bc,(s_port)          ; 20
dbg_in: in a,(c)                ; 12 (reads the bus at its 12th T-state)
        ret                     ; 10
act_rd: ld h,(ix+9)             ; 19
        ld l,0                  ; 7
dbg_rd: ld a,(hl)               ; 7 + wait (the read cycle 4 T in)
        ret                     ; 10

; ---- windows (146 T unless the interrupt is taken: the same then) ----
pr_win: ld hl,nested            ; 10
        ld (VEC+1),hl           ; 16
        ei                      ; 4
dbg_win: nop                    ; 4: the interrupt only at its end
        di                      ; 4
        rept 18
        nop
        endr
pr_back: ld hl,misr             ; 10
        ld (VEC+1),hl           ; 16
        ret                     ; 10
pr_none: ld hl,nested
        ld (VEC+1),hl
        nop
        nop
        di
        rept 18
        nop
        endr
        ld hl,misr
        ld (VEC+1),hl
        ret
; the window took the interrupt: 19 T acknowledge, 10 T the jump, 47 T
; here = the 76 T of DI and the NOPs
nested: pop hl                  ; 10
        ld hl,s_hit             ; 10
        inc (hl)                ; 11
        inc hl                  ; 6
        jp pr_back              ; 10

; ---- delays ------------------------------------------------------------
; cdelay: HL = n (1 or more): 27 + 24 n T with the call.
cdelay: dec hl
        ld a,h
        or l
        jp nz,cdelay
        ret

; vdelay: A = v (0-127): 107 + v T with the call. Into slide v & 3 at
; 31 - v / 4: v / 4 NOPs, a tail of 8 + (v & 3) T, RET.
vdelay: ld c,a                  ; 4
        and 3                   ; 7
        rrca                    ; 4
        rrca                    ; 4
        ld b,a                  ; 4
        ld a,c                  ; 4
        and $7C                 ; 7
        rrca                    ; 4
        rrca                    ; 4
        cpl                     ; 4
        and 31                  ; 7
        or b                    ; 4
        ld l,a                  ; 4
        ld h,HIGH vdp           ; 7
        jp (hl)                 ; 4

; ---- analysis helpers --------------------------------------------------
; scan: HL = a sample's result, B = samples: sc_first / sc_last (index of
; the first / last taken window, $FF none), sc_n taken. HL moves on.
scan:   xor a
        ld (sc_n),a
        ld (sc_i),a
        dec a
        ld (sc_first),a
        ld (sc_last),a
.l:     ld a,(hl)
        or a
        jr z,.n
        ld a,(sc_i)
        ld (sc_last),a
        ld a,(sc_first)
        inc a
        jr nz,.nf
        ld a,(sc_i)
        ld (sc_first),a
.nf:    ld a,(sc_n)
        inc a
        ld (sc_n),a
.n:     inc hl
        inc hl
        ld a,(sc_i)
        inc a
        ld (sc_i),a
        djnz .l
        ret

; cmp3 / cmp10: Z if the 3 / 10 bytes at HL and DE are the same.
cmp3:   ld b,3
        jr cmpn
cmp10:  ld b,10
cmpn:   ld a,(de)
        cp (hl)
        ret nz
        inc hl
        inc de
        djnz cmpn
        ret

; ---- 24-bit arithmetic on acc (HL preserved unless it is an input) -----
acc_ld: push hl
        ld de,acc
        ld bc,3
        ldir
        pop hl
        ret
acc_st: push hl
        ex de,hl
        ld hl,acc
        ld bc,3
        ldir
        pop hl
        ret
acc_add:
        push hl
        ld de,acc
        ld a,(de)
        add a,(hl)
        ld (de),a
        inc hl
        inc de
        ld a,(de)
        adc a,(hl)
        ld (de),a
        inc hl
        inc de
        ld a,(de)
        adc a,(hl)
        ld (de),a
        pop hl
        ret
acc_sub:
        push hl
        ld de,acc
        ld a,(de)
        sub (hl)
        ld (de),a
        inc hl
        inc de
        ld a,(de)
        sbc a,(hl)
        ld (de),a
        inc hl
        inc de
        ld a,(de)
        sbc a,(hl)
        ld (de),a
        pop hl
        ret
acc_setw:
        ld (acc),de
        xor a
        ld (acc+2),a
        ret
acc_adda:
        ld e,a
        ld d,0
acc_addw:
        ld hl,(acc)
        add hl,de
        ld (acc),hl
        ld a,(acc+2)
        adc a,0
        ld (acc+2),a
        ret
acc_subw:
        ld hl,(acc)
        or a
        sbc hl,de
        ld (acc),hl
        ld a,(acc+2)
        sbc a,0
        ld (acc+2),a
        ret
inc24:  inc (hl)
        ret nz
        inc hl
        inc (hl)
        ret nz
        inc hl
        inc (hl)
        ret

; crc16: CRC-16/CCITT ($1021, from $FFFF) of [HL, DE) -> HL.
crc16:  ex de,hl
        or a
        sbc hl,de
        ld b,h
        ld c,l
        ex de,hl
        ld de,$FFFF
.byte:  ld a,b
        or c
        jr z,.done
        ld a,(hl)
        xor d
        ld d,a
        push bc
        ld b,8
.bit:   sla e
        rl d
        jr nc,.nb
        ld a,d
        xor $10
        ld d,a
        ld a,e
        xor $21
        ld e,a
.nb:    djnz .bit
        pop bc
        inc hl
        dec bc
        jr .byte
.done:  ex de,hl
        ret

; =====================================================================
; Text with the ROM's font (copied to FONT).
cls:    ld hl,$4000
        ld de,$4001
        ld bc,6144
        ld (hl),0
        ldir
        ld (hl),$47             ; bright white on black
        ld bc,767
        ldir
        ret

; markers: the floating bus test's bytes in the top left corner (two
; bitmap bytes over the title's first letters and their attributes).
markers:
        ld a,$81
        ld ($4000),a
        ld a,$18
        ld ($4001),a
        ld a,$45
        ld ($5800),a
        ld a,$46
        ld ($5801),a
        ret

header: ld hl,$5800
        ld b,32
.a:     ld (hl),$46             ; the title in yellow
        inc hl
        djnz .a
        ld bc,0
        call at
        ld hl,s_title
        call pstr
        ld bc,$0100
        call at
        ld hl,s_kit
        call pstr
        ld hl,(r_kcrc)
        call phex16
        ld hl,s_build
        call pstr
        ld hl,(r_bcrc)
        call phex16
        ld hl,names
.n:     ld a,(hl)
        or a
        jr z,markers
        ld b,a
        ld c,0
        call at
        inc hl
        call pstr
        inc hl
        jr .n

; at: B = row, C = column.
at:     ld a,b
        ld (prow),a
        ld a,c
        ld (pcol),a
        ret

; pst: A = 'P' / 'F' / 'S' / 'R' (running) / '-': the status word in
; columns 6-9 of row B, coloured.
pst:    push af
        ld c,6
        call at
        pop af
        ld hl,w_pass
        ld e,$60                ; black on green
        cp 'P'
        jr z,.w
        ld hl,w_fail
        ld e,$57                ; white on red
        cp 'F'
        jr z,.w
        ld hl,w_skip
        ld e,$78                ; black on white
        cp 'S'
        jr z,.w
        ld hl,w_run
        ld e,$47
        cp 'R'
        jr z,.w
        ld hl,w_info
.w:     push de
        call pstr
        pop de
        ld a,(prow)
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        add hl,hl
        ld bc,$5800+6
        add hl,bc
        ld b,4
.c:     ld (hl),e
        inc hl
        djnz .c
        ret

pstr:   ld a,(hl)
        or a
        ret z
        call pch
        inc hl
        jr pstr

; pch: A = a character (32-127) at the print position, which moves on.
pch:    push hl
        push de
        push bc
        ld c,a
        ld a,(pcol)
        cp 32
        jr nc,.x
        ld a,c
        sub 32
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        ld de,FONT
        add hl,de
        ld a,(prow)
        ld b,a
        and $18
        or $40
        ld d,a
        ld a,b
        and 7
        rrca
        rrca
        rrca
        ld e,a
        ld a,(pcol)
        or e
        ld e,a
        ld b,8
.l:     ld a,(hl)
        ld (de),a
        inc hl
        inc d
        djnz .l
        ld hl,pcol
        inc (hl)
.x:     pop bc
        pop de
        pop hl
        ret

phex16: ld a,h
        call phex8
        ld a,l
phex8:  push af
        rrca
        rrca
        rrca
        rrca
        call .n
        pop af
.n:     and 15
        add a,'0'
        cp '9'+1
        jr c,.p
        add a,7
.p:     jp pch

pdec8:  ld l,a
        ld h,0
pdec16: ld (tmp),hl
        xor a
        ld (tmp+2),a
        ld hl,tmp
; pdec24: the 24-bit number at HL in decimal.
pdec24: push bc
        call acc_ld
        xor a
        ld (pz),a
        ld hl,pow10
        ld b,6
.d:     ld c,'0'
.s:     call acc_sub
        jr c,.u
        inc c
        jr .s
.u:     call acc_add
        ld a,c
        cp '0'
        jr nz,.p
        ld a,b
        dec a
        jr z,.p                 ; the last digit always
        ld a,(pz)
        or a
        jr z,.nx
.p:     ld a,c
        call pch
        ld a,1
        ld (pz),a
.nx:    inc hl
        inc hl
        inc hl
        djnz .d
        pop bc
        ret
pow10:  dw 100000 & $FFFF
        db 100000 >> 16
        dw 10000
        db 0
        dw 1000
        db 0
        dw 100
        db 0
        dw 10
        db 0
        dw 1
        db 0

; ---- text --------------------------------------------------------------
s_title: dz "FERRITE HARDWARE TEST"
s_kit:   dz "KIT 2 #"
s_build: dz "  BUILD #"
names:  db ROW_MODEL
        dz "MODEL"
        db ROW_FRAME
        dz "FRAME"
        db ROW_FBUS
        dz "FBUS"
        db ROW_CONT
        dz "CONT"
        db ROW_EAR
        dz "EAR"
        db ROW_CLEAR
        dz "CLEAR"
        db ROW_PAGE
        dz "PAGE"
        db ROW_SOUND
        dz "SOUND"
        db ROW_BEAM
        dz "BEAM"
        db 0
w_pass: dz "PASS"
w_fail: dz "FAIL"
w_skip: dz "SKIP"
w_run:  dz "...."
w_info: dz " -- "
s_noint: dz "no interrupts"
s_nopage: dz "no paging, port FF: "
s_spins: dz "spins bank 0/4: "
s_tint: dz " T  INT "
s_t:    dz " T"
s_isr:  dz "INT to ISR: T "
s_noedge: dz "no interrupt edge"
s_early: dz "early"
s_late: dz "late"
s_bad:  dz "unexpected"
s_none: dz "none"
s_nofb: dz "not on this model"
s_noecho: dz "no echo"
s_issue3: dz "issue 3"
s_issue2: dz "issue 2"
s_inpush: dz " in PUSH, lost "
s_badbuf: dz " bad "
s_pgx:  dz "256x lost "
s_pgbad: dz " bad "
s_nopg: dz "no paging"
s_beeper: dz "beeper"
s_beepay: dz "beeper, AY"
s_beam: dz "bars above: README"
s_code: dz "CODE "
s_photo1: dz "Photograph this screen with the"
s_photo2: dz "bars above it (see README.md)."

; ---- the models (fr_detect's answer 0-4), 32 bytes each ----------------
mparams:
; 0: 48K
        dw 69888 & $FFFF
        db 69888 >> 16
        dw 224
        db 32
        dw 14335
        dw 14336+2-11
        dw $FFFF
        dw ula_cseq
        dw fbp_ula
        dw n_48k
        dw c_48k
        dw 14335+20*224+40
        dw 14336-44*224-20
        db 224-203
        db 224-150
        dw 40*224+39
        db $81
        ds 3
; 1: 128K / +2
        dw 70908 & $FFFF
        db 70908 >> 16
        dw 228
        db 36
        dw 14361
        dw 14362+2-11
        dw $FFFF
        dw ula_cseq
        dw fbp_ula
        dw n_128
        dw c_128
        dw 14361+20*228+40
        dw 14362-44*228-20
        db 228-203
        db 228-150
        dw 40*228+39
        db $81
        ds 3
; 2: +2A / +3 (the gate array's floating bus: port $0FFD, from first
; pixel + 5, the last byte held, bit 0 set)
        dw 70908 & $FFFF
        db 70908 >> 16
        dw 228
        db 32
        dw 14361
        dw 14362+5-11
        dw $0FFD
        dw ga_cseq
        dw fbp_ga
        dw n_p2a
        dw c_p2a
        dw 14361+20*228+40
        dw 14362-44*228-20
        db 228-203
        db 228-150
        dw 40*228+39
        db $81
        ds 3
; 3: Pentagon 128 (no contention, no floating bus)
        dw 71680 & $FFFF
        db 71680 >> 16
        dw 224
        db 32
        dw 14335
        dw 0
        dw $FFFF
        dw zero_cseq
        dw fbp_ula
        dw n_pen
        dw c_pen
        dw 14335+20*224+40
        dw 17988-44*224-20
        db 224-203
        db 224-150
        dw 40*224+39
        db $81
        ds 3
; 4: Timex TC2048 (port $FF is the SCLD)
        dw 69888 & $FFFF
        db 69888 >> 16
        dw 224
        db 32
        dw 14335
        dw 0
        dw $FFFF
        dw ula_cseq
        dw fbp_ula
        dw n_tc
        dw c_tc
        dw 14335+20*224+40
        dw 14336-44*224-20
        db 224-203
        db 224-150
        dw 40*224+39
        db $81
        ds 3

; the wait of a read starting at cs-2 .. cs+8
ula_cseq:  db 0,0,6,5,4,3,2,1,0,0,6
ga_cseq:   db 0,0,1,0,7,6,5,4,3,2,1
zero_cseq: db 0,0,0,0,0,0,0,0,0,0,0
; the floating bus from the first byte: bitmap, attribute, bitmap,
; attribute, idle (ULA: $FF; gate array: the last byte, bit 0 set)
fbp_ula: db $81,$45,$18,$46,$FF,$FF,$FF,$FF
fbp_ga:  db $81,$45,$19,$47,$47,$47,$47,$47

n_48k:  dz "48K"
n_128:  dz "128K / +2"
n_p2a:  dz "+2A / +3"
n_pen:  dz "Pentagon 128"
n_tc:   dz "TC2048"
c_48k:  dz "48K"
c_128:  dz "128"
c_p2a:  dz "2A3"
c_pen:  dz "PEN"
c_tc:   dz "TC2"

; ---- vdelay's slides (a page) ------------------------------------------
        align 256
vdp:
        rept 31
        nop
        endr
        nop                     ; v & 3 = 0: 8 T
        nop
        ret
        ds vdp+64-$
        rept 31
        nop
        endr
        ld a,i                  ; 1: 9 T
        ret
        ds vdp+128-$
        rept 31
        nop
        endr
        jp vdp+128+34           ; 2: 10 T
        ret
        ds vdp+192-$
        rept 31
        nop
        endr
        ld a,0                  ; 3: 11 T
        nop
        ret

; =====================================================================
; The Kit (called, never changed).
kit_begin:
        include "../kit/core.asm"
        include "../kit/frame.asm"
        include "../kit/pixel.asm"
kit_end:

; =====================================================================
; Attached hardware (S2.1): the AY, a second AY (TurboSound), ULAplus,
; DivMMC, the Kempston mouse and the CPU's speed. Probed after the
; summary code, which none of this changes, and shown on rows 16-17
; with a short code of their own on row 19 (README.md, "Attached
; hardware"). All of it comes after the Kit, so the Kit's code (and its
; CRC on the screen) stays where it was. Every probe is safe without the device: reads of ports
; nothing else answers, the AY's and ULAplus's own registers (left as
; they were found: tone 0, the palette off), and two writes to port $E3
; (README.md says what else decodes it and why that is harmless).
t_hw:
        call hw_ay_probe
        ld (hw_ay),a
        or a
        call nz,hw_ts_probe
        call hw_ula_probe
        call hw_div_probe
        call hw_mouse_probe
        call hw_cpu_probe
        call hw_show
        jp t_beam

; ---- the AY ------------------------------------------------------------
; As the Kit's snd_ay48: R0 and R2 (all 8 bits read back) written $5A and
; $A5, then swapped, each read back 10 times 37 T apart. Without an AY,
; IN $FFFD reads the floating bus ($FF in every line's blanking, so 10
; reads over more than a line never all match) or $FF. Both left 0.
; A = 1 if an AY answers (a 128K's own, or one on a 48K), else 0.
hw_ay_probe:
        di
        ld hl,$5AA5
        call .pair
        jr nz,.no
        ld hl,$A55A
        call .pair
        jr nz,.no
        ld hl,0
        call .pair
        ld a,1
        ei
        ret
.no:    ld hl,0
        call .pair
        xor a
        ei
        ret
; R0 = H, R2 = L, each read back 10 times: Z if every read matched.
.pair:  ld bc,$FFFD
        xor a
        out (c),a               ; R0
        ld b,$BF
        out (c),h
        ld b,$FF
        ld a,2
        out (c),a               ; R2
        ld b,$BF
        out (c),l
        ld b,$FF
        xor a
        out (c),a               ; R0 again
        ld e,h
        call hw_read10
        ret nz
        ld a,2
        out (c),a               ; R2
        ld e,l
; hw_read10: port BC read 10 times, 37 T apart: Z if every read was E.
hw_read10:
        ld d,10
.r:     in a,(c)                ; 12
        cp e                    ; 4
        ret nz                  ; 5
        dec d                   ; 4
        jr nz,.r                ; 12
        ret

; ---- a second AY (TurboSound) ----------------------------------------
; As the Kit's ts_init: chip 0 ($FF to $FFFD) R0 = $A5, chip 1 ($FE)
; R0 = $5A, chip 0 again: R0 still $A5 only if the $5A went to another
; chip. A lone AY takes $FF / $FE as a register number it does not have
; (no write follows them) and the $5A in its R0. Both R0 left 0, chip 0
; selected. hw_ay = 2 with two.
hw_ts_probe:
        di
        ld bc,$FFFD
        ld a,$FF
        out (c),a               ; chip 0
        xor a
        out (c),a               ; R0
        ld b,$BF
        ld a,$A5
        out (c),a
        ld b,$FF
        ld a,$FE
        out (c),a               ; chip 1
        xor a
        out (c),a
        ld b,$BF
        ld a,$5A
        out (c),a
        ld b,$FF
        ld a,$FF
        out (c),a               ; chip 0
        xor a
        out (c),a
        ld e,$A5
        call hw_read10
        push af
        ld a,$FE                ; chip 1's R0 = 0, then chip 0's
        out (c),a
        xor a
        out (c),a
        ld b,$BF
        out (c),a
        ld b,$FF
        ld a,$FF
        out (c),a
        xor a
        out (c),a
        ld b,$BF
        out (c),a
        pop af
        ei
        ret nz
        ld a,2
        ld (hw_ay),a
        ret

; ---- ULAplus -----------------------------------------------------------
; The mode register (group $40 at $BF3B, data at $FF3B) written 0, 1, 0,
; bit 0 read back 10 times 44 T apart after each, in the top border.
; Without ULAplus $FF3B reads the floating bus or $FF: an $FF in every
; line's blanking, so never ten 0s. The mode is left off (the palette
; is on for about 500 T of one frame's top border).
hw_ula_probe:
        halt
        di
        ld l,0
        call .mode
        jr nz,.no
        inc l
        call .mode
        jr nz,.no
        dec l
        call .mode
        jr nz,.no
        ld a,1
        jr .done
.no:    ld l,0
        call .mode
        xor a
.done:  ld (hw_ula),a
        ei
        ret
; the mode = L, read back 10 times: Z if bit 0 was L's each time
.mode:  ld bc,$BF3B
        ld a,$40
        out (c),a
        ld b,$FF
        out (c),l
        ld d,10
.r:     in a,(c)                ; 12
        xor l                   ; 4
        and 1                   ; 7
        ret nz                  ; 5
        dec d                   ; 4
        jr nz,.r                ; 12
        ret

; ---- DivMMC ------------------------------------------------------------
; Port $E3 (write only) bit 7, CONMEM, maps the DivMMC's EEPROM at
; $0000-$1FFF and a bank of its RAM at $2000-$3FFF. A CRC of $0000-$00FF
; without and with CONMEM: different, a DivMMC (or a DivIDE: the same
; register) answered. Only reads of the ROM area, no fetches below $4000
; (no automap), interrupts off. Bit 6 (MAPRAM, which only a power-off
; clears) is never set; bit 2 (bank 4) is, as a ZX Printer decoding the
; port reads it as "motor off"; the interface is left unmapped.
hw_div_probe:
        di
        ld a,$04
        out ($E3),a             ; unmapped
        ld hl,0
        ld de,$100
        call crc16              ; the Spectrum's ROM
        ld (hw_crc0),hl
        ld a,$84
        out ($E3),a             ; CONMEM
        ld hl,0
        ld de,$100
        call crc16              ; the DivMMC's EEPROM, if there is one
        ld a,$04
        out ($E3),a             ; unmapped again
        ei
        ld de,(hw_crc0)
        or a
        sbc hl,de
        ld a,0
        jr z,.n
        inc a
.n:     ld (hw_div),a
        ret

; ---- the Kempston mouse ------------------------------------------------
; In 8 frames, each 7,000 T further into the frame than the last (the
; border, then the picture): X ($FBDF), Y ($FFDF) and the buttons ($FADF)
; each read 10 times 37 T apart. A mouse holds still over 370 T; the
; floating bus does not (an $FF in every line's blanking) and a port
; nothing answers reads $FF. A good frame: all three steady, not
; X = Y = $FF, and a button bit (0-2, active low) set: a Kempston
; joystick decoding only A5 answers $xxDF too, with 0 there at rest.
; A mouse: 6 good frames of 8 (a move during the reads spoils one).
hw_mouse_probe:
        xor a
        ld (hw_good),a
        ld a,8
        ld (hw_k),a
.f:     halt
        ld a,(hw_k)
        neg
        add a,8
        jr z,.go
        ld d,a
.w1:    ld bc,269               ; 7,000 T
.w2:    dec bc
        ld a,b
        or c
        jr nz,.w2
        dec d
        jr nz,.w1
.go:    call .one
        jr nz,.nx
        ld hl,hw_good
        inc (hl)
.nx:    ld hl,hw_k
        dec (hl)
        jr nz,.f
        ld a,(hw_good)
        cp 6
        ld a,0
        jr c,.n
        inc a
.n:     ld (hw_ms),a
        ret
; Z: a good frame
.one:   di
        ld bc,$FBDF
        call .same              ; X
        jr nz,.x
        ld h,a
        ld b,$FF
        call .same              ; Y
        jr nz,.x
        ld l,a
        ld b,$FA
        call .same              ; the buttons
        jr nz,.x
        and 7
        jr z,.no                ; a joystick at rest
        ld a,h
        and l
        inc a
        jr z,.no                ; X = Y = $FF: nothing there
        xor a
        jr .x
.no:    inc a
.x:     ei
        ret
; port BC read 10 times: Z and A = the value if all equal
.same:  in e,(c)
        ld d,9
.r:     in a,(c)                ; 12
        cp e                    ; 4
        ret nz                  ; 5
        dec d                   ; 4
        jr nz,.r                ; 12
        ld a,e
        ret

; ---- the CPU's speed ---------------------------------------------------
; Spins of 24 T (in uncontended RAM, reading nothing contended) from one
; interrupt to the next, against the spins a 3.5 MHz Spectrum of this
; model makes (cpu_s1: about its frame less the interrupt's 93 T, over
; 24), as the Kit's tg_check does. A faster CPU (an accelerator board, a
; turbo clone, an emulator at 2x) makes more in the same 50 Hz frame.
; hw_mhz = 35 x spins / cpu_s1 (rounded; spins counted up to 393,216),
; hw_cpu = that in multiples of 3.5 MHz (rounded, at most 9).
hw_cpu_probe:
        di
        ld (s_sp),sp
        ld hl,.isr0
        ld (VEC+1),hl
        ei
        halt
        jr $
.isr0:  ld sp,(s_sp)            ; 20 (an interrupt: from here)
        ld hl,.isr1             ; 10
        ld (VEC+1),hl           ; 16
        ld hl,0                 ; 10
        ld e,l                  ; 4
        ei                      ; 4
.s:     inc hl                  ; 6
        ld a,h                  ; 4
        or l                    ; 4
        jp nz,.s                ; 10
        inc e                   ; (every 65,536 spins)
        jp .s
.isr1:  ld sp,(s_sp)            ; the next interrupt
        ld (hw_spins),hl
        ld a,e
        cp 6
        jr c,.k
        ld hl,0                 ; 393,216 at most
        ld (hw_spins),hl
        ld a,6
.k:     ld (hw_spins+2),a
        ld hl,kit_isr
        ld (VEC+1),hl
        ei
        ld hl,0                 ; acc = 35 x spins
        ld (acc),hl
        xor a
        ld (acc+2),a
        ld b,35
.m:     ld hl,hw_spins
        call acc_add
        djnz .m
        ld a,(r_model)
        add a,a
        ld l,a
        ld h,0
        ld de,cpu_s1
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)               ; DE = this model's spins at 3.5 MHz
        push de
        srl d
        rr e
        call acc_addw           ; (rounded)
        pop de
        ld bc,0
.d:     call acc_subw
        jr c,.dn
        inc bc
        jr .d
.dn:    ld (hw_mhz),bc
        ld h,b
        ld l,c
        ld de,17
        add hl,de
        ld de,35
        xor a
.q:     or a
        sbc hl,de
        jr c,.qd
        inc a
        cp 9
        jr c,.q
.qd:    ld (hw_cpu),a
        ret

; ---- the lines -----------------------------------------------------------
hw_show:
        ld bc,ROW_HW*256
        call at
        ld hl,s_ay
        call pstr
        ld a,(hw_ay)
        add a,'0'
        call pch
        ld bc,ROW_HW*256+6
        call at
        ld hl,s_ula
        call pstr
        ld a,(hw_ula)
        call pyes
        ld bc,ROW_HW*256+15
        call at
        ld hl,s_div
        call pstr
        ld a,(hw_div)
        call pyes
        ld bc,ROW_HW*256+23
        call at
        ld hl,s_mouse
        call pstr
        ld a,(hw_ms)
        call pyes
        ld bc,ROW_CPU*256
        call at
        ld hl,s_cpu
        call pstr
        ld hl,(hw_mhz)
        call div10
        push af
        call pdec16
        ld a,'.'
        call pch
        pop af
        add a,'0'
        call pch
        ld hl,s_mhz
        call pstr
        ld hl,hw_spins
        call pdec24
        ld hl,s_hwspins
        call pstr
; the code: a letter and a digit for each, then a check digit
        ld hl,hw_fields
        ld de,hw_txt
        ld b,5
.t:     ld a,(hl)
        ld (de),a
        inc hl
        inc de
        push hl
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ld a,(hl)
        add a,'0'
        ld (de),a
        inc de
        pop hl
        inc hl
        inc hl
        djnz .t
        xor a
        ld (de),a
        ld bc,ROW_HWCODE*256
        call at
        ld hl,s_hw
        call pstr
        ld hl,hw_txt
        call pstr
        ld a,'-'
        call pch
        ld hl,hw_txt
        ld de,hw_txt+10
        call crc16              ; the check digit: the CRC's four
        ld a,h                  ; nibbles XORed
        xor l
        ld b,a
        rrca
        rrca
        rrca
        rrca
        xor b
        call phex8.n
        ld hl,$5800+ROW_HWCODE*32
        ld b,32
.a:     ld (hl),$4F             ; bright white on blue, as the CODE line
        inc hl
        djnz .a
        ret

; pyes: "yes" if A, else "no".
pyes:   ld hl,s_no
        or a
        jr z,.p
        ld hl,s_yes
.p:     jp pstr

; div10: HL = HL / 10, A = the remainder.
div10:  ld b,16
        xor a
.l:     add hl,hl
        rla
        cp 10
        jr c,.n
        sub 10
        inc l
.n:     djnz .l
        ret

hw_fields:
        db 'A'
        dw hw_ay
        db 'U'
        dw hw_ula
        db 'D'
        dw hw_div
        db 'M'
        dw hw_ms
        db 'C'
        dw hw_cpu
; spins at 3.5 MHz by fr_detect's answer: 48K, 128K / +2, +2A / +3,
; Pentagon, TC2048 (Ferrite's counts: about (frame - 93) / 24; the 48K
; makes 2908 or 2909 with where the HALT ended). A turbo CPU can make
; fr_detect name another model: the MHz are then up to 2.5 % off.
cpu_s1: dw 2908, 2951, 2951, 2983, 2908
s_ay:   dz "AY "
s_ula:  dz "ULA+ "
s_div:  dz "DIV "
s_mouse: dz "MOUSE "
s_yes:  dz "yes"
s_no:   dz "no"
s_cpu:  dz "CPU   "
s_mhz:  dz " MHz  "
s_hwspins: dz " spins"
s_hw:   dz "HW "

prog_end:
        assert prog_end <= GX_TAB
        end start
