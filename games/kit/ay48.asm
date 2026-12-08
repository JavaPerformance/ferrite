; =====================================================================
; Ferrite Game Kit 2 - ay48 (snd_ay48): is there an AY on this 48K?
; Melodik-style interfaces and many modern clones put an AY at the 128K's
; ports ($FFFD select / read, $BFFD write). A game asks once at start-up
; and plays its AY music when there is one, else its beeper version
; (beep2's b2_ title music, or the Kit's beeper lead):
;
;       ld a,(machine)          ; a 128K has its AY
;       or a
;       call z,snd_ay48         ; a 48K: A = 1 if an AY answers
;       ld (have_ay),a
;
; How: two tone registers (R0, R2: all 8 bits read back) are written with
; $5A and $A5, read back, then written swapped and read again; each read
; is repeated 10 times, 37 T apart, over 370 T. Without an AY, IN $FFFD
; reads the floating bus: $FF in the border and in each line's 96 T of
; horizontal blanking, so 10 reads 37 T apart over more than a line
; always see an $FF somewhere and the answer is no, whatever the screen
; holds. Both registers are left 0 (a silent tone period).
;
; Call it with no interrupt routine writing the AY (before the music
; starts; on a 48K the Kit's own player never writes it).
;
;@ module ay48
; =====================================================================

; ---------------------------------------------------------------------
; snd_ay48: A = 1 if an AY answers at $FFFD/$BFFD (a 128K, or a 48K with
; an AY interface), else 0.
;@ snd_ay48() -> A=present:bool
;@   clobbers F BC DE HL
;@   cost 232..2890
;@   stack 4
;@   requires no interrupt routine writing the AY meanwhile
; ---------------------------------------------------------------------
snd_ay48:
        ld hl,$5AA5             ; R0 = $5A, R2 = $A5
        call .pair
        jr nz,.no
        ld hl,$A55A             ; and swapped
        call .pair
        jr nz,.no
        ld hl,0                 ; both back to 0
        call .pair
        ld a,1
        ret
.no:    xor a
        ret
; R0 = H, R2 = L, each read back 10 times: Z if every read matched.
.pair:  ld bc,$FFFD
        xor a
        out (c),a               ; select R0
        ld b,$BF
        out (c),h
        ld b,$FF
        ld a,2
        out (c),a               ; select R2
        ld b,$BF
        out (c),l
        ld b,$FF
        xor a
        out (c),a               ; R0 again
        ld e,h
        call .read
        ret nz
        ld a,2
        out (c),a               ; R2
        ld e,l
.read:  ld d,10
.r:     in a,(c)                ; 12  (BC = $FFFD)
        cp e                    ; 4
        ret nz                  ; 5
        dec d                   ; 4
        jr nz,.r                ; 12  (37 T a read)
        ret                     ; Z: all 10 read E
