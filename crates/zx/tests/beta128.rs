//! TR-DOS on the emulated machine. The ROM is not ours to distribute: read
//! from /root/thingy/third_party/trdos/trdos503.rom (or $TRDOS_ROM); the
//! tests skip when it is missing.
mod common;
use common::*;
use zx::{LoadKind, Machine, Model};

fn rom() -> Option<Vec<u8>> {
    std::fs::read(std::env::var("TRDOS_ROM").unwrap_or("/root/thingy/third_party/trdos/trdos503.rom".into())).ok()
}

/// A TR-DOS disk whose "boot" program prints BOOTED.
fn boot_disk() -> Vec<u8> {
    let mut disk = zx::beta::Disk::new_trdos(80, 2, "FERRITE");
    let prog = [0x00, 0x0A, 0x0A, 0x00, 0xF5, 0x22, b'B', b'O', b'O', b'T', b'E', b'D', 0x22, 0x0D];
    let mut data = prog.to_vec();
    data.extend([0x80, 0xAA, 10, 0]);
    disk.add_file("boot", b'B', prog.len() as u16, prog.len() as u16, &data).unwrap();
    disk.to_trd()
}

#[test]
fn trd_autoboots_on_48k_and_pentagon() {
    let Some(rom) = rom() else {
        eprintln!("SKIPPED: no TR-DOS ROM");
        return;
    };
    for (model, speed) in [(Model::Spectrum48k, 1), (Model::Pentagon128, 1), (Model::Pentagon128, 8)] {
        let mut m = Machine::new(model);
        m.set_cpu_speed(speed);
        m.attach_beta128(rom.clone(), false).unwrap();
        let info = m.load_file("game.trd", &boot_disk()).unwrap();
        assert_eq!(info.kind, LoadKind::Disk);
        let f = run_until(&mut m, 50 * 60, |m| screen_contains(m, "BOOTED"));
        assert!(f.is_some(), "{model:?} x{speed}:\n{}", screen_text(&m).join("\n"));
        eprintln!("{model:?} x{speed}: booted from TR-DOS after {} frames", f.unwrap());
        // Rewind across TR-DOS activity: a state restores exactly.
        let st = m.save_state();
        run_frames(&mut m, 20);
        let fb = m.framebuffer().to_vec();
        m.load_state(&st).unwrap();
        run_frames(&mut m, 20);
        assert!(m.framebuffer() == &fb[..]);
    }
}

/// Once TR-DOS has booted and leaves the disk alone, the drive light goes
/// out (the WD1793 unloads the head 15 revolutions after the last command):
/// it used to stay on until the next port access, which a game that never
/// touches the disk again does not make.
#[test]
fn drive_light_goes_out_after_loading() {
    let Some(rom) = rom() else {
        eprintln!("SKIPPED: no TR-DOS ROM");
        return;
    };
    let mut m = Machine::new(Model::Pentagon128);
    m.attach_beta128(rom, false).unwrap();
    m.load_file("game.trd", &boot_disk()).unwrap();
    run_until(&mut m, 50 * 60, |m| screen_contains(m, "BOOTED")).expect("boot");
    let off = run_until(&mut m, 50 * 10, |m| m.beta_activity().is_none());
    assert!(off.is_some(), "the drive light stays on");
    eprintln!("drive light out {} frames after the boot program ran", off.unwrap());
}
