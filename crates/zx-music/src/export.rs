//! Getting music and effects into a game: assembler sources to INCLUDE or
//! paste, binaries, and a demo tape for the 128K.

use std::fmt::Write as _;

use crate::beeper::{self, SoundEffect};
use crate::model::Song;
use crate::pt3::{CompileError, to_pt3};
use crate::z80player::{PlayerConfig, player_source};

/// `DB` lines for `bytes` under `label` (16 bytes a line).
pub fn bytes_asm(label: &str, bytes: &[u8]) -> String {
    let mut s = format!("{label}:\n");
    for chunk in bytes.chunks(16) {
        let v: Vec<String> = chunk.iter().map(|b| format!("#{b:02X}")).collect();
        let _ = writeln!(s, "        DB {}", v.join(","));
    }
    s
}

/// The PT3 module of `song` as `DB` lines under `label`, with a comment
/// naming the song.
pub fn song_asm(song: &Song, label: &str) -> Result<String, CompileError> {
    let m = to_pt3(song)?;
    Ok(format!("; \"{}\" by {} ({} bytes, PT3)\n{}", song.title, song.author, m.len(), bytes_asm(label, &m)))
}

/// Sound effect data for the beeper engine, one label per effect
/// (`prefix` + name).
pub fn effects_asm(effects: &[SoundEffect], prefix: &str) -> Result<String, String> {
    let mut s = String::from("; beeper effects (zx-music): ld hl,label / call beep_play\n");
    for e in effects {
        let name: String = e.name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        s.push_str(&bytes_asm(&format!("{prefix}{name}"), &e.to_bytes()?));
    }
    Ok(s)
}

/// Everything a game needs for AY music, as one source: the player (with
/// the note tables the songs use) and the songs under their labels.
pub fn music_asm(songs: &[(&str, &Song)], org: Option<u16>) -> Result<String, CompileError> {
    let modules: Vec<Vec<u8>> = songs.iter().map(|(_, s)| to_pt3(s)).collect::<Result<_, _>>()?;
    let refs: Vec<&[u8]> = modules.iter().map(|m| m.as_slice()).collect();
    let mut config = PlayerConfig::for_modules(&refs);
    config.org = org;
    let mut s = player_source(&config);
    s.push('\n');
    for ((label, song), _) in songs.iter().zip(&modules) {
        s.push_str(&song_asm(song, label)?);
    }
    Ok(s)
}

/// The beeper engine and effects as one source.
pub fn beeper_asm(effects: &[SoundEffect], org: Option<u16>) -> Result<String, String> {
    let mut s = beeper::engine_source(org);
    s.push('\n');
    s.push_str(&effects_asm(effects, "sfx_")?);
    Ok(s)
}

/// An assembled routine: the bytes from `org` and its entry points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binary {
    pub org: u16,
    pub bytes: Vec<u8>,
    pub symbols: Vec<(String, u16)>,
}

impl Binary {
    pub fn symbol(&self, name: &str) -> Option<u16> {
        self.symbols.iter().find(|(n, _)| n == name).map(|s| s.1)
    }
}

fn assemble(src: &str, org: u16) -> Result<Binary, String> {
    let a = z80_asm::assemble(src).map_err(|e| e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n"))?;
    let end = a.chunks.iter().map(|(at, b)| *at as usize + b.len()).max().unwrap_or(org as usize);
    let mut bytes = vec![0u8; end - org as usize];
    for (at, b) in &a.chunks {
        let o = *at as usize - org as usize;
        bytes[o..o + b.len()].copy_from_slice(b);
    }
    let symbols = a.symbols.iter().filter(|(n, _)| n.starts_with("pt3_") || n.starts_with("beep_") || n.starts_with("sfx_")).cloned().collect();
    Ok(Binary { org, bytes, symbols })
}

/// The PT3 player assembled at `org` (variables included at the end),
/// with the note tables `config` selects.
pub fn player_binary(config: &PlayerConfig, org: u16) -> Result<Binary, String> {
    let mut c = config.clone();
    c.org = Some(org);
    assemble(&player_source(&c), org)
}

/// The beeper engine assembled at `org`.
pub fn beeper_binary(org: u16) -> Result<Binary, String> {
    assemble(&beeper::engine_source(Some(org)), org)
}

/// Where the demo puts things.
pub const DEMO_ORG: u16 = 0x8000;

/// A `.tap` that plays `song` on a 128K (or a 48K with an AY interface):
/// a BASIC loader, then one CODE block with a small program, the player
/// and the module. It prints the title and plays until a key is pressed,
/// then returns to BASIC. The tune runs from an IM 2 interrupt.
pub fn demo_tap(song: &Song) -> Result<Vec<u8>, String> {
    Ok(demo_assembly(song)?.to_tap("ayDemo"))
}

/// The demo program's source (see [`demo_tap`]).
pub fn demo_source(song: &Song) -> Result<String, String> {
    let module = to_pt3(song).map_err(|e| e.to_string())?;
    let mut config = PlayerConfig::for_modules(&[&module]);
    config.org = None;
    let text = |s: &str| -> String { s.chars().filter(|c| (' '..='~').contains(c)).take(32).collect() };
    let mut s = format!(
        "; zx-music demo: plays a PT3 module, any key returns to BASIC.
        ORG #{DEMO_ORG:04X}
demo:   di
        ld (demo_sp),sp
        ld a,(#5B5C)            ; 128K: page in the 48 BASIC ROM for printing
        ld (demo_bank),a
        or #10
        ld bc,#7FFD
        ld (#5B5C),a
        out (c),a
        ei
        ld a,2                  ; print to the upper screen
        call #1601
        ld hl,demo_text
demo_pr:
        ld a,(hl)
        or a
        jr z,demo_init
        rst #10
        inc hl
        jr demo_pr
demo_init:
        di
        ld hl,demo_module
        call pt3_init
        ld a,demo_vectors/256
        ld i,a
        im 2
        ei
demo_rel:                       ; wait for the keys to be released
        halt
        xor a
        in a,(#FE)
        cpl
        and #1F
        jr nz,demo_rel
demo_loop:
        halt
        xor a
        in a,(#FE)
        cpl
        and #1F
        jr z,demo_loop
        di
        call pt3_mute
        ld a,#3F
        ld i,a
        im 1
        ld a,(demo_bank)
        ld bc,#7FFD
        ld (#5B5C),a
        out (c),a
        ld sp,(demo_sp)
        ei
        ret

demo_isr:
        push af
        push bc
        push de
        push hl
        push ix
        call pt3_play
demo_played:
        ld a,(pt3_regs+8)       ; border: channel A volume
        rra
        rra
        and 7
        out (#FE),a
        pop ix
        pop hl
        pop de
        pop bc
        pop af
        ei
        reti

demo_sp:
        DW 0
demo_bank:
        DB 0
demo_text:
        DB 22,2,2,\"zx-music PT3 player demo\"
        DB 22,5,2,\"{}\"
        DB 22,6,2,\"by {}\"
        DB 22,9,2,\"{} bytes of music\"
        DB 22,10,2,\"player called 50 times a second\"
        DB 22,13,2,\"Press any key to stop\",0

",
        text(&song.title).replace('"', "'"),
        text(&song.author).replace('"', "'"),
        module.len()
    );
    s.push_str(&player_source(&config));
    s.push('\n');
    s.push_str(&bytes_asm("demo_module", &module));
    // IM 2: a 257-byte table at a page boundary P*256 filled with P+1; the
    // handler jump at (P+1)*257, just after the table.
    s.push_str(
        "
        ALIGN 256
demo_vectors:
        DS 257,demo_vectors/256+1
        DS (demo_vectors/256+1)*257-$
        jp demo_isr
demo_end:
",
    );
    Ok(s)
}

fn demo_assembly(song: &Song) -> Result<z80_asm::Assembly, String> {
    let src = demo_source(song)?;
    let a = z80_asm::assemble(&src).map_err(|e| e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n"))?;
    let end = a.symbol("demo_end").unwrap_or(0) as usize;
    if end > 0xF000 {
        return Err("song too long for the demo".into());
    }
    Ok(a)
}
