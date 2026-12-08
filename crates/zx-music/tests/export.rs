//! Export helpers: sources that assemble, binaries, and the demo tape on
//! the emulated 128K.
mod common;

use common::*;
use zx::{Key, Machine, Model, StopReason};
use zx_music::export::*;
use zx_music::*;

static ROM_48: &[u8] = include_bytes!("../../../roms/48.rom");

fn screen_text(m: &Machine) -> Vec<String> {
    let font = &ROM_48[0x3D00..0x4000];
    (0..24u16)
        .map(|row| {
            let mut s = String::new();
            for col in 0..32u16 {
                let mut cell = [0u8; 8];
                for (i, b) in cell.iter_mut().enumerate() {
                    let y = row * 8 + i as u16;
                    *b = m.peek(0x4000 | ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col);
                }
                let found = (0..96).find(|&c| {
                    let g = &font[c * 8..c * 8 + 8];
                    g == cell || g.iter().zip(cell.iter()).all(|(a, b)| *a == !*b)
                });
                s.push(found.map_or('?', |c| (b' ' + c as u8) as char));
            }
            s.trim_end().to_string()
        })
        .collect()
}

fn on_screen(m: &Machine, needle: &str) -> bool {
    screen_text(m).iter().any(|l| l.contains(needle))
}

#[test]
fn demo_tap_plays_on_128k_and_returns_to_basic() {
    let song = demo_song();
    let tap = demo_tap(&song).unwrap();
    std::fs::write(scratch_dir().join("zx-music-demo.tap"), &tap).unwrap();
    let asm = z80_asm::assemble(&demo_source(&song).unwrap()).unwrap();
    let play = asm.symbol("pt3_play").unwrap();
    let played = asm.symbol("demo_played").unwrap();
    let mut m = Machine::new(Model::Spectrum128k);
    m.load_file("demo.tap", &tap).unwrap();
    let up = (0..3000).find(|_| {
        m.run_frame();
        on_screen(&m, "Press any key to stop")
    });
    assert!(up.is_some(), "demo did not start:\n{}", screen_text(&m).join("\n"));
    assert!(on_screen(&m, "Ferrite demo") && on_screen(&m, "by zx-music"), "{}", screen_text(&m).join("\n"));
    // From the next play call on, the AY gets exactly what the Rust player
    // computes (frame by frame, from the start of the song: the demo's
    // init ran a few frames ago, so line the frames up by the first one).
    let mut rust = Pt3Player::new(&to_pt3(&song).unwrap());
    let expected: Vec<AyFrame> = rust.frames(2000);
    m.set_breakpoints(&[play, played]);
    let mut got: Vec<[u8; 16]> = Vec::new();
    while got.len() < 600 {
        let st = m.run_frame();
        if st.breakpoint
            && let Some(StopReason::Breakpoint { pc }) = m.stop_reason()
            && pc == played
        {
            got.push(m.ay_registers().unwrap());
        }
    }
    m.set_breakpoints(&[]);
    // Which frame of the song is the first captured one?
    let mut shape = 0;
    let masked_all: Vec<[u8; 16]> = expected
        .iter()
        .map(|f| {
            if let Some(s) = f.envelope_shape() {
                shape = s;
            }
            masked(&f.regs, shape)
        })
        .collect();
    let first = (0..200).find(|&k| masked_all[k..k + 600].iter().zip(&got).all(|(a, b)| a[..13] == b[..13]));
    assert!(first.is_some(), "the demo's AY registers do not follow the song");
    // Any key: back to BASIC.
    m.key(Key::Space, true);
    let back = (0..200).find(|_| {
        m.run_frame();
        on_screen(&m, "0 OK")
    });
    m.key(Key::Space, false);
    assert!(back.is_some(), "no return to BASIC:\n{}", screen_text(&m).join("\n"));
    let regs = m.ay_registers().unwrap();
    assert_eq!(&regs[8..11], &[0, 0, 0], "muted");
    eprintln!("demo tape: {} bytes, started after {} frames", tap.len(), up.unwrap());
}

#[test]
fn sources_assemble() {
    let song = demo_song();
    let other = random_song(7, 3, 7);
    let src = music_asm(&[("music_title", &song), ("music_level1", &other)], Some(0x8000)).unwrap();
    let a = z80_asm::assemble(&src).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(a.symbol("music_title").is_some() && a.symbol("music_level1").is_some() && a.symbol("pt3_play").is_some());
    // The module bytes are in the assembly as written.
    let m = to_pt3(&song).unwrap();
    let at = a.symbol("music_title").unwrap();
    for (i, &b) in m.iter().enumerate() {
        assert_eq!(a.bytes_at(at + i as u16), Some(b));
    }
    let fx = beeper_asm(&beeper::SoundEffect::presets(), Some(0x9000)).unwrap();
    let b = z80_asm::assemble(&fx).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(b.symbol("sfx_jump").is_some() && b.symbol("beep_play").is_some());
    let pb = player_binary(&z80player::PlayerConfig::default(), 0xC000).unwrap();
    assert_eq!(pb.symbol("pt3_init"), Some(0xC000));
    let eb = beeper_binary(0xF000).unwrap();
    assert_eq!(eb.symbol("beep_play"), Some(0xF000));
    std::fs::write(scratch_dir().join("music.asm"), &src).unwrap();
    std::fs::write(scratch_dir().join("sfx.asm"), &fx).unwrap();
}
