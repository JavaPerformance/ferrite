; =====================================================================
; Ferrite Game Kit 5 - front (fe_): a whole front end on scene, ui,
; hiscore, replay and save: the title page with its menu (start,
; controls, redefine keys, hi-scores, save and load the scores), the
; hi-score page, hi-score entry after a game, and the attract mode,
; which replays the last game played (the game's own autopilot until
; there is one). The game gives a record of its routines and data:
;
;   game:   dw start            ; A = FE_PLAYER / FE_PILOT: a new game,
;                               ;     its screen drawn (both screens)
;           dw frame            ; A = elapsed: one update (in_now, in_new)
;           dw pilot            ; -> A = control bits for the attract mode
;           dw title            ; draws the title page's top (rows 0-8)
;           dw over             ; a byte: not 0 when the game is over
;           dw score            ; HS_BYTES of packed BCD
;           dw REC_BUF, 4096    ; the recording's buffer and its size
;           dw ticker           ; the title's scrolling line
;           dw file             ; the save file's name (up to 8 letters)
;           db colour, hilite   ; the pages' colours
;           db 100              ; updates the game goes on after it is over
;
;       ld hl,game
;       jp fe_run               ; for ever
;
; Before fe_run: kit_init, sav_init (before kit_mirror), input_init,
; fr_init, hs_init. On a disk system (esxDOS, TR-DOS) fe_run loads the
; saved scores, and a new hi-score is saved at once; on tape, from the
; menu. The game is played and replayed through rec_step (replay.asm):
; it must depend only on the controls (in_now, in_new), the elapsed
; frames it is given and rand, and its start must reset all of its
; state; the pilot is called in a replay of a pilot game too (its
; result replaced by the recording), so it may use rand.
;
; Scenes: FE_TITLE, FE_SCORES, FE_PLAY, FE_ATTRACT, FE_NAME (scn_now).
;
;@ module front uses core screen input input2 frame scene ui hiscore replay save
;@ config FE_CAP 3
;@ config FE_IDLE 500
;@ config FE_SHOW 300
;@ reserve FE_VARS 24 any
; =====================================================================

;@ callback fe_start_fn(A=mode:u8)
;@   clobbers all
;@ callback fe_pilot_fn() -> A=bits:u8
;@   clobbers all

;@ struct fe_game 23
;@   field start:fn<fe_start_fn> @0
;@   field frame:fn<scn_frame_fn> @2
;@   field pilot:fn<fe_pilot_fn> @4
;@   field title:fn<scn_fn> @6
;@   field over:ptr<u8> @8
;@   field score:ptr<u8> @10
;@   field rec:ptr<u8> @12
;@   field rec_size:u16 @14
;@   field ticker:ptr<const char> @16
;@   field file:ptr<const char> @18
;@   field colour:u8 @20
;@   field hilite:u8 @21
;@   field wait:u8 @22
FE_START    equ 0
FE_FRAME    equ 2
FE_PILOTF   equ 4
FE_TITLEF   equ 6
FE_OVER     equ 8
FE_SCORE    equ 10
FE_REC      equ 12
FE_RECSIZE  equ 14
FE_TICKER   equ 16
FE_FILE     equ 18
FE_COLOUR   equ 20
FE_HILITE   equ 21
FE_WAIT     equ 22

;@ const FE_PLAYER
;@ const FE_PILOT
FE_PLAYER   equ 0       ; fe_start_fn's mode: a player's game
FE_PILOT    equ 1       ; the attract mode's game (the pilot plays)
;@ const FE_TITLE
;@ const FE_SCORES
;@ const FE_PLAY
;@ const FE_ATTRACT
;@ const FE_NAME
FE_TITLE    equ 0       ; the scenes (scn_now)
FE_SCORES   equ 1
FE_PLAY     equ 2
FE_ATTRACT  equ 3
FE_NAME     equ 4

;@ var fe_mode:u8 readonly by fe_run
;@ var fe_rec_mode:u8 readonly by fe_run
fe_game     equ FE_VARS+0       ; word: the game's record
fe_mode     equ FE_VARS+2       ; the game now: FE_PLAYER or FE_PILOT
fe_rec_mode equ FE_VARS+3       ; the recording's game ($FF: none)
fe_idle     equ FE_VARS+4       ; the scores page came from an idle title
fe_rank     equ FE_VARS+5       ; the new hi-score's rank
fe_left     equ FE_VARS+6       ; updates left after the game is over
fe_el       equ FE_VARS+7       ; this update's elapsed frames
fe_name     equ FE_VARS+8       ; the name being entered (HS_NAME + 0)

; ---------------------------------------------------------------------
; fe_run: run the game's front end (the title first), for ever. On a
; disk system the saved scores are loaded first.
;@ fe_run(HL=game:ptr<const fe_game>)
;@   noreturn
;@   clobbers all
;@   stack 6+
;@   requires the Kit, saving, the controls, the frame clock and the hi-scores set up
; ---------------------------------------------------------------------
fe_run:
        ld (fe_game),hl
        ld a,FE_START           ; the game's routines into the calls
        call fe2_word
        ld (fe2_start.c+1),hl
        ld a,FE_FRAME
        call fe2_word
        ld (fe2_frame.c+1),hl
        ld a,FE_PILOTF
        call fe2_word
        ld (fe2_pilot.c+1),hl
        ld a,FE_OVER
        call fe2_word
        ld (fe2_over.p+1),hl
        ld a,$FF
        ld (fe_rec_mode),a
        xor a
        ld (fe_idle),a
        ld (fe_mode),a
        ld a,(sav_best)
        cp SAV_TAPE
        call nz,fe2_load        ; (disk: the scores, quietly)
        ld hl,fe2_scenes
        call scn_init
        xor a                   ; FE_TITLE
        call scn_go
        jp scn_run

fe2_scenes:
        dw fe2_title, fe2_title_frame, 0
        db SCN_INPUT, 1
        dw fe2_scores, fe2_scores_frame, 0
        db SCN_INPUT, 1
        dw fe2_play, fe2_play_frame, 0
        db SCN_INPUT|SCN_PAUSE, FE_CAP
        dw fe2_attract, fe2_attract_frame, 0
        db 0, FE_CAP
        dw fe2_name, 0, 0
        db 0, 1

; fe2_word: HL = the word at offset A of the game's record.
;@ fe2_word(A=offset:u8) -> HL=value:u16
;@   internal
;@   clobbers AF
;@   cost 70..75
fe2_word:
        ld hl,(fe_game)
        add a,l
        ld l,a
        jr nc,.n
        inc h
.n:     ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ret

; fe2_byte: A = the byte at offset A of the game's record.
;@ fe2_byte(A=offset:u8) -> A=value:u8
;@   internal
;@   clobbers F HL
;@   cost 50..55
fe2_byte:
        ld hl,(fe_game)
        add a,l
        ld l,a
        jr nc,.n
        inc h
.n:     ld a,(hl)
        ret

; The game's routines (fe2_start: A = the mode; fe2_frame: A = elapsed),
; their calls patched by fe_run. A new game starts on a page wiped to
; black (the page before it does not show through while the game's start
; draws).
;@ fe2_start(A=mode:u8)
;@   internal
;@   clobbers all
;@   stack 8+
;@ patch fe2_start.c -> fe_start_fn
fe2_start:
        ld (fe_mode),a
        call fe2_page
        ld a,(fe_mode)
.c:     call 0                  ; (patched)
        ld a,FE_WAIT
        call fe2_byte
        ld (fe_left),a
        ret

;@ fe2_frame(A=elapsed:u8)
;@   internal
;@   clobbers all
;@   stack 2+
;@ patch fe2_frame.c -> scn_frame_fn
fe2_frame:
.c:     call 0                  ; (patched)
        ret

;@ fe2_pilot() -> A=bits:u8
;@   internal
;@   clobbers all
;@   stack 2+
;@ patch fe2_pilot.c -> fe_pilot_fn
fe2_pilot:
.c:     call 0                  ; (patched)
        ret

; fe2_over: NZ when the game is over and its last updates are done
; (fe_left counted down).
;@ fe2_over() -> NZ=done:bool
;@   internal
;@   clobbers AF HL
;@   cost 28..75
;@   stack 0
fe2_over:
.p:     ld a,(0)                ; the game's over byte (patched)
        or a
        ret z
        ld hl,fe_left
        ld a,(hl)
        or a
        jr z,.d
        dec (hl)
        xor a                   ; (Z: not yet)
        ret
.d:     inc a                   ; NZ
        ret

; fe2_page: a page of the front end: screen 0 shown and wiped to black.
;@ fe2_page()
;@   internal
;@   clobbers AF BC DE HL
;@   stack 6+
fe2_page:
        call scn_single
        xor a
        jp scn_wipe

; fe2_colours: E = the pages' colour, D = the highlight's.
;@ fe2_colours() -> D=hilite:u8, E=colour:u8
;@   internal
;@   clobbers AF HL
;@   cost 110..115
;@   stack 2
fe2_colours:
        ld a,FE_COLOUR
        call fe2_byte
        ld e,a
        ld a,FE_HILITE
        call fe2_byte
        ld d,a
        ret

; ---------------------------------------------------------------------
; The title page: the game's picture, the menu, the controls in use
; (row 22), the ticker (row 23). Idle for FE_IDLE updates: the
; hi-scores, then the attract mode.
;@ fe2_title()
;@   internal
;@   clobbers all
;@   stack 14+
fe2_title:
        call fe2_page
        ld a,FE_TITLEF
        call fe2_word
        call scn2_fn            ; the game's top of the page
        call fe2_colours
        ld hl,fe2_menu
        ld c,10
        call ui_menu
        call fe2_ctl
        call fe2_colours
        ld a,FE_TICKER
        call fe2_word
        ld c,23
        jp ui_ticker_init

fe2_menu:
        db "START GAME",0,"CONTROLS",0,"REDEFINE KEYS",0,"HI-SCORES",0
        db "SAVE SCORES",0,"LOAD SCORES",0,0

; fe2_ctl: the controls in use, centred on row 22.
;@ fe2_ctl()
;@   internal
;@   clobbers AF AF' BC DE HL
;@   stack 12
fe2_ctl:
        ld a,(in_mode)
        call in_name
        ; (falls through)
; fe2_status: text HL centred on row 22 (the pages' colour).
;@ fe2_status(HL=text:ptr<const char>)
;@   internal
;@   clobbers AF AF' BC DE HL
;@   stack 12
fe2_status:
        ld a,(frames)           ; (after a wait or a save: the frame clock
        ld (fr_last),a          ; starts again)
        push hl
        call fe2_colours
        pop hl
        ld c,22
        jp ui_centre

;@ fe2_title_frame(A=elapsed:u8)
;@   internal
;@   clobbers all
;@   stack 20+
fe2_title_frame:
        call ui_ticker
        call ui_menu_step
        cp $FF
        jr nz,.chose
        ld hl,(scn_ticks)       ; idle: the scores, then the attract mode
        ld de,FE_IDLE
        or a
        sbc hl,de
        ret c
        ld a,1
        ld (fe_idle),a
        ld a,FE_SCORES
        jp scn_go
.chose: or a
        ld a,FE_PLAY
        jp z,scn_go             ; 0: start
        ld a,(ui_sel)
        dec a
        jr nz,.c2
        call ui_controls        ; 1: the next control method
        jp fe2_status
.c2:    dec a
        jr nz,.c3
        call fe2_colours        ; 2: redefine the keys
        ld bc,10                ; (rows 10-21 cleared)
        ld de,$200C
        call clear_rect
        call fe2_colours
        ld a,e
        ld bc,10
        ld de,$200C
        call fill_attr
        call fe2_colours
        ld hl,fe2_t_keys
        ld c,10
        call ui_centre
        call fe2_colours
        ld c,13
        call ui_redefine
        xor a                   ; the title again
        jp scn_go
.c3:    dec a
        jr nz,.c4
        xor a                   ; 3: the hi-scores
        ld (fe_idle),a
        ld a,FE_SCORES
        jp scn_go
.c4:    dec a
        jr nz,.c5
        ; 4: save the scores
        call fe2_tape_ready
        ld hl,fe2_t_saving
        call fe2_status
        call fe2_save
        ld hl,fe2_t_saved
        jr nc,.s
        ld hl,fe2_t_nsaved
.s:     jp fe2_status

; 5: load the scores
.c5:
        call fe2_tape_ready
        ld hl,fe2_t_loading
        call fe2_status
        call fe2_load
        ld hl,fe2_t_loaded
        jr nc,.s5
        ld hl,fe2_t_nloaded
.s5:    jp fe2_status

fe2_t_keys:     db "PRESS A KEY FOR EACH",0
fe2_t_saving:   db "SAVING...",0
fe2_t_saved:    db "SAVED",0
fe2_t_nsaved:   db "NOT SAVED",0
fe2_t_loading:  db "LOADING...",0
fe2_t_loaded:   db "LOADED",0
fe2_t_nloaded:  db "NOT LOADED",0
fe2_t_tape:     db "TAPE READY? PRESS A KEY",0
fe2_t_scores:   db "HI-SCORES",0
fe2_t_well:     db "WELL DONE!",0
fe2_t_enter:    db "ENTER YOUR INITIALS",0

; fe2_tape_ready: on tape, "TAPE READY? PRESS A KEY" and wait for it.
;@ fe2_tape_ready()
;@   internal
;@   clobbers AF AF' BC DE HL
;@   stack 14+
fe2_tape_ready:
        ld a,(sav_best)
        cp SAV_TAPE
        ret nz
        ld hl,fe2_t_tape
        call fe2_status
        call ui2_release
.k:     call scn_sync
        call any_key
        jr z,.k
        jp ui2_release

; fe2_save, fe2_load: the hi-score table to / from the best medium
; (sav_best), the game's file name. C on failure.
;@ fe2_save() -> C=failed:bool
;@   internal
;@   clobbers AF BC DE HL IX
;@   stack 30+
fe2_save:
        call fe2_file
        jp sav_save

;@ fe2_load() -> C=failed:bool
;@   internal
;@   clobbers AF BC DE HL IX
;@   stack 30+
fe2_load:
        call fe2_file
        jp sav_load

; fe2_file: sav_'s arguments for the table.
;@ fe2_file() -> HL=buf:ptr<u8>, DE=size:u16, BC=name:ptr<const char>, A=medium:u8
;@   internal
;@   clobbers F
;@   cost 120..130
;@   stack 2
fe2_file:
        ld a,FE_FILE
        call fe2_word
        ld b,h
        ld c,l
        ld hl,HS_TAB
        ld de,HS_N*HS_SIZE
        ld a,(sav_best)
        ret

; ---------------------------------------------------------------------
; The hi-score page: FE_SHOW updates or a key; from an idle title, the
; attract mode next.
;@ fe2_scores()
;@   internal
;@   clobbers AF BC DE HL AF'
;@   stack 24+
fe2_scores:
        call fe2_page
        call fe2_colours
        ld e,d
        ld hl,fe2_t_scores
        ld c,4
        call ui_centre
        call fe2_colours
        ld bc,(16-(HS_NAME+2*HS_BYTES+3)/2)*256+8
        call hs_show
        jp ui_pressed           ; (a key down now does not count)

;@ fe2_scores_frame(A=elapsed:u8)
;@   internal
;@   clobbers AF BC DE HL
;@   stack 4
fe2_scores_frame:
        call ui_pressed
        jr nz,.title
        ld hl,(scn_ticks)
        ld de,FE_SHOW
        or a
        sbc hl,de
        ret c
        ld a,(fe_idle)
        or a
        ld a,FE_ATTRACT
        jp nz,scn_go
.title: xor a
        ld (fe_idle),a
        jp scn_go               ; (A = 0: FE_TITLE)

; ---------------------------------------------------------------------
; A player's game, recorded.
;@ fe2_play()
;@   internal
;@   clobbers all
;@   stack 8+
fe2_play:
        call fe2_rec_start
        xor a                   ; FE_PLAYER
        jp fe2_start

; fe2_rec_start: record into the game's buffer.
;@ fe2_rec_start()
;@   internal
;@   clobbers AF DE HL
;@   cost 400..420
;@   stack 2
fe2_rec_start:
        ld a,FE_RECSIZE
        call fe2_word
        ex de,hl
        ld a,FE_REC
        call fe2_word
        jp rec_start

;@ fe2_play_frame(A=elapsed:u8)
;@   internal
;@   clobbers all
;@   stack 8+
fe2_play_frame:
        call fe2_frame
        call fe2_over
        ret z
        ld a,(rec_state)        ; over: keep the recording (if any)
        cp REC_RECORD
        jr c,.n
        xor a                   ; FE_PLAYER
        ld (fe_rec_mode),a
.n:     call rec_stop
        ld a,FE_SCORE           ; a hi-score?
        call fe2_word
        call hs_check
        ld (fe_rank),a
        inc a
        ld a,FE_NAME
        jp nz,scn_go
        xor a                   ; FE_TITLE
        jp scn_go

; ---------------------------------------------------------------------
; The attract mode: the last game replayed, or the pilot's game
; (recorded: the next attract mode replays it). A key ends it.
;@ fe2_attract()
;@   internal
;@   clobbers all
;@   stack 8+
fe2_attract:
        ld a,(fe_rec_mode)
        cp $FF
        jr z,.pilot
        ld a,FE_REC
        call fe2_word
        call rec_play
        ld a,(fe_rec_mode)
        jp fe2_start
.pilot: call fe2_rec_start
        ld a,FE_PILOT
        jp fe2_start

;@ fe2_attract_frame(A=elapsed:u8)
;@   internal
;@   clobbers all
;@   stack 6+
fe2_attract_frame:
        ld (fe_el),a
        ld a,(fe_mode)
        cp FE_PILOT
        jr nz,.np
        call fe2_pilot          ; (in a replay: replaced by the recording)
        ld (in_force),a
.np:    ld a,(rec_state)
        cp REC_PLAY
        jr z,.rs
        call any_key            ; the pilot's game: a key ends it
        jr nz,.end
.rs:    ld a,(fe_el)
        call rec_step
        ld c,a
        ld a,(rec_state)
        cp REC_ENDED            ; a key, or the recording's end
        jr z,.end
        ld a,c
        call fe2_frame
        call fe2_over
        ret z
        ld a,(rec_state)        ; the pilot's game over: keep it
        cp REC_RECORD           ; (recorded, or as much as fitted; not
        jr z,.keep              ; a replay's game)
        cp REC_FULL
        jr nz,.end
.keep:  ld a,FE_PILOT
        ld (fe_rec_mode),a
.end:   call rec_stop
        xor a
        ld (in_force),a
        jp scn_go               ; (A = 0: FE_TITLE)

; ---------------------------------------------------------------------
; A new hi-score: the initials (ui_name), into the table, saved at once
; on a disk system; then the hi-score page with the new entry marked.
;@ fe2_name()
;@   internal
;@   clobbers all
;@   stack 30+
fe2_name:
        call fe2_page
        call fe2_colours
        ld e,d
        ld hl,fe2_t_well
        ld c,6
        call ui_centre
        call fe2_colours
        ld hl,fe2_t_enter
        ld c,9
        call ui_centre
        ld hl,fe_name           ; "AAA"
        ld b,HS_NAME
.a:     ld (hl),"A"
        inc hl
        djnz .a
        ld (hl),0
        call fe2_colours
        ld e,d
        ld hl,fe_name
        ld bc,(16-HS_NAME/2)*256+12
        call ui_name
        ld a,FE_SCORE
        call fe2_word
        ld de,fe_name
        ld a,(fe_rank)
        call hs_insert
        ld a,(sav_best)
        cp SAV_TAPE
        call nz,fe2_save        ; (disk: saved at once)
        xor a
        ld (fe_idle),a
        ld a,FE_SCORES
        jp scn_go

; (fe_name's room; at the end, where [kit] strip does not take it for
; code running into the first routine)
        assert HS_NAME < 16
