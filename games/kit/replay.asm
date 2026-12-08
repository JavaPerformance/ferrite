; =====================================================================
; Ferrite Game Kit 5 - replay (rec_): record what the controls did,
; update by update, and play it back: for attract modes (the last game
; played, shown again) and for deterministic tests.
;
;       ld hl,REC_BUF           ; a game starts: record it
;       ld de,1024
;       call rec_start
;   loop:
;       ld a,3
;       call fr_update          ; A = elapsed frames
;       call rec_step           ; read_input, recorded; A = elapsed
;       ... the update (in_now, in_new) ...
;
;       ld hl,REC_BUF           ; the attract mode: the same game again
;       call rec_play
;   loop:                       ; the same loop: rec_step gives back
;       ...                     ; the recorded controls and elapsed
;       ld a,(rec_state)        ; frames; REC_ENDED when the recording
;       cp REC_ENDED            ; ran out or a key was pressed
;
; scn_run (scene.asm) calls rec_step for every update, so a scene's
; frame routine sees the recorded controls while a recording plays.
;
; Format: the random seed at the start (2 bytes, rnd_seed), then runs
; of (count 1-255, byte), a count of 0 ends it. A byte is in_now (bits
; 0-4) and the elapsed frames - 1 (bits 5-7, elapsed 1-8): a game that
; moves by the elapsed frames replays the same even if the machine was
; late in places. About 2 bytes for each change of the controls: a
; minute of play is usually 1-2 KB.
;
; Determinism (Kit principle 7): a replay reproduces the game if the
; game's state at rec_play is what it was at rec_start (rec_ restores
; the random seed and in_now; the game resets the rest, as a new game
; does) and the game depends only on the controls, the elapsed frames
; and rand. Playback reads the keys with in_mode CTRL_KEYS (an absent
; joystick's port can float) and puts in_mode back at the end.
;
;@ module replay uses core input util
;@ reserve REC_VARS 12 any
; =====================================================================

;@ const REC_OFF
;@ const REC_RECORD
;@ const REC_PLAY
;@ const REC_ENDED
;@ const REC_FULL
REC_OFF     equ 0       ; rec_state: neither recording nor playing
REC_RECORD  equ 1       ; recording
REC_PLAY    equ 2       ; playing back
REC_ENDED   equ 3       ; playback over: the end of the recording, or a key
REC_FULL    equ 4       ; recording stopped: the buffer is full

;@ var rec_state:u8 readonly by rec_step
;@ var rec_count:u16 readonly by rec_step
rec_state   equ REC_VARS+0
rec_count   equ REC_VARS+1      ; word: updates recorded or played
rec_ptr     equ REC_VARS+3      ; word: the current run's count byte
rec_end     equ REC_VARS+5      ; word: the buffer's end (recording)
rec_left    equ REC_VARS+7      ; playback: updates left in this run
rec_mode    equ REC_VARS+8      ; in_mode before playback
rec_buf     equ REC_VARS+9      ; word: the buffer

; ---------------------------------------------------------------------
; rec_start: record from now on into buffer (size bytes, at least 5):
; the random seed first, then a run for every change. in_now is cleared
; (rec_play clears it too, so the first update's in_new is the same).
;@ rec_start(HL=buffer:ptr<u8>, DE=size:u16)
;@   clobbers AF DE HL
;@   cost 204
;@   requires size >= 5
; ---------------------------------------------------------------------
rec_start:
        ld (rec_buf),hl
        add hl,de
        ld (rec_end),hl
        ld hl,(rec_buf)
        ld de,(rnd_seed)
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld (rec_ptr),hl
        ld (hl),0               ; the end, until a run is written
        ld hl,0
        ld (rec_count),hl
        xor a
        ld (in_now),a
        ld a,REC_RECORD
        ld (rec_state),a
        ret

; ---------------------------------------------------------------------
; rec_play: play buffer back from its start: the random seed as it was
; at rec_start, in_now cleared, in_mode CTRL_KEYS until it ends.
;@ rec_play(HL=buffer:ptr<const u8>)
;@   clobbers AF DE HL
;@   cost 207
; ---------------------------------------------------------------------
rec_play:
        ld (rec_buf),hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld (rec_ptr),hl
        ld (rnd_seed),de
        ld hl,0
        ld (rec_count),hl
        xor a
        ld (rec_left),a
        ld (in_now),a
        ld a,(in_mode)
        ld (rec_mode),a
        xor a                   ; CTRL_KEYS
        ld (in_mode),a
        ld a,REC_PLAY
        ld (rec_state),a
        ret

; ---------------------------------------------------------------------
; rec_stop: stop recording (the recording stays in its buffer, ended)
; or playing (in_force cleared, in_mode back). rec_state = REC_OFF.
;@ rec_stop()
;@   clobbers AF
;@   cost 40..74
;@   stack 2
; ---------------------------------------------------------------------
rec_stop:
        ld a,(rec_state)
        cp REC_PLAY
        jr nz,.off
        call rec2_end
.off:   xor a
        ld (rec_state),a
        ret

; rec2_end: playback is over: in_force 0, in_mode back.
;@ rec2_end()
;@   internal
;@   clobbers AF
;@   cost 41
rec2_end:
        xor a
        ld (in_force),a
        ld a,(rec_mode)
        ld (in_mode),a
        ret

; ---------------------------------------------------------------------
; rec_step: once an update, instead of read_input: A = the elapsed
; frames (fr_update's). Reads the controls (in_now, in_new as
; read_input sets them). Recording: appends the controls and the
; elapsed frames. Playing: the recorded controls (through in_force)
; and the recorded elapsed frames instead; a key pressed, or the end of
; the recording, ends playback (rec_state = REC_ENDED, in_mode back).
; Returns the elapsed frames to use.
;@ rec_step(A=elapsed:u8) -> A=elapsed:u8
;@   clobbers F BC DE HL
;@   cost 255..1075
;@   stack 4
; ---------------------------------------------------------------------
rec_step:
        ld c,a                  ; C = elapsed
        ld a,(rec_state)
        cp REC_PLAY
        jr z,.play
        push bc
        call read_input
        pop bc
        ld a,(rec_state)
        cp REC_RECORD
        ld a,c
        ret nz
        ; record: the byte
        dec a
        cp 8
        jr c,.e
        ld a,7                  ; (more than 8 elapsed: 8)
.e:     rrca
        rrca
        rrca
        ld b,a
        ld a,(in_now)
        and $1F
        or b
        ld b,a                  ; B = the byte
        ld hl,(rec_count)
        inc hl
        ld (rec_count),hl
        ld hl,(rec_ptr)
        ld a,(hl)               ; the current run's count (0: none yet)
        or a
        jr z,.new
        inc hl
        ld a,(hl)
        cp b
        jr nz,.next
        dec hl
        ld a,(hl)
        inc a
        jr z,.next0             ; (255: a new run)
        ld (hl),a
        ld a,c
        ret
.next0: inc hl
.next:  inc hl                  ; HL = after the current run
.new:   ld de,(rec_end)         ; room for a run and the end mark?
        push hl
        inc hl
        inc hl
        or a
        sbc hl,de
        pop hl
        jr nc,.full
        ld (rec_ptr),hl
        ld (hl),1
        inc hl
        ld (hl),b
        inc hl
        ld (hl),0               ; the end
        ld a,c
        ret
.full:  ld a,REC_FULL
        ld (rec_state),a
        ld a,c
        ret
        ; playback
.play:  ld a,(rec_left)
        or a
        jr nz,.run
        ld hl,(rec_ptr)
        ld a,(hl)
        or a
        jr z,.over              ; the end
        ld (rec_left),a
        inc hl
        inc hl
        ld (rec_ptr),hl
.run:   dec a
        ld (rec_left),a
        ld hl,(rec_ptr)
        dec hl
        ld a,(hl)               ; the byte
        ld c,a
        and $1F
        ld (in_force),a
        ld hl,(rec_count)
        inc hl
        ld (rec_count),hl
        push bc
        call read_input         ; in_now = the recorded bits (and real keys)
        xor a
        in a,($FE)              ; a key pressed: playback ends
        cpl
        and $1F
        pop bc
        jr nz,.key
        ld a,c                  ; the recorded elapsed frames
        rlca
        rlca
        rlca
        and 7
        inc a
        ret
.key:   ld a,c
        rlca
        rlca
        rlca
        and 7
        inc a
        ld c,a
.over:  call rec2_end
        ld a,REC_ENDED
        ld (rec_state),a
        ld a,c
        ret
