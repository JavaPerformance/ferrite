; =====================================================================
; Ferrite Game Kit 5 - scene (scn_): a game as scenes (title, menu,
; play, hi-score entry...), each an init routine and a frame routine in
; a table, run by one main loop at fr_'s pace with the pause key; and
; the transitions between them, an attribute fade and a wipe.
;
;   scenes:                     ; a scene record each (struct scene)
;       dw title_init, title_frame, 0
;       db 0, 1                 ; flags, the most elapsed frames
;       dw play_init, play_frame, 0
;       db SCN_PAUSE|SCN_INPUT, 3
;
;       ld hl,scenes
;       call scn_init
;       xor a
;       call scn_go             ; the first scene
;       jp scn_run              ; for ever: switch, fr_update, frame
;
; scn_run, every update: a scene asked for with scn_go starts (the old
; one's leave routine, the new one's init, the frame clock restarted:
; a slow init is not a run of overruns); fr_update (the scene's cap);
; with SCN_INPUT, rec_step (read_input, or the replay's controls: see
; replay.asm); with SCN_PAUSE, the pause key (scn_pause_key, H at
; first) pauses until the next key; then the frame routine with A =
; the elapsed frames. A scene routine may change every register, and
; may call scn_go (the switch happens before the next update).
;
; The 128K's double buffer: a scene that draws through fr_begin/db_end
; (a game) draws on the hidden screen as usual. Menus and other still
; screens draw straight onto screen 0: their init calls scn_single
; (shows screen 0, draws there); the next game's init draws its screen
; and copies it to screen 1 (kit_copy_screen) before its first frame.
;
;@ module scene uses core input frame replay
;@ reserve SCN_FADE 256 page any
;@ reserve SCN_VARS 16 any
; =====================================================================

; A scene's routines (0 in the record: none). init and leave:
;@ callback scn_fn()
;@   clobbers all
; frame, A = the elapsed frames (fr_update's, or the replay's):
;@ callback scn_frame_fn(A=elapsed:u8)
;@   clobbers all

;@ struct scene 8
;@   field init:fn<scn_fn> @0
;@   field frame:fn<scn_frame_fn> @2
;@   field leave:fn<scn_fn> @4
;@   field flags:u8 @6
;@   field cap:u8 @7

;@ const SCN_PAUSE flag
;@ const SCN_INPUT flag
;@ const SCN_NONE
SCN_PAUSE   equ 1       ; the pause key pauses this scene
SCN_INPUT   equ 2       ; scn_run reads the controls (rec_step) each update
SCN_NONE    equ $FF     ; scn_now before the first scene

;@ var scn_now:u8 readonly by scn_run
;@ var scn_ticks:u16 readonly by scn_run
;@ var scn_pause_key:u8
scn_tab     equ SCN_VARS+0      ; word: the scene table
scn_cur     equ SCN_VARS+2      ; word: the current scene's record
scn_now     equ SCN_VARS+4      ; the current scene
scn_next    equ SCN_VARS+5      ; the scene asked for (SCN_NONE: none)
scn_ticks   equ SCN_VARS+6      ; word: updates since the scene started
scn_pause_key equ SCN_VARS+8    ; key code (input.asm) of the pause key
scn_el      equ SCN_VARS+9      ; this update's elapsed frames
scn_colour  equ SCN_VARS+10     ; scn_wipe's colour
scn_flags   equ SCN_VARS+11     ; the current scene's flags, cap, frame
scn_cap     equ SCN_VARS+12     ; (copied from its record at the switch)
scn_frame   equ SCN_VARS+13     ; word

; ---------------------------------------------------------------------
; scn_init: the scene table (scene records, scene 0 first); no scene
; yet; the pause key H; the fade table. Call once, after fr_init.
;@ scn_init(HL=table:ptr<const scene>)
;@   clobbers AF C HL
;@   cost 20036
; ---------------------------------------------------------------------
scn_init:
        ld (scn_tab),hl
        ld (scn_cur),hl
        ld a,SCN_NONE
        ld (scn_now),a
        ld (scn_next),a
        ld a,34                 ; KEY_H
        ld (scn_pause_key),a
        ; the fade table: ink and paper one step darker (not below 0),
        ; bright and flash off
        ld hl,SCN_FADE
.t:     ld a,l
        and 7
        jr z,.i
        dec a
.i:     ld c,a                  ; C = ink
        ld a,l
        and $38
        jr z,.p
        sub 8
.p:     or c
        ld (hl),a
        inc l
        jr nz,.t
        ret

; ---------------------------------------------------------------------
; scn_go: start scene A (its number in the table) at the next update:
; scn_run calls the current scene's leave routine and the new one's
; init first. (Before scn_run: the scene it starts with.)
;@ scn_go(A=scene:u8)
;@   cost 23
; ---------------------------------------------------------------------
scn_go:
        ld (scn_next),a
        ret

; ---------------------------------------------------------------------
; scn_run: the main loop, for ever (see the top of this file).
;@ scn_run()
;@   noreturn
;@   stack 8+
;@   requires the scene table and the frame clock set up, a first scene asked for
; ---------------------------------------------------------------------
scn_run:
.loop:  ld a,(scn_next)
        cp SCN_NONE
        call nz,scn2_switch
        ld a,(scn_cap)
        call fr_update          ; A = elapsed
        ld hl,scn_flags
        bit 1,(hl)              ; SCN_INPUT
        call nz,rec_step        ; the controls (or the replay's), A = elapsed
        ld (scn_el),a
        ld hl,(scn_ticks)
        inc hl
        ld (scn_ticks),hl
        ld a,(scn_flags)
        rrca                    ; SCN_PAUSE
        jr nc,.np
        ld a,(scn_pause_key)
        call key_bits           ; D = the half-row, E = the bit
        ld a,d
        in a,($FE)
        cpl
        and e
        call nz,scn_pause
.np:    ld hl,(scn_frame)
        ld a,h
        or l
        jr z,.loop              ; (no frame routine)
        ld a,(scn_el)
        call scn2_frame         ; the frame routine
        jr .loop

; scn2_frame: the frame routine at HL, A = elapsed. scn2_fn: the
; routine at HL (an init or leave routine, the front end's title).
; (Small routines of their own: a patched call keeps what holds it.)
;@ scn2_frame(HL=routine:ptr, A=elapsed:u8)
;@   internal
;@   clobbers all
;@   stack 2+
;@ patch scn2_frame.c -> scn_frame_fn
scn2_frame:
        ld (.c+1),hl
.c:     call 0                  ; (patched)
        ret

;@ scn2_fn(HL=routine:ptr)
;@   internal
;@   clobbers all
;@   stack 2+
;@ patch scn2_fn.c -> scn_fn
scn2_fn:
        ld (.c+1),hl
.c:     call 0                  ; (patched)
        ret

; scn2_switch: the scene asked for starts: the old one's leave, the new
; one's init, the clock restarted.
;@ scn2_switch()
;@   internal
;@   clobbers all
;@   stack 4+
scn2_switch:
        ld a,(scn_now)
        cp SCN_NONE
        jr z,.new
        ld hl,(scn_cur)         ; leave
        ld de,4
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        or h
        jr z,.new
        call scn2_fn            ; leave
.new:   ld a,(scn_next)
        ld (scn_now),a
        ld l,a
        ld h,0
        add hl,hl
        add hl,hl
        add hl,hl
        ld de,(scn_tab)
        add hl,de
        ld (scn_cur),hl
        ld a,SCN_NONE
        ld (scn_next),a
        ld de,0
        ld (scn_ticks),de
        push hl                 ; the frame routine, flags and cap, kept
        inc hl                  ; for scn_run
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld (scn_frame),de
        inc hl
        inc hl
        inc hl
        ld a,(hl)
        ld (scn_flags),a
        inc hl
        ld a,(hl)
        ld (scn_cap),a
        pop hl
        ld a,(hl)               ; init
        inc hl
        ld h,(hl)
        ld l,a
        or h
        jr z,.clock
        call scn2_fn            ; init
.clock: ld a,(frames)           ; the frame clock starts again
        ld (fr_last),a
        ret

; ---------------------------------------------------------------------
; scn_sync: wait for the next frame as frame_sync does (idle_hook while
; waiting), for the front end's waits (fades, wipes, the pause, a key):
; not counted in `overruns` (they are no game updates late), and the
; frame clock starts again from that frame (fr_update's next update is
; one frame on: a fade in a scene's frame routine is no overrun either).
;@ scn_sync()
;@   clobbers AF BC DE HL
;@   stack 2+
;@   requires interrupts on
; ---------------------------------------------------------------------
scn_sync:
        ld a,(frames)           ; (an interrupt after this: no wait)
        ld (last_frame),a
.w:     call idle_hook          ; HALT, or the beeper idle loop
        ld hl,frames
        ld a,(last_frame)
        cp (hl)
        jr z,.w
        ld a,(hl)
        ld (last_frame),a
        ld (fr_last),a
        ret

; ---------------------------------------------------------------------
; scn_pause: wait for every key to go up, then for a key (or fire),
; then for it to go up again; the frame clock starts again (the pause
; is not a run of overruns). scn_run calls it for the pause key.
;@ scn_pause()
;@   clobbers AF BC DE HL
;@   stack 6+
;@   requires interrupts on
; ---------------------------------------------------------------------
scn_pause:
        call scn2_release
.k:     call scn_sync
        call any_key
        jr z,.k
        call scn2_release
        ld a,(frames)
        ld (fr_last),a
        ret

; scn2_release: wait (frame by frame) until no key is down and no fire.
;@ scn2_release()
;@   internal
;@   clobbers AF BC DE HL
;@   stack 4+
scn2_release:
        call scn_sync
        call any_key
        jr nz,scn2_release
        ret

; ---------------------------------------------------------------------
; scn_single: still screens on the 128K's double buffer: show screen 0
; and draw on it (scr_hi = $40, bank 0 at $C000), screen 1 drawn next
; (waits for one flip if screen 1 was showing). On a 48K, or without
; db_on, just scr_hi = $40.
;@ scn_single()
;@   clobbers AF
;@   cost 70..1500000
;@   stack 2
;@   requires interrupts on, fr_init called
; ---------------------------------------------------------------------
scn_single:
        ld a,(db_on)
        or a
        jr z,.s
.w:     ld a,(flip_req)         ; a flip on its way: let it happen
        or a
        jr nz,.w
        ld a,(draw_buf)         ; 0: screen 1 is showing
        or a
        jr nz,.s
        inc a                   ; ask for a flip: screen 0 shows
        ld (flip_req),a
.w2:    ld a,(flip_req)
        or a
        jr nz,.w2
.s:     ld a,$40
        ld (scr_hi),a
        xor a
        jp page_c000

; ---------------------------------------------------------------------
; scn_fade: one step of a fade to black: every attribute's ink and
; paper one step darker, bright and flash off (through the table made
; by scn_init); 8 steps make the screen black. Both screens when double
; buffered.
;@ scn_fade()
;@   clobbers AF BC DE HL
;@   cost 21840 + ~22200 per back_screen
;@   stack 4
; ---------------------------------------------------------------------
scn_fade:
        ld h,$58
        call scn2_fade
        ld a,(db_on)
        or a
        ret z
        ld a,7
        call page_c000
        ld h,$D8
        call scn2_fade
        xor a
        jp page_c000

; scn2_fade: the 768 attributes from H*256 through the fade table.
;@ scn2_fade(H=page:u8)
;@   internal
;@   clobbers AF BC DE HL
;@   cost 21788
scn2_fade:
        ld l,0
        ld d,SCN_FADE/256
        ld c,3
.p:     ld b,64
.f:     ld e,(hl)
        ld a,(de)
        ld (hl),a
        inc l
        ld e,(hl)
        ld a,(de)
        ld (hl),a
        inc l
        ld e,(hl)
        ld a,(de)
        ld (hl),a
        inc l
        ld e,(hl)
        ld a,(de)
        ld (hl),a
        inc l
        djnz .f
        inc h
        dec c
        jr nz,.p
        ret

; ---------------------------------------------------------------------
; scn_fade_out: the 8 steps of scn_fade, one a frame (8 frames).
;@ scn_fade_out()
;@   clobbers AF B DE HL
;@   stack 8+
;@   requires interrupts on
; ---------------------------------------------------------------------
scn_fade_out:
        ld b,8
.s:     push bc
        call scn_sync
        call scn_fade
        pop bc
        djnz .s
        ret

; ---------------------------------------------------------------------
; scn_wipe: clear the screen to colour from left to right, 4 columns a
; frame (8 frames): pixels off, attributes colour. Both screens when
; double buffered (bank 0 paged at the end).
;@ scn_wipe(A=colour:u8)
;@   clobbers AF BC DE HL
;@   stack 6+
;@   requires interrupts on
; ---------------------------------------------------------------------
scn_wipe:
        ld (scn_colour),a
        ld c,0
.s:     push bc
        call scn_sync
        pop bc
        ld d,$40
        call scn2_wipe
        ld a,(db_on)
        or a
        jr z,.n
        ld a,7
        push bc
        call page_c000
        pop bc
        ld d,$C0
        call scn2_wipe
        xor a
        push bc
        call page_c000
        pop bc
.n:     ld a,c
        add a,4
        ld c,a
        cp 32
        jr nz,.s
        ret

; scn2_wipe: columns C to C+3 of the screen at D*256 cleared to
; scn_colour.
;@ scn2_wipe(C=col:u8, D=page:u8)
;@   internal
;@   clobbers AF B E HL
;@   cost 17553
;@   stack 4
scn2_wipe:
        ld l,c
        ld h,d
        ld b,24
.row:   push bc
        push hl
        ld b,8
        xor a
.line:  ld (hl),a
        inc l
        ld (hl),a
        inc l
        ld (hl),a
        inc l
        ld (hl),a
        dec l
        dec l
        dec l
        inc h
        djnz .line
        pop hl
        ld a,l
        add a,32
        ld l,a
        jr nc,.same             ; the next row, the same third
        ld a,h
        add a,8
        ld h,a
.same:  pop bc
        djnz .row
        ld a,d                  ; the attributes
        add a,$18
        ld h,a
        ld l,c
        ld a,(scn_colour)
        ld b,24
.attr:  ld (hl),a
        inc l
        ld (hl),a
        inc l
        ld (hl),a
        inc l
        ld (hl),a
        ld e,a
        ld a,l
        add a,29
        ld l,a
        jr nc,.an
        inc h
.an:    ld a,e
        djnz .attr
        ret
