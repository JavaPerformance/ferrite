//! esxDOS on the emulated machine. The firmware is not ours to distribute:
//! these tests read it from /root/thingy/third_party/esxdos/0.8.9 (or
//! $ESXDOS_DIR) and skip when it is missing.
mod common;
use common::*;
use zx::{Key, Machine, Model};

fn esxdos() -> Option<std::path::PathBuf> {
    let dir: std::path::PathBuf = std::env::var("ESXDOS_DIR").unwrap_or("/root/thingy/third_party/esxdos/0.8.9".into()).into();
    dir.join("ESXMMC.BIN").exists().then_some(dir)
}

fn files(dir: &std::path::Path, prefix: &str, out: &mut Vec<(String, Vec<u8>)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for p in entries {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        if p.is_dir() {
            files(&p, &path, out);
        } else {
            out.push((path, std::fs::read(&p).unwrap()));
        }
    }
}

fn machine(model: Model) -> Option<Machine> {
    let dir = esxdos()?;
    let mut card = Vec::new();
    files(&dir.join("SYS"), "SYS", &mut card);
    files(&dir.join("BIN"), "BIN", &mut card);
    card.push(("TMP/.keep".into(), Vec::new()));
    card.push(("hello.tap".into(), include_bytes!("data/hello.tap").to_vec()));
    let image = zx::divmmc::fat::card_image(&card, 64).unwrap();
    let mut m = Machine::new(model);
    m.attach_divmmc(std::fs::read(dir.join("ESXMMC.BIN")).unwrap(), 128).unwrap();
    m.divmmc_insert_card(0, image).unwrap();
    Some(m)
}

#[test]
fn esxdos_boots_and_loads_a_tape_48k() {
    let Some(mut m) = machine(Model::Spectrum48k) else {
        eprintln!("SKIPPED: no esxDOS firmware");
        return;
    };
    let f = run_until(&mut m, 50 * 30, |m| screen_contains(m, "© 1982 Sinclair Research Ltd"));
    assert!(f.is_some(), "boot:\n{}", screen_text(&m).join("\n"));
    eprintln!("esxDOS boot finished after {} frames", f.unwrap());
    // .tapein hello.tap, then LOAD "" — typed in 48K BASIC.
    run_frames(&mut m, 20);
    // ".tapein hello.tap": '.' needs SYM+M in K mode is fine as a char;
    // keywords come out of K mode: type the dot command as text.
    type_text(&mut m, ".tapein hello.tap\n");
    run_frames(&mut m, 100);
    tap_keys(&mut m, &[Key::J]);
    type_text(&mut m, "\"\"\n");
    let ok = run_until(&mut m, 50 * 60, |m| screen_contains(m, "HELLO"));
    assert!(ok.is_some(), "after .tapein + LOAD:\n{}", screen_text(&m).join("\n"));
}

#[test]
fn esxdos_with_turbo_and_states() {
    let Some(mut m) = machine(Model::Spectrum128k) else {
        eprintln!("SKIPPED: no esxDOS firmware");
        return;
    };
    m.set_cpu_speed(16);
    // esxDOS boots into 48K BASIC by design (".128" switches to 128K mode).
    let f = run_until(&mut m, 50 * 30, |m| screen_contains(m, "© 1982 Sinclair Research Ltd"));
    assert!(f.is_some(), "128K boot with esxDOS:\n{}", screen_text(&m).join("\n"));
    eprintln!("128K + esxDOS at 16x: BASIC after {} frames", f.unwrap());
    let st = m.save_state();
    let mut n = machine(Model::Spectrum128k).unwrap();
    n.load_state(&st).unwrap();
    run_frames(&mut m, 30);
    run_frames(&mut n, 30);
    assert!(m.framebuffer() == n.framebuffer());
}
