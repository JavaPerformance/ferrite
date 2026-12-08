; =====================================================================
; Ferrite Game Kit 5 - save (sav_): keep a little data (hi-scores,
; settings: up to SAV_MAX bytes) on tape (the ROM's SA-BYTES and
; LD-BYTES), on an SD card under esxDOS (DivMMC, DivIDE) or on a TR-DOS
; disk (Beta 128, Pentagon), from a running game.
;
;       call sav_init           ; first thing (before kit_mirror): keeps
;       ...                     ; the ROM's system variables, finds the DOS
;       ld hl,HS_TAB            ; the data
;       ld de,HS_N*HS_SIZE      ; its size
;       ld bc,name              ; "SWARMHI",0 (up to 8 letters)
;       ld a,(sav_best)         ; esxDOS, else TR-DOS, else tape
;       call sav_save           ; carry: not saved, A = why (SAV_E...)
;       ...
;       call sav_load           ; the same arguments: carry, or the data
;
; Every block carries a header: the magic "FK", the game's data version
; (SAV_VERSION), the length and a checksum; sav_load copies nothing
; unless all four match (SAV_EBAD). Files: tape, a CODE file of the
; name; esxDOS, NAME.SAV in the current directory; TR-DOS, a one-sector
; CODE file NAME (made the way TR-DOS's SAVE makes one, written in
; place after that).
;
; The guard. The ROM's tape routines and TR-DOS need BASIC's system
; variables ($5C00-$5D25, which a Kit game uses as memory: the 128K's
; mirror buffer...), IY = $5C3A and IM 1, and leave by an error (RST 8:
; BREAK, a disk error) through ERR_SP. sav_init keeps a copy of the
; variables; each call swaps the copy in, points ERR_SP at a recovery
; address, runs with IM 1, then swaps back and restores IY, I and IM 2,
; the paging ($7FFD: page_out), the border, and interrupts on. The
; game's interrupt routine does not run during tape and TR-DOS calls
; (0.1-3 s; on a bad sector up to 10 s); esxDOS calls keep IM 2. A
; TR-DOS "Retry, Abort, Ignore?" prompt is caught before it shows and
; is SAV_EDISK. TR-DOS counts only if it was running when the game
; started (booted from disk); esxDOS if it answers M_DOSVERSION.
;
; The data, SAV_BUF, SAV_SEC and SAV_SYS must be paged in when sav_
; routines run (on the 128K: below $C000, or bank 0 paged at $C000).
; Stack: up to 96 bytes (TR-DOS, esxDOS).
;
;@ module save uses core
;@ config SAV_MAX 248
;@ config SAV_VERSION 1
;@ reserve SAV_SYS 294 any
;@ reserve SAV_BUF 256 any
;@ reserve SAV_SEC 256 any
;@ reserve SAV_VARS 64 any
; =====================================================================

;@ const SAV_TAPE
;@ const SAV_ESX
;@ const SAV_TRD
SAV_TAPE    equ 0       ; media (sav_best, sav_save's A)
SAV_ESX     equ 1
SAV_TRD     equ 2
;@ const SAV_EBREAK
;@ const SAV_EBAD
;@ const SAV_EBIG
;@ const SAV_ENONE
;@ const SAV_ETAPE
;@ const SAV_ENOTFOUND
;@ const SAV_EFULL
;@ const SAV_EDISK
;@ const SAV_ESHORT
SAV_EBREAK  equ $0C     ; BREAK pressed (the ROM's report D)
SAV_EBAD    equ $E0     ; loaded, but not this game's block (magic,
                        ; version, length or checksum)
SAV_EBIG    equ $E1     ; more than SAV_MAX bytes
SAV_ENONE   equ $E2     ; no such medium (esxDOS, TR-DOS not found)
SAV_ETAPE   equ $E3     ; a tape loading error
SAV_ENOTFOUND equ $F0   ; TR-DOS: no file of that name (and length)
SAV_EFULL   equ $F1     ; TR-DOS: the disk or its catalogue is full
SAV_EDISK   equ $F2     ; TR-DOS: write protected, a bad sector
SAV_ESHORT  equ $FE     ; esxDOS: the file is shorter, the card full
                        ; (other esxDOS errors: its codes, 5 no file,
                        ; 6 I/O error; TR-DOS $1A: no disk)

;@ var sav_best:u8
;@ var sav_media:u8 readonly by sav_init
sav_best    equ SAV_VARS+0      ; the medium to use: SAV_ESX, SAV_TRD, SAV_TAPE
sav_media   equ SAV_VARS+1      ; bit 0: esxDOS found, bit 1: TR-DOS
sav_iy      equ SAV_VARS+2      ; word: the game's IY
sav_sp      equ SAV_VARS+4      ; word: SP at the call (the recovery word)
sav_data    equ SAV_VARS+6      ; word: the game's data
sav_size    equ SAV_VARS+8      ; word: its size
sav_len     equ SAV_VARS+10     ; word: the block's (8 + size)
sav_err     equ SAV_VARS+12
sav_h       equ SAV_VARS+13     ; esxDOS: the file's handle
sav_trd_idx equ SAV_VARS+14     ; TR-DOS: the new file's catalogue entry
sav_trd_pos equ SAV_VARS+15     ; word: its sector, track
sav_gate    equ SAV_VARS+17     ; 3: the copy's $5CC2-$5CC4 (TR-DOS)
sav_name    equ SAV_VARS+20     ; 13: the name for the medium
sav_hdr     equ SAV_VARS+33     ; 17: a tape header
sav_fn      equ SAV_VARS+50     ; F_READ or F_WRITE (esxDOS)
sav_run     equ SAV_VARS+51     ; word: the routine sav2_call runs

SAV2_ERR_NR equ $5C3A
SAV2_ERR_SP equ $5C3D
SAV2_BORDCR equ $5C48
SAV2_TRD_FN equ $3D13           ; TR-DOS's entry (paged in at $3Dxx)
SAV2_GATE   equ $5CC2           ; TR-DOS calls the 48K ROM by a RET here

; ---------------------------------------------------------------------
; sav_init: keep BASIC's system variables ($5C00-$5D25, TR-DOS's
; included) for the ROM and DOS calls; find esxDOS and TR-DOS; sav_best
; = esxDOS, else TR-DOS, else tape. Call it first, after kit_init and
; before anything uses $5C00-$5D25 (kit_mirror on a 128K).
;@ sav_init()
;@   setup 15
;@   clobbers AF BC DE HL IX AF' BC' DE' HL'
;@   stack 100+
;@   requires kit_init called, $5C00-$5D25 as BASIC left them
; ---------------------------------------------------------------------
sav_init:
        ld hl,$5C00
        ld de,SAV_SYS
        ld bc,294
        ldir
        xor a
        ld (sav_media),a
        ld hl,(SAV_SYS+$4F)     ; TR-DOS ran: CHANS moved up to $5D25
        ld de,$5D25             ; or more, and its ROM gate is a RET
        or a
        sbc hl,de
        jr c,.esx
        ld a,(SAV_SYS+$C2)
        cp $C9
        jr nz,.esx
        ld a,2
        ld (sav_media),a
.esx:   ld hl,sav2_esx_ver      ; esxDOS answers RST 8; without it, the
        call sav2_call          ; ROM's error restart (caught: carry)
        jr c,.best
        ld hl,sav_media
        set 0,(hl)
.best:  ld a,(sav_media)
        ld b,SAV_ESX
        rrca
        jr c,.b
        ld b,SAV_TRD
        rrca
        jr c,.b
        ld b,SAV_TAPE
.b:     ld a,b
        ld (sav_best),a
        ret

; sav2_esx_ver: M_DOSVERSION (guarded).
;@ sav2_esx_ver()
;@   internal
;@   clobbers all
sav2_esx_ver:
        rst $08
        db $88
        or a
        ret

; ---------------------------------------------------------------------
; sav_save: save data (size bytes, at most SAV_MAX) as name (0-ended,
; up to 8 letters) on medium (SAV_TAPE, SAV_ESX, SAV_TRD). Carry if it
; was not saved, A = why.
;@ sav_save(HL=buf:ptr<const u8>, DE=size:u16, BC=name:ptr<const char>, A=medium:u8) -> C=failed:bool, A=error:u8
;@   clobbers BC DE HL IX AF' BC' DE' HL'
;@   stack 100+
; sav_load: load name's data from medium into data (size bytes, as
; saved): carry if not, A = why; the data are unchanged then.
;@ sav_load(HL=buf:ptr<u8>, DE=size:u16, BC=name:ptr<const char>, A=medium:u8) -> C=failed:bool, A=error:u8
;@   clobbers BC DE HL IX AF' BC' DE' HL'
;@   stack 100+
; ---------------------------------------------------------------------
sav_save:
        or a
        jp z,sav_tape
        dec a
        jp z,sav_esx_save
        dec a
        jp z,sav_trd_save
        jr sav_load.none

sav_load:
        or a
        jp z,sav_tape_load
        dec a
        jp z,sav_esx_load
        dec a
        jp z,sav_trd_load
.none:
        ld a,SAV_ENONE
        scf
        ret

; sav2_block: the block in SAV_BUF: the header, data's size bytes (at
; most SAV_MAX: else carry, A = SAV_EBIG). BC kept.
;@ sav2_block(HL=buf:ptr<const u8>, DE=size:u16) -> C=failed:bool, A=error:u8
;@   internal
;@   clobbers DE HL
;@   stack 4
sav2_block:
        call sav2_args
        ret c
        push bc
        ld b,d
        ld c,e
        ld de,SAV_BUF+8
        ld a,b
        or c
        jr z,.e
        ldir
.e:     call sav2_sum
        ld (SAV_BUF+5),hl
        ld hl,$4B46             ; "FK"
        ld (SAV_BUF),hl
        ld a,SAV_VERSION
        ld (SAV_BUF+2),a
        ld hl,(sav_size)
        ld (SAV_BUF+3),hl
        xor a                   ; (NC)
        ld (SAV_BUF+7),a
        pop bc
        ret

; sav2_args: keep data and size; sav_len = 8 + size. Carry, A =
; SAV_EBIG if size > SAV_MAX.
;@ sav2_args(HL=buf:ptr<const u8>, DE=size:u16) -> C=failed:bool, A=error:u8
;@   internal
;@   cost 150..160
;@   stack 2
sav2_args:
        ld (sav_data),hl
        ld (sav_size),de
        push hl
        ld hl,SAV_MAX
        or a
        sbc hl,de
        jr c,.big
        ld hl,8
        add hl,de
        ld (sav_len),hl
        pop hl
        ret                     ; (NC)
.big:   pop hl
        ld a,SAV_EBIG
        ret                     ; (C)

; sav2_sum: HL = the sum of the block's data bytes (sav_size).
;@ sav2_sum() -> HL=sum:u16
;@   internal
;@   clobbers AF BC DE
;@   cost 70 + 56 per byte
sav2_sum:
        ld hl,0
        ld de,SAV_BUF+8
        ld bc,(sav_size)
.s:     ld a,b
        or c
        ret z
        ld a,(de)
        add a,l
        ld l,a
        jr nc,.n
        inc h
.n:     inc de
        dec bc
        jr .s

; sav2_check: the block loaded into SAV_BUF: this game's (magic,
; version, length, checksum)? Then its data to sav_data; else carry,
; A = SAV_EBAD.
;@ sav2_check() -> C=failed:bool, A=error:u8
;@   internal
;@   clobbers BC DE HL
;@   stack 2
sav2_check:
        ld hl,(SAV_BUF)
        ld de,$4B46
        or a
        sbc hl,de
        jr nz,.bad
        ld a,(SAV_BUF+2)
        cp SAV_VERSION
        jr nz,.bad
        ld hl,(SAV_BUF+3)
        ld de,(sav_size)
        or a
        sbc hl,de
        jr nz,.bad
        call sav2_sum
        ld de,(SAV_BUF+5)
        or a
        sbc hl,de
        jr nz,.bad
        ld bc,(sav_size)
        ld a,b
        or c
        ret z                   ; (NC)
        ld hl,SAV_BUF+8
        ld de,(sav_data)
        ldir
        xor a
        ret
.bad:   ld a,SAV_EBAD
        scf
        ret

; sav2_name: name (BC, 0-ended) into sav_name, at most E letters,
; padded with spaces to E. HL = after it.
;@ sav2_name(BC=name:ptr<const char>, E=width:u8) -> HL=after:ptr<char>
;@   internal
;@   clobbers AF BC E
sav2_name:
        ld hl,sav_name
.c:     ld a,(bc)
        or a
        jr z,.pad
        ld (hl),a
        inc hl
        inc bc
        dec e
        jr nz,.c
        ret
.pad:   ld (hl)," "
        inc hl
        dec e
        jr nz,.pad
        ret

; ---------------------------------------------------------------------
; The guard: run the routine at HL with the ROM's system variables in,
; IY = $5C3A, ERR_SP at a recovery address, IM 1, interrupts on; then
; everything back (see the top of the file). Returns the routine's A
; and carry, or carry and A = the ROM's or TR-DOS's error code
; (ERR_NR) if it left by an error.
;@ sav2_call(HL=routine:ptr) -> C=failed:bool, A=error:u8
;@   internal
;@   clobbers all
;@   stack 6+
; ---------------------------------------------------------------------
sav2_call:
        di
        ld (sav_run),hl
        ld (sav_iy),iy
        call sav2_swap
        ld a,$FF                ; no error yet (TR-DOS tests bit 7)
        ld (SAV2_ERR_NR),a
        ld a,(border)           ; the ROM's tape routines restore BORDCR's
        add a,a
        add a,a
        add a,a
        and $38
        ld b,a
        ld a,(SAV2_BORDCR)
        and $C7
        or b
        ld (SAV2_BORDCR),a
        ld hl,.recover
        push hl
        ld (SAV2_ERR_SP),sp     ; an error pops .recover
        ld (sav_sp),sp
        ld iy,SAV2_ERR_NR
        im 1
        ei
.go:    ld hl,(sav_run)
        call sav2_go            ; the routine
        di
        pop hl                  ; the recovery word
        jr .exit

.recover:                   ; the ROM's error, TR-DOS's: SP = sav_sp+2
        di
        ld sp,(sav_sp)
        inc sp
        inc sp
        ld a,(SAV2_ERR_NR)
        scf
.exit:
        push af
        call sav2_swap
        ld iy,(sav_iy)
        ld a,IM2_PAGE
        ld i,a
        im 2
        call page_out           ; ROM 1, the bank, the screen as they were
        ld a,(border)
        out ($FE),a
        pop af
        ei
        ret

; sav2_go: jump to HL (sav2_call's routine).
;@ sav2_go(HL=routine:ptr)
;@   internal
;@   clobbers all
sav2_go:
        jp (hl)

; sav2_swap: exchange $5C00-$5D25 with the copy at SAV_SYS.
;@ sav2_swap()
;@   internal
;@   clobbers AF BC DE HL
;@   cost 15300
sav2_swap:
        ld hl,$5C00
        ld de,SAV_SYS
        ld bc,294
.x:     ld a,(de)
        ldi
        dec hl
        ld (hl),a
        inc hl
        jp pe,.x
        ret

; ---------------------------------------------------------------------
; sav_tape: save as a CODE file (a header, a second's pause, the block)
; with the ROM's SA-BYTES. Carry: BREAK (SAV_EBREAK), or too big.
;@ sav_tape(HL=buf:ptr<const u8>, DE=size:u16, BC=name:ptr<const char>) -> C=failed:bool, A=error:u8
;@   clobbers BC DE HL IX AF' BC' DE' HL'
;@   stack 100+
; ---------------------------------------------------------------------
sav_tape:
        call sav2_block
        ret c
        call sav2_tape_hdr
        ld hl,sav2_tape_run
        jp sav2_call

; sav2_tape_hdr: the header for name BC: CODE, the block's length, at
; SAV_BUF.
;@ sav2_tape_hdr(BC=name:ptr<const char>)
;@   internal
;@   clobbers AF BC DE HL
;@   stack 2
sav2_tape_hdr:
        ld e,10
        call sav2_name
        ld hl,sav_hdr
        ld (hl),3               ; CODE
        inc hl
        ex de,hl
        ld hl,sav_name
        ld bc,10
        ldir
        ld hl,(sav_len)
        ex de,hl
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld (hl),SAV_BUF & $FF
        inc hl
        ld (hl),SAV_BUF >> 8
        inc hl
        ld (hl),0
        inc hl
        ld (hl),$80
        ret

; sav2_tape_run (guarded): the header, a second, the block.
;@ sav2_tape_run() -> C=failed:bool
;@   internal
;@   clobbers all
sav2_tape_run:
        ld ix,sav_hdr
        ld de,17
        xor a
        call $04C2              ; SA-BYTES
        ei
        ld b,50
.w:     halt
        djnz .w
        ld ix,SAV_BUF
        ld de,(sav_len)
        ld a,$FF
        call $04C2
        or a                    ; (done: an error leaves by RST 8)
        ret

; ---------------------------------------------------------------------
; sav_tape_load: load name's CODE file from tape (LD-BYTES: other files
; are passed over, waits for the tape; BREAK gives up, SAV_EBREAK).
; Carry: not loaded, A = why (SAV_ETAPE, SAV_EBAD...).
;@ sav_tape_load(HL=buf:ptr<u8>, DE=size:u16, BC=name:ptr<const char>) -> C=failed:bool, A=error:u8
;@   clobbers BC DE HL IX AF' BC' DE' HL'
;@   stack 100+
; ---------------------------------------------------------------------
sav_tape_load:
        call sav2_args
        ret c
        call sav2_tape_hdr      ; (the name, as the header would have it)
        ld hl,sav2_tape_load_run
        call sav2_call
        ret c
        jp sav2_check

; sav2_tape_load_run (guarded): headers until ours, then its block.
;@ sav2_tape_load_run() -> C=failed:bool, A=error:u8
;@   internal
;@   clobbers all
sav2_tape_load_run:
.h:     ld ix,SAV_SEC           ; a header
        ld de,17
        xor a
        scf
        call $0556              ; LD-BYTES: carry = loaded
        jr nc,.h
        ld hl,SAV_SEC           ; CODE, our name, our length?
        ld de,sav_hdr
        ld b,13
.c:     ld a,(de)
        cp (hl)
        jr nz,.h
        inc hl
        inc de
        djnz .c
        ld ix,SAV_BUF
        ld de,(sav_len)
        ld a,$FF
        scf
        call $0556
        ld a,SAV_ETAPE
        ccf                     ; (carry: failed)
        ret

; ---------------------------------------------------------------------
; sav_esx_save / sav_esx_load: NAME.SAV in esxDOS's current directory
; (created or overwritten; read). Carry: not done, A = esxDOS's error
; code, SAV_ESHORT (fewer bytes), SAV_ENONE (no esxDOS), SAV_EBAD...
;@ sav_esx_save(HL=buf:ptr<const u8>, DE=size:u16, BC=name:ptr<const char>) -> C=failed:bool, A=error:u8
;@   clobbers BC DE HL IX AF' BC' DE' HL'
;@   stack 100+
;@ sav_esx_load(HL=buf:ptr<u8>, DE=size:u16, BC=name:ptr<const char>) -> C=failed:bool, A=error:u8
;@   clobbers BC DE HL IX AF' BC' DE' HL'
;@   stack 100+
; ---------------------------------------------------------------------
sav_esx_save:
        call sav2_block
        ret c
        ld a,$9E                ; F_WRITE
        ld d,$0E                ; write, create or truncate
        jr sav_esx_load.go

sav_esx_load:
        call sav2_args
        ret c
        ld a,$9D                ; F_READ
        ld d,$01                ; read
.go:
        ld (sav_fn),a
        ld a,(sav_media)
        rrca
        jp nc,sav_load.none
        push de
        ld e,8                  ; NAME.SAV
        call sav2_name
.t:     dec hl                  ; (no spaces)
        ld a,(hl)
        cp " "
        jr z,.t
        inc hl
        ex de,hl
        ld hl,sav2_ext
        ld bc,5
        ldir
        pop de
        ld b,d                  ; the mode
        ld a,"*"                ; the default drive
        ld ix,sav_name
        rst $08
        db $9A                  ; F_OPEN: A = the handle
        ret c
        ld (sav_h),a
        ld ix,SAV_BUF
        ld bc,(sav_len)
        call sav2_esx_rw
        jr c,.err
        ld hl,(sav_len)         ; all of it?
        or a
        sbc hl,bc
        jr z,.close
        ld a,SAV_ESHORT
.err:   ld (sav_err),a
        ld a,(sav_h)
        rst $08
        db $9B                  ; F_CLOSE
        ld a,(sav_err)
        scf
        ret
.close: ld a,(sav_h)
        rst $08
        db $9B
        ret c
        ld a,(sav_fn)
        cp $9D
        ret nz                  ; (saved)
        jp sav2_check

sav2_ext:
        db ".SAV",0

; sav2_esx_rw: F_READ or F_WRITE (sav_fn) of BC bytes at IX.
;@ sav2_esx_rw(IX=buffer:ptr, BC=count:u16) -> C=failed:bool, A=error:u8, BC=done:u16
;@   internal
;@   clobbers DE HL
sav2_esx_rw:
        ld a,(sav_fn)
        ld (.fn),a
        ld a,(sav_h)
        rst $08
.fn:    db $9E                  ; (patched)
        ret

; ---------------------------------------------------------------------
; sav_trd_save / sav_trd_load: a one-sector CODE file NAME on the disk
; in drive A, through TR-DOS's sector functions (the catalogue kept as
; TR-DOS keeps it). Carry: not done, A = SAV_ENOTFOUND, SAV_EFULL,
; SAV_EDISK, SAV_ENONE (no TR-DOS), $1A (no disk), SAV_EBREAK,
; SAV_EBAD.
;@ sav_trd_save(HL=buf:ptr<const u8>, DE=size:u16, BC=name:ptr<const char>) -> C=failed:bool, A=error:u8
;@   clobbers BC DE HL IX AF' BC' DE' HL'
;@   stack 100+
;@ sav_trd_load(HL=buf:ptr<u8>, DE=size:u16, BC=name:ptr<const char>) -> C=failed:bool, A=error:u8
;@   clobbers BC DE HL IX AF' BC' DE' HL'
;@   stack 100+
; ---------------------------------------------------------------------
sav_trd_save:
        call sav2_block
        ret c
        ld hl,sav2_trd_save_run
        jr sav_trd_load.go

sav_trd_load:
        call sav2_args
        ret c
        ld hl,sav2_trd_load_run
.go:
        ld a,(sav_media)
        and 2
        jp z,sav_load.none
        push hl
        ld e,8                  ; the name, 8 letters and the type
        call sav2_name
        ld (hl),"C"
        ld hl,(SAV_SYS+$C2)     ; the copy's gate (patched in the call)
        ld (sav_gate),hl
        ld a,(SAV_SYS+$C4)
        ld (sav_gate+2),a
        pop hl
        call sav2_call
        push af
        ld hl,(sav_gate)        ; the gate back in the copy
        ld (SAV_SYS+$C2),hl
        ld a,(sav_gate+2)
        ld (SAV_SYS+$C4),a
        pop af
        ret c
        ld a,(sav_fn)           ; (loaded: check it)
        or a
        ret z
        jp sav2_check

; sav2_trd_hook: TR-DOS's way to a 48K ROM routine ((SP)), hooked: the
; routines of its "Retry, Abort, Ignore?" prompt (CLS $0Dxx, print
; $0010, KEY-SCAN $028E) end the call with SAV_EDISK instead.
;@ sav2_trd_hook()
;@   internal
;@   clobbers all
sav2_trd_hook:
        ex (sp),hl
        push af
        ld a,h
        cp $0D
        jr z,.prompt
        or a
        jr nz,.key
        ld a,l
        cp $10
        jr z,.prompt
.key:   ld a,h
        cp $02
        jr nz,.go
        ld a,l
        cp $8E
        jr z,.prompt
.go:    pop af
        ex (sp),hl
        ret
.prompt:
        ld a,SAV_EDISK
        ld (SAV2_ERR_NR),a
        jp sav2_call.recover

; sav2_trd_on: the gate hooked (in the live variables).
;@ sav2_trd_on()
;@   internal
;@   clobbers A HL
sav2_trd_on:
        ld a,$C3
        ld (SAV2_GATE),a
        ld hl,sav2_trd_hook
        ld (SAV2_GATE+1),hl
        ret

; sav2_trd_rd, sav2_trd_wr: one sector, HL = buffer, D = track, E =
; sector.
;@ sav2_trd_wr()
;@   internal
;@   clobbers all
sav2_trd_wr:
        ld c,6
        jr sav2_trd_rd.rw
;@ sav2_trd_rd()
;@   internal
;@   clobbers all
sav2_trd_rd:
        ld c,5
.rw:
        ld b,1
        jp SAV2_TRD_FN

; sav2_trd_find: the file (sav_name, 9 bytes) in the catalogue (track
; 0, sectors 0-7): Z found, HL = its entry in SAV_SEC.
;@ sav2_trd_find()
;@   internal
;@   clobbers all
sav2_trd_find:
        ld e,0
.sec:   push de
        ld hl,SAV_SEC
        ld d,0
        call sav2_trd_rd
        pop de
        ld hl,SAV_SEC
        ld b,16
.ent:   ld a,(hl)
        or a
        jr z,.none              ; the catalogue's end
        push hl
        push bc
        push de
        ld de,sav_name
        ld b,9
.cmp:   ld a,(de)
        cp (hl)
        jr nz,.ne
        inc hl
        inc de
        djnz .cmp
.ne:    pop de
        pop bc
        pop hl
        ret z
        push bc
        ld bc,16
        add hl,bc
        pop bc
        djnz .ent
        inc e
        ld a,e
        cp 8
        jr c,.sec
.none:  or 1
        ret

; sav2_trd_where: HL = an entry: D = first track, E = first sector; Z
; if it has no sectors.
;@ sav2_trd_where()
;@   internal
;@   clobbers all
sav2_trd_where:
        ld bc,13
        add hl,bc
        ld a,(hl)
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        or a
        ret

; sav2_trd_load_run (guarded): find it (its length ours), read its
; sector into SAV_BUF.
;@ sav2_trd_load_run() -> C=failed:bool, A=error:u8
;@   internal
;@   clobbers all
sav2_trd_load_run:
        ld a,1
        ld (sav_fn),a           ; (a load: check the block after)
        call sav2_trd_on
        call sav2_trd_find
        jr nz,.nf
        push hl
        ld bc,11
        add hl,bc
        ld a,(sav_len)
        cp (hl)
        jr nz,.nf1
        inc hl
        ld a,(sav_len+1)
        cp (hl)
        jr nz,.nf1
        pop hl
        call sav2_trd_where
        jr z,.nf
        ld hl,SAV_BUF
        call sav2_trd_rd
        or a
        ret
.nf1:   pop hl
.nf:    ld a,SAV_ENOTFOUND
        scf
        ret

; sav2_trd_save_run (guarded): the file's sector written in place, or
; a new file after the last (data, catalogue entry, disk information).
;@ sav2_trd_save_run() -> C=failed:bool, A=error:u8
;@   internal
;@   clobbers all
sav2_trd_save_run:
        xor a
        ld (sav_fn),a
        call sav2_trd_on
        call sav2_trd_find
        jr nz,.new
        call sav2_trd_where
        jr z,.new
        ld hl,SAV_BUF
        call sav2_trd_wr
        or a
        ret
.new:   call sav2_trd_info
        ld a,(ix+$7)
        cp $10                  ; a TR-DOS disk
        jp nz,.full
        ld a,(ix+$4)            ; files
        cp 128
        jp nc,.full
        ld (sav_trd_idx),a
        ld a,(ix+$5)            ; free sectors
        or (ix+$6)
        jp z,.full
        ld e,(ix+$1)            ; the first free sector, track: ours
        ld d,(ix+$2)
        ld (sav_trd_pos),de
        ld hl,SAV_BUF           ; 1. the data
        call sav2_trd_wr
        ld a,(sav_trd_idx)      ; 2. the catalogue entry
        rrca
        rrca
        rrca
        rrca
        and 15
        ld e,a
        ld d,0
        push de
        ld hl,SAV_SEC
        call sav2_trd_rd
        ld a,(sav_trd_idx)
        and 15
        add a,a
        add a,a
        add a,a
        add a,a
        ld e,a
        ld d,0
        ld hl,SAV_SEC
        add hl,de
        ex de,hl
        ld hl,sav_name
        ld bc,9
        ldir                    ; the name and type
        ex de,hl
        ld (hl),SAV_BUF & $FF   ; the start
        inc hl
        ld (hl),SAV_BUF >> 8
        inc hl
        ld de,(sav_len)         ; the length
        ld (hl),e
        inc hl
        ld (hl),d
        inc hl
        ld (hl),1               ; 1 sector
        inc hl
        ld de,(sav_trd_pos)
        ld (hl),e
        inc hl
        ld (hl),d
        pop de
        ld hl,SAV_SEC
        call sav2_trd_wr
        call sav2_trd_info      ; 3. the disk information
        inc (ix+$4)
        ld l,(ix+$5)
        ld h,(ix+$6)
        dec hl
        ld (ix+$5),l
        ld (ix+$6),h
        ld a,(ix+$1)
        inc a
        and 15
        ld (ix+$1),a
        jr nz,.same
        inc (ix+$2)
.same:  ld hl,SAV_SEC
        ld de,$0008
        call sav2_trd_wr
        or a
        ret
.full:  ld a,SAV_EFULL
        scf
        ret

; sav2_trd_info: track 0 sector 8 into SAV_SEC; IX = its byte $E0.
;@ sav2_trd_info()
;@   internal
;@   clobbers all
sav2_trd_info:
        ld hl,SAV_SEC
        ld de,$0008
        call sav2_trd_rd
        ld ix,SAV_SEC+$E0
        ret

; (SAV_BUF's room; at the end, where [kit] strip does not take it for
; code running into the first routine)
        assert SAV_MAX <= 248
