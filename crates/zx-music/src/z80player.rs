//! Ferrite's Z80 PT3 player: assembler source for z80-asm (and other
//! assemblers that take the common Pasmo / sjasmplus syntax: every label is
//! global and starts with `pt3_`).
//!
//! ```text
//!         ld hl,module
//!         call pt3_init       ; once (also silences the AY)
//! frame:  halt
//!         call pt3_play       ; once per interrupt
//!         ...
//!         call pt3_mute       ; silence (pt3_init again to restart)
//! ```
//!
//! * `pt3_init`: HL = module address (any address; the module is read in
//!   place). Selects the note and volume tables for the module's version.
//! * `pt3_play`: one frame: reads the patterns when a row is due, computes
//!   the registers and writes R0-R12 (and R13 when an envelope starts)
//!   through ports 0xFFFD / 0xBFFD.
//! * `pt3_mute`: volumes to 0.
//! * `pt3_setup` (byte): set bit 0 to stop at the end of the song instead
//!   of looping (the player then stays silent); bit 7 is set every time
//!   the end is reached. `pt3_init` clears bit 7 only.
//!
//! The routines use AF, BC, DE, HL and IX, and preserve IY and the
//! alternate registers. Interrupts may stay enabled. The code must be in
//! RAM (it keeps its variables in its own area, see
//! [`PlayerConfig::vars`]).
//!
//! The register writes are exactly those of [`crate::Pt3Player`] (the
//! tests run both side by side on the emulated 128K).

use crate::tables::{ToneTableVariant, VOLUME_33, VOLUME_35};

/// How to build the player source.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PlayerConfig {
    /// `ORG` at the start; `None` writes none (to paste into a program).
    pub org: Option<u16>,
    /// Note tables to include (192 bytes each). Empty means all seven. A
    /// module that needs a table that is not included plays with the first
    /// one.
    pub tables: Vec<ToneTableVariant>,
    /// Address of the variables and the 256-byte volume table (about 380
    /// bytes, uninitialised RAM). `None` puts them after the code, as `DS`.
    pub vars: Option<u16>,
}

impl PlayerConfig {
    /// A player for these modules: only the note tables they use.
    pub fn for_modules(modules: &[&[u8]]) -> PlayerConfig {
        let mut tables: Vec<ToneTableVariant> = modules
            .iter()
            .map(|m| ToneTableVariant::select(m.get(99).copied().unwrap_or(0), crate::module_version(m)))
            .collect();
        tables.sort();
        tables.dedup();
        PlayerConfig { org: None, tables, vars: None }
    }

    pub fn with_org(mut self, org: u16) -> PlayerConfig {
        self.org = Some(org);
        self
    }

    fn included(&self) -> Vec<ToneTableVariant> {
        if self.tables.is_empty() { ToneTableVariant::ALL.to_vec() } else { self.tables.clone() }
    }
}

/// Bytes of variables (channel structures, registers, volume table).
pub const VARS_SIZE: usize = VARS_LEN + 256;
const VARS_LEN: usize = 3 * 32 + 46;

/// The player source for `config`.
pub fn player_source(config: &PlayerConfig) -> String {
    let mut s = String::new();
    s.push_str("; Ferrite PT3 player (zx-music). Pro Tracker 3.x / Vortex Tracker II modules.\n");
    s.push_str("; pt3_init: HL = module.  pt3_play: once per frame.  pt3_mute: silence.\n");
    s.push_str("; pt3_setup: bit 0 = stop at the end, bit 7 = end reached.\n");
    s.push_str("; Uses AF BC DE HL IX; keeps IY and the alternate registers.\n\n");
    if let Some(org) = config.org {
        s.push_str(&format!("        ORG #{org:04X}\n\n"));
    }
    s.push_str(PLAYER_CODE);
    // Note table selection: index = table * 2 + (version < 4).
    let inc = config.included();
    s.push_str("\n; note tables: by (table number & 3) * 2 + old version\npt3_ntsel:\n");
    for t in 0..4u8 {
        for old in [false, true] {
            let v = ToneTableVariant::select(t, if old { 3 } else { 6 });
            let use_v = if inc.contains(&v) { v } else { inc[0] };
            s.push_str(&format!("        DW pt3_nt{}\n", use_v.index()));
        }
    }
    for v in &inc {
        s.push_str(&format!("; {}\npt3_nt{}:\n", v.name(), v.index()));
        for chunk in v.periods().chunks(12) {
            let words: Vec<String> = chunk.iter().map(|p| format!("#{p:03X}")).collect();
            s.push_str(&format!("        DW {}\n", words.join(",")));
        }
    }
    // Volume tables as increment masks: bit a-1 of row v set when
    // vol[v][a] = vol[v][a-1] + 1.
    for (name, t) in [("pt3_vt35", &VOLUME_35), ("pt3_vt33", &VOLUME_33)] {
        s.push_str(&format!("{name}:\n"));
        let words: Vec<String> = (1..16)
            .map(|v| {
                let mut m = 0u16;
                for a in 1..16 {
                    if t[v][a] > t[v][a - 1] {
                        m |= 1 << (a - 1);
                    }
                }
                format!("#{m:04X}")
            })
            .collect();
        s.push_str(&format!("        DW {}\n", words[..8].join(",")));
        s.push_str(&format!("        DW {}\n", words[8..].join(",")));
    }
    s.push_str("pt3_code_end:\n\n");
    match config.vars {
        Some(a) => s.push_str(&format!("pt3_vars EQU #{a:04X}\n")),
        None => s.push_str(&format!("pt3_vars:\n        DS {VARS_SIZE}\n")),
    }
    s.push_str(VARS_LAYOUT);
    s
}

/// Channel structure offsets and variables (relative to pt3_vars).
const VARS_LAYOUT: &str = "
; channel structure (IX)
pt3_PTR     EQU 0       ; stream address
pt3_NOTE    EQU 2
pt3_SLNOTE  EQU 3       ; portamento target
pt3_SMP     EQU 4       ; sample address
pt3_ORN     EQU 6       ; ornament address
pt3_VOL     EQU 8       ; volume * 16
pt3_FLAGS   EQU 9       ; bit 0 sounding, bit 2 plain glissando
pt3_ENV     EQU 10      ; #10 when the envelope is on
pt3_SKIP    EQU 11      ; rows per event
pt3_SKIPCNT EQU 12
pt3_SLDEL   EQU 13
pt3_SLSTEP  EQU 14
pt3_DELTA   EQU 16
pt3_ONDEL   EQU 18
pt3_OFFDEL  EQU 19
; reset by a note (11 bytes)
pt3_SPOS    EQU 20
pt3_OPOS    EQU 21
pt3_SLCNT   EQU 22
pt3_SLIDE   EQU 23
pt3_ONOFF   EQU 25
pt3_TACC    EQU 26
pt3_AMPSL   EQU 28
pt3_NOISESL EQU 29
pt3_ENVSL   EQU 30

pt3_chA      EQU pt3_vars
pt3_chB      EQU pt3_vars+32
pt3_chC      EQU pt3_vars+64
pt3_regs     EQU pt3_vars+96     ; R0-R13
pt3_base     EQU pt3_vars+110
pt3_samptrs  EQU pt3_vars+112
pt3_ornptrs  EQU pt3_vars+114
pt3_patptr   EQU pt3_vars+116
pt3_posptr   EQU pt3_vars+118
pt3_looppos  EQU pt3_vars+120
pt3_nt       EQU pt3_vars+122
pt3_envbase  EQU pt3_vars+124
pt3_envslide EQU pt3_vars+126
pt3_envadd   EQU pt3_vars+128
pt3_prslide  EQU pt3_vars+130
pt3_version  EQU pt3_vars+132
pt3_delay    EQU pt3_vars+133
pt3_delaycnt EQU pt3_vars+134
pt3_noisebase EQU pt3_vars+135
pt3_addnoise EQU pt3_vars+136
pt3_addenv   EQU pt3_vars+137
pt3_envdel   EQU pt3_vars+138
pt3_envdelcnt EQU pt3_vars+139
pt3_prnote   EQU pt3_vars+140
pt3_tmpnote  EQU pt3_vars+141
pt3_volume   EQU pt3_vars+142    ; 256 bytes
pt3_vars_end EQU pt3_vars+398
";

const PLAYER_CODE: &str = r#"pt3_init:
        jp pt3_init_
pt3_play:
        jp pt3_play_
pt3_mute:
        xor a
        ld (pt3_regs+8),a
        ld (pt3_regs+9),a
        ld (pt3_regs+10),a
        dec a
        ld (pt3_regs+13),a
        jp pt3_out
pt3_setup:
        DB 0

pt3_empty_orn:                  ; ornament 0,1,0; its first byte ends a stream
        DB 0,1,0
pt3_empty_smp:                  ; one silent tick
        DB 0,1,#01,#90,0,0

pt3_init_:
        push hl
        ld hl,pt3_vars
        ld de,pt3_vars+1
        ld bc,141
        ld (hl),0
        ldir
        pop hl
        ld (pt3_base),hl
        push hl
        pop ix
        ld a,(pt3_setup)
        and #7F
        ld (pt3_setup),a
        ld a,(ix+13)            ; "ProTracker 3.x": version digit
        sub '0'
        cp 10
        jr c,pt3_init_v
        ld a,6
pt3_init_v:
        ld (pt3_version),a
        ld a,(ix+100)
        ld (pt3_delay),a
        ld a,1
        ld (pt3_delaycnt),a
        ld de,200
        add hl,de
        ld (pt3_posptr),hl
        inc hl
        ld e,(ix+102)
        ld d,0
        add hl,de
        ld (pt3_looppos),hl
        ld de,(pt3_base)
        ld l,(ix+103)
        ld h,(ix+104)
        add hl,de
        ld (pt3_patptr),hl
        ld hl,105
        add hl,de
        ld (pt3_samptrs),hl
        ld hl,169
        add hl,de
        ld (pt3_ornptrs),hl
        ; note table
        ld a,(pt3_version)
        cp 4
        ld a,(ix+99)
        rla                     ; table * 2 + (version < 4)
        and 7
        add a,a
        ld l,a
        ld h,0
        ld de,pt3_ntsel
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ld (pt3_nt),hl
        ; volume table from increment masks
        ld hl,pt3_vt35
        ld a,(pt3_version)
        cp 5
        jr nc,pt3_init_vt
        ld hl,pt3_vt33
pt3_init_vt:
        ld ix,pt3_volume
        ld b,16
        xor a
pt3_init_v0:
        ld (ix+0),a
        inc ix
        djnz pt3_init_v0
        ld d,15
pt3_init_row:
        ld c,(hl)
        inc hl
        ld b,(hl)
        inc hl
        xor a
        ld (ix+0),a
        inc ix
        ld e,15
pt3_init_col:
        srl b
        rr c
        adc a,0
        ld (ix+0),a
        inc ix
        dec e
        jr nz,pt3_init_col
        dec d
        jr nz,pt3_init_row
        ; channels
        ld ix,pt3_chA
        call pt3_init_ch
        ld ix,pt3_chB
        call pt3_init_ch
        ld ix,pt3_chC
        call pt3_init_ch
        ld a,#FF
        ld (pt3_regs+13),a
        jp pt3_out

pt3_init_ch:
        ld hl,pt3_empty_orn
        ld (ix+pt3_PTR),l
        ld (ix+pt3_PTR+1),h
        ld (ix+pt3_ORN),l
        ld (ix+pt3_ORN+1),h
        ld hl,pt3_empty_smp
        ld (ix+pt3_SMP),l
        ld (ix+pt3_SMP+1),h
        ld (ix+pt3_VOL),#F0
        ld (ix+pt3_SKIP),1
        ld (ix+pt3_SKIPCNT),1
        ret

pt3_play_:
        xor a
        ld (pt3_addenv),a
        ld (pt3_regs+7),a
        dec a
        ld (pt3_regs+13),a
        ld hl,pt3_delaycnt
        dec (hl)
        jp nz,pt3_calc
        ld ix,pt3_chA
        dec (ix+pt3_SKIPCNT)
        jr nz,pt3_play_b
        ld l,(ix+pt3_PTR)
        ld h,(ix+pt3_PTR+1)
        ld a,(hl)
        or a
        jr nz,pt3_play_a
        ; end of pattern: next position
        ld (pt3_noisebase),a
        ld hl,(pt3_posptr)
        inc hl
        ld a,(hl)
        cp #FF
        jr nz,pt3_play_pos
        ld a,(pt3_setup)
        or #80
        ld (pt3_setup),a
        rra
        jr nc,pt3_play_loop
        ld a,1                  ; stop: stay at the end
        ld (pt3_delaycnt),a
        ld (ix+pt3_SKIPCNT),a
        jp pt3_mute
pt3_play_loop:
        ld hl,(pt3_looppos)
        ld a,(hl)
pt3_play_pos:
        ld (pt3_posptr),hl
        ld l,a
        ld h,0
        add hl,hl
        ld de,(pt3_patptr)
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        push hl
        ld hl,(pt3_base)
        add hl,de
        ld (pt3_chA+pt3_PTR),hl
        pop hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        push hl
        ld hl,(pt3_base)
        add hl,de
        ld (pt3_chB+pt3_PTR),hl
        pop hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld hl,(pt3_base)
        add hl,de
        ld (pt3_chC+pt3_PTR),hl
pt3_play_a:
        call pt3_interp
pt3_play_b:
        ld ix,pt3_chB
        dec (ix+pt3_SKIPCNT)
        call z,pt3_interp
        ld ix,pt3_chC
        dec (ix+pt3_SKIPCNT)
        call z,pt3_interp
        ld a,(pt3_delay)
        ld (pt3_delaycnt),a

pt3_calc:
        ld ix,pt3_chA
        ld hl,(pt3_regs+0)
        call pt3_chregs
        ld (pt3_regs+0),hl
        ld (pt3_regs+8),a
        ld ix,pt3_chB
        ld hl,(pt3_regs+2)
        call pt3_chregs
        ld (pt3_regs+2),hl
        ld (pt3_regs+9),a
        ld ix,pt3_chC
        ld hl,(pt3_regs+4)
        call pt3_chregs
        ld (pt3_regs+4),hl
        ld (pt3_regs+10),a
        ld a,(pt3_noisebase)
        ld hl,pt3_addnoise
        add a,(hl)
        and 31
        ld (pt3_regs+6),a
        ld a,(pt3_addenv)       ; envelope period: base + offsets + slide
        ld e,a
        add a,a
        sbc a,a
        ld d,a
        ld hl,(pt3_envbase)
        add hl,de
        ld de,(pt3_envslide)
        add hl,de
        ld (pt3_regs+11),hl
        ld hl,pt3_envdelcnt
        ld a,(hl)
        or a
        jr z,pt3_out
        dec (hl)
        jr nz,pt3_out
        ld a,(pt3_envdel)
        ld (hl),a
        ld hl,(pt3_envslide)
        ld de,(pt3_envadd)
        add hl,de
        ld (pt3_envslide),hl

pt3_out:                        ; R0-R12, then R13 unless it is #FF
        ld hl,pt3_regs
        ld de,#FFC0
        ld c,#FD
        xor a
        ld b,d
        out (c),a               ; select R0
        ld b,e
        outi                    ; B becomes #BF first: OUT (#BFFD),(HL)
        inc a
        ld b,d
        out (c),a
        ld b,e
        outi
        inc a
        ld b,d
        out (c),a
        ld b,e
        outi
        inc a
        ld b,d
        out (c),a
        ld b,e
        outi
        inc a
        ld b,d
        out (c),a
        ld b,e
        outi
        inc a
        ld b,d
        out (c),a
        ld b,e
        outi
        inc a
        ld b,d
        out (c),a
        ld b,e
        outi
        inc a
        ld b,d
        out (c),a
        ld b,e
        outi
        inc a
        ld b,d
        out (c),a
        ld b,e
        outi
        inc a
        ld b,d
        out (c),a
        ld b,e
        outi
        inc a
        ld b,d
        out (c),a
        ld b,e
        outi
        inc a
        ld b,d
        out (c),a
        ld b,e
        outi
        inc a
        ld b,d
        out (c),a
        ld b,e
        outi
        ld a,(hl)
        bit 7,a
        ret nz
        ld b,d
        ld e,13
        out (c),e
        ld b,#BF
        out (c),a
        ret

; ---------------------------------------------------------------- patterns

pt3_interp:                     ; one event of the channel at IX
        ld a,(ix+pt3_NOTE)
        ld (pt3_prnote),a
        ld l,(ix+pt3_SLIDE)
        ld h,(ix+pt3_SLIDE+1)
        ld (pt3_prslide),hl
        ld c,(ix+pt3_PTR)
        ld b,(ix+pt3_PTR+1)
        ld a,#FF                ; end marker for the special commands
        push af
pt3_i_next:
        ld a,(bc)
        inc bc
        cp #50
        jr c,pt3_i_low
        cp #B0
        jr c,pt3_i_note
        cp #D0
        jp z,pt3_i_fin
        jr c,pt3_i_bc
        cp #F0
        jr c,pt3_i_sample
        ld (ix+pt3_ENV),0       ; Fx: ornament, envelope off, sample
        and 15
        call pt3_setorn
        ld a,(bc)
        inc bc
        and #FE
        call pt3_setsmp
        jr pt3_i_next
pt3_i_sample:
        sub #D0
        add a,a
        call pt3_setsmp
        jr pt3_i_next
pt3_i_note:
        sub #50
        ld (ix+pt3_NOTE),a
        set 0,(ix+pt3_FLAGS)
        call pt3_restart
        jr pt3_i_fin
pt3_i_bc:
        cp #C0
        jr z,pt3_i_off
        jr nc,pt3_i_vol
        cp #B2
        jr nc,pt3_i_env
        cp #B1
        jr z,pt3_i_skip
        xor a                   ; B0: envelope off
        ld (ix+pt3_ENV),a
        ld (ix+pt3_OPOS),a
        jr pt3_i_next
pt3_i_skip:
        ld a,(bc)
        inc bc
        ld (ix+pt3_SKIP),a
        jr pt3_i_next
pt3_i_env:
        sub #B1
        call pt3_setenv
        jr pt3_i_next
pt3_i_vol:
        rlca
        rlca
        rlca
        rlca
        and #F0
        ld (ix+pt3_VOL),a
        jr pt3_i_next
pt3_i_off:
        res 0,(ix+pt3_FLAGS)
        call pt3_restart
        jr pt3_i_fin
pt3_i_low:
        cp #40
        jr nc,pt3_i_orn
        cp #20
        jr nc,pt3_i_noise
        cp #10
        jr nc,pt3_i_esam
        push af                 ; special command: parameters after the note
        jp pt3_i_next
pt3_i_orn:
        and 15
        call pt3_setorn
        jp pt3_i_next
pt3_i_noise:
        sub #20
        ld (pt3_noisebase),a
        jp pt3_i_next
pt3_i_esam:
        ld (ix+pt3_ENV),0       ; 1x: envelope (x > 0) or off, sample
        ld (ix+pt3_OPOS),0
        and 15
        call nz,pt3_setenv
        ld a,(bc)
        inc bc
        and #FE
        call pt3_setsmp
        jp pt3_i_next

pt3_i_fin:
        ld a,(ix+pt3_SKIP)
        ld (ix+pt3_SKIPCNT),a
pt3_i_spec:                     ; special commands, last first
        pop af
        cp #FF
        jr z,pt3_i_done
        cp 1
        jr z,pt3_s_gliss
        cp 2
        jr z,pt3_s_porta
        cp 3
        jr z,pt3_s_spos
        cp 4
        jr z,pt3_s_opos
        cp 5
        jr z,pt3_s_onoff
        cp 8
        jp z,pt3_s_envsl
        cp 9
        jp z,pt3_s_speed
        jr pt3_i_spec
pt3_i_done:
        ld (ix+pt3_PTR),c
        ld (ix+pt3_PTR+1),b
        ret

pt3_s_spos:
        ld a,(bc)
        inc bc
        ld (ix+pt3_SPOS),a
        jr pt3_i_spec
pt3_s_opos:
        ld a,(bc)
        inc bc
        ld (ix+pt3_OPOS),a
        jr pt3_i_spec
pt3_s_onoff:
        ld a,(bc)
        inc bc
        ld (ix+pt3_ONDEL),a
        ld (ix+pt3_ONOFF),a
        ld a,(bc)
        inc bc
        ld (ix+pt3_OFFDEL),a
        xor a
        ld (ix+pt3_SLCNT),a
        ld (ix+pt3_SLIDE),a
        ld (ix+pt3_SLIDE+1),a
        jr pt3_i_spec

pt3_s_gliss:
        set 2,(ix+pt3_FLAGS)
        ld a,(bc)
        inc bc
        ld (ix+pt3_SLDEL),a
        or a
        jr nz,pt3_s_gl1
        ld a,(pt3_version)      ; delay 0: one step in 3.7+, none before
        cp 7
        ld a,0
        jr c,pt3_s_gl1
        inc a
pt3_s_gl1:
        ld (ix+pt3_SLCNT),a
        ld a,(bc)
        inc bc
        ld (ix+pt3_SLSTEP),a
        ld a,(bc)
        inc bc
        ld (ix+pt3_SLSTEP+1),a
        ld (ix+pt3_ONOFF),0
        jr pt3_i_spec

pt3_s_porta:
        res 2,(ix+pt3_FLAGS)
        ld a,(bc)
        inc bc
        inc bc                  ; skip the stored tone difference
        inc bc
        ld (ix+pt3_SLDEL),a
        ld (ix+pt3_SLCNT),a
        ld a,(ix+pt3_NOTE)
        ld (ix+pt3_SLNOTE),a
        call pt3_period
        push hl
        ld a,(pt3_prnote)
        ld (ix+pt3_NOTE),a
        call pt3_period
        ex de,hl
        pop hl
        or a
        sbc hl,de
        ld (ix+pt3_DELTA),l
        ld (ix+pt3_DELTA+1),h
        ld a,(pt3_version)      ; 3.6+: start from the current slide
        cp 6
        jr c,pt3_s_po1
        ld de,(pt3_prslide)
        ld (ix+pt3_SLIDE),e
        ld (ix+pt3_SLIDE+1),d
pt3_s_po1:
        ld e,(ix+pt3_SLIDE)
        ld d,(ix+pt3_SLIDE+1)
        ld a,(bc)
        inc bc
        ld (ix+pt3_SLSTEP),a
        ld a,(bc)
        inc bc
        ld (ix+pt3_SLSTEP+1),a
        or a
        jr z,pt3_s_po2
        ex de,hl
pt3_s_po2:
        or a
        sbc hl,de
        jp p,pt3_s_po3
        ld a,(ix+pt3_SLSTEP)    ; slide the other way
        neg
        ld (ix+pt3_SLSTEP),a
        ld a,(ix+pt3_SLSTEP+1)
        cpl
        ld (ix+pt3_SLSTEP+1),a
pt3_s_po3:
        ld (ix+pt3_ONOFF),0
        jp pt3_i_spec

pt3_s_envsl:
        ld a,(bc)
        inc bc
        ld (pt3_envdel),a
        ld (pt3_envdelcnt),a
        ld a,(bc)
        inc bc
        ld l,a
        ld a,(bc)
        inc bc
        ld h,a
        ld (pt3_envadd),hl
        jp pt3_i_spec
pt3_s_speed:
        ld a,(bc)
        inc bc
        ld (pt3_delay),a
        jp pt3_i_spec

pt3_restart:                    ; what a note or note off resets
        xor a
        ld (ix+pt3_SPOS),a
        ld (ix+pt3_OPOS),a
        ld (ix+pt3_SLCNT),a
        ld (ix+pt3_SLIDE),a
        ld (ix+pt3_SLIDE+1),a
        ld (ix+pt3_ONOFF),a
        ld (ix+pt3_TACC),a
        ld (ix+pt3_TACC+1),a
        ld (ix+pt3_AMPSL),a
        ld (ix+pt3_NOISESL),a
        ld (ix+pt3_ENVSL),a
        ret

pt3_setsmp:                     ; A = sample * 2
        ld l,a
        ld h,0
        ld de,(pt3_samptrs)
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld hl,(pt3_base)
        add hl,de
        ld (ix+pt3_SMP),l
        ld (ix+pt3_SMP+1),h
        ret

pt3_setorn:                     ; A = ornament
        add a,a
        ld l,a
        ld h,0
        ld de,(pt3_ornptrs)
        add hl,de
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld hl,(pt3_base)
        add hl,de
        ld (ix+pt3_ORN),l
        ld (ix+pt3_ORN+1),h
        ld (ix+pt3_OPOS),0
        ret

pt3_setenv:                     ; A = shape, (BC) = period high, low
        ld (pt3_regs+13),a
        ld (ix+pt3_ENV),#10
        ld a,(bc)
        inc bc
        ld h,a
        ld a,(bc)
        inc bc
        ld l,a
        ld (pt3_envbase),hl
        xor a
        ld (ix+pt3_OPOS),a
        ld (pt3_envdelcnt),a
        ld h,a
        ld l,a
        ld (pt3_envslide),hl
        ret

pt3_period:                     ; A = note -> HL = tone period
        add a,a
        ld l,a
        ld h,0
        ld de,(pt3_nt)
        add hl,de
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        ret

; ---------------------------------------------------------------- registers

pt3_chregs:                     ; IX = channel, HL = its tone register
        push hl                 ; -> HL = tone, A = amplitude
        bit 0,(ix+pt3_FLAGS)
        jr nz,pt3_c_on
        xor a
        ld (pt3_tmpnote),a      ; amplitude 0
        jp pt3_c_mix
pt3_c_on:
        ld l,(ix+pt3_ORN)       ; ornament: offset at the position, advance
        ld h,(ix+pt3_ORN+1)
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld a,(ix+pt3_OPOS)
        ld c,a
        add a,l
        ld l,a
        jr nc,pt3_c_o1
        inc h
pt3_c_o1:
        ld a,c
        inc a
        cp d
        jr c,pt3_c_o2
        ld a,e
pt3_c_o2:
        ld (ix+pt3_OPOS),a
        ld a,(ix+pt3_NOTE)
        add a,(hl)
        jp p,pt3_c_o3
        xor a
pt3_c_o3:
        cp 96
        jr c,pt3_c_o4
        ld a,95
pt3_c_o4:
        add a,a
        ld (pt3_tmpnote),a      ; note * 2
        ld l,(ix+pt3_SMP)       ; sample: tick at the position, advance
        ld h,(ix+pt3_SMP+1)
        ld e,(hl)
        inc hl
        ld d,(hl)
        inc hl
        ld a,(ix+pt3_SPOS)
        ld c,a
        add a,a
        add a,a
        add a,l
        ld l,a
        jr nc,pt3_c_s1
        inc h
pt3_c_s1:
        ld a,c
        inc a
        cp d
        jr c,pt3_c_s2
        ld a,e
pt3_c_s2:
        ld (ix+pt3_SPOS),a
        ld c,(hl)               ; C = tick byte 0, B = tick byte 1
        inc hl
        ld b,(hl)
        inc hl
        ld e,(hl)
        inc hl
        ld d,(hl)
        ld l,(ix+pt3_TACC)
        ld h,(ix+pt3_TACC+1)
        add hl,de
        bit 6,b
        jr z,pt3_c_t1
        ld (ix+pt3_TACC),l
        ld (ix+pt3_TACC+1),h
pt3_c_t1:
        ex de,hl
        ld hl,(pt3_nt)
        ld a,(pt3_tmpnote)
        add a,l
        ld l,a
        jr nc,pt3_c_t2
        inc h
pt3_c_t2:
        ld a,(hl)
        inc hl
        ld h,(hl)
        ld l,a
        add hl,de
        ld e,(ix+pt3_SLIDE)
        ld d,(ix+pt3_SLIDE+1)
        add hl,de
        ld a,h
        and 15
        ld h,a
        ex (sp),hl              ; the result replaces the old tone
        ld a,(ix+pt3_SLCNT)     ; slides
        or a
        jr z,pt3_c_amp
        dec a
        ld (ix+pt3_SLCNT),a
        jr nz,pt3_c_amp
        ld a,(ix+pt3_SLDEL)
        ld (ix+pt3_SLCNT),a
        ld l,(ix+pt3_SLSTEP)
        ld h,(ix+pt3_SLSTEP+1)
        ld a,h
        add hl,de
        ld (ix+pt3_SLIDE),l
        ld (ix+pt3_SLIDE+1),h
        bit 2,(ix+pt3_FLAGS)
        jr nz,pt3_c_amp
        ld e,(ix+pt3_DELTA)     ; portamento: reached the note?
        ld d,(ix+pt3_DELTA+1)
        or a
        jr z,pt3_c_p1
        ex de,hl
pt3_c_p1:
        or a
        sbc hl,de
        jp m,pt3_c_amp
        ld a,(ix+pt3_SLNOTE)
        ld (ix+pt3_NOTE),a
        xor a
        ld (ix+pt3_SLCNT),a
        ld (ix+pt3_SLIDE),a
        ld (ix+pt3_SLIDE+1),a
pt3_c_amp:
        ld a,(ix+pt3_AMPSL)
        bit 7,c
        jr z,pt3_c_a3
        bit 6,c
        jr z,pt3_c_a1
        cp 15
        jr z,pt3_c_a3
        inc a
        jr pt3_c_a2
pt3_c_a1:
        cp #F1
        jr z,pt3_c_a3
        dec a
pt3_c_a2:
        ld (ix+pt3_AMPSL),a
pt3_c_a3:
        ld e,a
        ld a,b
        and 15
        add a,e
        jp p,pt3_c_a4
        xor a
pt3_c_a4:
        cp 16
        jr c,pt3_c_a5
        ld a,15
pt3_c_a5:
        or (ix+pt3_VOL)
        ld l,a
        ld h,0
        ld de,pt3_volume
        add hl,de
        ld a,(hl)
        bit 0,c
        jr nz,pt3_c_a6
        or (ix+pt3_ENV)
pt3_c_a6:
        ld (pt3_tmpnote),a      ; amplitude
        ld a,c
        srl a
        bit 7,b
        jr z,pt3_c_noise
        and 31                  ; envelope offset, -16..15
        bit 4,a
        jr z,pt3_c_e1
        or #E0
pt3_c_e1:
        add a,(ix+pt3_ENVSL)
        bit 5,b
        jr z,pt3_c_e2
        ld (ix+pt3_ENVSL),a
pt3_c_e2:
        ld hl,pt3_addenv
        add a,(hl)
        ld (hl),a
        jr pt3_c_tm
pt3_c_noise:
        add a,(ix+pt3_NOISESL)
        ld (pt3_addnoise),a
        bit 5,b
        jr z,pt3_c_tm
        ld (ix+pt3_NOISESL),a
pt3_c_tm:
        ld a,b                  ; tone / noise off bits for the mixer
        srl a
        and #48
pt3_c_mix:
        ld hl,pt3_regs+7
        or (hl)
        srl a
        ld (hl),a
        ld a,(ix+pt3_ONOFF)     ; on/off gating
        or a
        jr z,pt3_c_done
        dec a
        ld (ix+pt3_ONOFF),a
        jr nz,pt3_c_done
        ld a,(ix+pt3_FLAGS)
        xor 1
        ld (ix+pt3_FLAGS),a
        rrca
        ld a,(ix+pt3_ONDEL)
        jr c,pt3_c_on1
        ld a,(ix+pt3_OFFDEL)
pt3_c_on1:
        ld (ix+pt3_ONOFF),a
pt3_c_done:
        pop hl
        ld a,(pt3_tmpnote)
        ret
"#;
