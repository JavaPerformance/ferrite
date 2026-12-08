//! ZX Printer, Interface 1 + Microdrives through the real ROMs.
mod common;
use common::*;
use zx::{Key, Machine, Model};

#[test]
fn zx_printer_copy_prints_the_screen() {
    let mut m = boot(Model::Spectrum48k);
    m.attach_printer(false);
    tap_keys(&mut m, &[Key::P]); // PRINT
    type_text(&mut m, "\"FERRITE PRINTS\"\n");
    run_frames(&mut m, 20);
    tap_keys(&mut m, &[Key::Z]); // COPY (K mode)
    tap_keys(&mut m, &[Key::Enter]);
    let done = run_until(&mut m, 50 * 30, |m| m.printer_png().is_some_and(|(_, rows)| rows >= 176) && screen_contains(m, "0 OK"));
    assert!(done.is_some(), "COPY did not finish:\n{}", screen_text(&m).join("\n"));
    let (png, rows) = m.printer_png().unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    eprintln!("COPY printed {rows} rows");
}

fn if1_rom() -> Option<Vec<u8>> {
    std::fs::read(std::env::var("IF1_ROM").unwrap_or("/root/thingy/third_party/if1/if1-2.rom".into())).ok()
}

#[test]
fn interface1_format_and_cat() {
    let Some(rom) = if1_rom() else {
        eprintln!("SKIPPED: no Interface 1 ROM");
        return;
    };
    let mut m = Machine::new(Model::Spectrum48k);
    m.attach_interface1(rom).unwrap();
    m.microdrive_insert(1, None).unwrap();
    run_until(&mut m, 400, |m| screen_contains(m, "© 1982 Sinclair Research Ltd")).expect("boots with IF1");
    // FORMAT "m";1;"ferrite": extended mode (CAPS+SYM), SYM+0 = FORMAT.
    tap_keys(&mut m, &[Key::Caps, Key::Sym]);
    tap_keys(&mut m, &[Key::Sym, Key::N0]);
    type_text(&mut m, "\"m\";1;\"ferrite\"\n");
    let f = run_until(&mut m, 50 * 120, |m| screen_contains(m, "0 OK"));
    assert!(f.is_some(), "FORMAT:\n{}", screen_text(&m).join("\n"));
    eprintln!("FORMAT took {} frames", f.unwrap());
    // CAT 1: extended mode, SYM+9 = CAT.
    tap_keys(&mut m, &[Key::Enter]);
    run_frames(&mut m, 10);
    tap_keys(&mut m, &[Key::Caps, Key::Sym]);
    tap_keys(&mut m, &[Key::Sym, Key::N9]);
    type_text(&mut m, "1\n");
    let f = run_until(&mut m, 50 * 60, |m| screen_contains(m, "ferrite"));
    assert!(f.is_some(), "CAT 1:\n{}", screen_text(&m).join("\n"));
    let (mdr, modified) = m.microdrive_image(1).unwrap();
    assert!(modified && mdr.len() > 100_000);
}
