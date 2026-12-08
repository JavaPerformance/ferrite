//! The µPD765A through the +3's ports, driven the way the +3 ROM drives it.

mod common;

use common::*;
use zx_fdc::Disk;

/// Power on, SPECIFY, motor on and wait, drain the ready-change
/// interrupts, recalibrate: what +3DOS does before its first access.
fn ready_plus3(disk: Disk) -> Plus3 {
    let mut p = Plus3::with_disk(disk);
    p.specify_rom();
    p.motor_on_rom();
    p.drain();
    assert_eq!(p.recalibrate_rom(0, 40), vec![0x20, 0]);
    p
}

fn check_track(data: &[u8], cyl: u8, side: u8, sectors: &[u8]) {
    assert_eq!(data.len(), sectors.len() * 512);
    for (k, &r) in sectors.iter().enumerate() {
        assert_eq!(
            &data[k * 512..(k + 1) * 512],
            &sector_data(cyl, side, r, 512)[..],
            "sector {r}"
        );
    }
}

#[test]
fn rom_session_on_a_plus3_disk() {
    let mut p = Plus3::with_disk(plus3_disk());
    // DD_INTERFACE: the FDC is there when the MSR is not 0xFF.
    assert_eq!(p.in_msr(), 0x80);
    p.specify_rom();
    assert_eq!(p.in_msr(), 0x80);
    // Motor off: the drive is not ready.
    assert_eq!(p.sense_drive(0), 0x10);
    p.motor_on_rom();
    // DD_DRIVE_STATUS: ready, track 0, not write protected.
    assert_eq!(p.sense_drive(0), 0x30);
    // The ready-line polling saw drive 0 become ready, once as unit 0 and
    // once as unit 2 (US1 is not wired, so unit 2 is drive 0 again).
    assert_eq!(p.drain(), vec![vec![0xC0, 0], vec![0xC2, 0]]);
    assert_eq!(p.sense_int(), vec![0x80]);

    assert_eq!(p.recalibrate_rom(0, 40), vec![0x20, 0]);
    assert_eq!(p.seek_rom(0, 2, 2), vec![0x20, 2]);
    assert_eq!(p.fdc.drive_cylinder(0), 2);

    let id = p.read_id(0);
    assert_eq!(&id[..5], &[0x00, 0x00, 0x00, 2, 0]);
    assert!((1..=9).contains(&id[5]));
    assert_eq!(id[6], 2);

    // A whole track in one command: no TC on the +3, so it ends with
    // "abnormal termination, end of cylinder" and R = EOT.
    let (data, res) = p.read_data(0x46, 0, 2, 0, 1, 2, 9);
    check_track(&data, 2, 0, &[1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(res, vec![0x40, 0x80, 0x00, 2, 0, 9, 2]);

    // The ROM's single-sector read (R = EOT).
    let (data, res) = p.read_data(0x46, 0, 2, 0, 5, 2, 5);
    check_track(&data, 2, 0, &[5]);
    assert_eq!(res, vec![0x40, 0x80, 0x00, 2, 0, 5, 2]);

    // WRITE DATA, then read it back.
    let new: Vec<u8> = (0..512).map(|i| (i as u8) ^ 0x5A).collect();
    let (n, res) = p.write_data(0x45, 0, [2, 0, 3, 2], 3, &new);
    assert_eq!(n, 512);
    assert_eq!(res, vec![0x40, 0x80, 0x00, 2, 0, 3, 2]);
    assert!(p.fdc.disk(0).unwrap().modified());
    let (data, res) = p.read_data(0x46, 0, 2, 0, 3, 2, 3);
    assert_eq!(data, new);
    assert_eq!(res, vec![0x40, 0x80, 0x00, 2, 0, 3, 2]);
    // Its neighbours are untouched.
    let (data, _) = p.read_data(0x46, 0, 2, 0, 2, 2, 2);
    check_track(&data, 2, 0, &[2]);
    // And the image saves it.
    let saved = Disk::from_dsk(&p.fdc.disk(0).unwrap().to_dsk()).unwrap();
    let mut q = ready_plus3(saved);
    q.seek_rom(0, 2, 2);
    assert_eq!(q.read_data(0x46, 0, 2, 0, 3, 2, 3).0, new);
}

#[test]
fn format_a_blank_disk_in_plus3_format() {
    let mut p = ready_plus3(Disk::blank(1, 40));
    // Unformatted: READ ID finds no address mark at all: MA only (with ND
    // too, +3DOS reports "No data" and refuses to FORMAT a new disk).
    assert_eq!(p.read_id(0), vec![0x40, 0x01, 0x00, 0, 0, 0, 0]);
    p.seek_rom(0, 1, 1);
    p.drain();
    p.command(&[0x4D, 0x00, 0x02, 0x09, 0x2A, 0xE5]);
    let ids: Vec<u8> = (1..=9).flat_map(|r| [1, 0, r, 2]).collect();
    assert_eq!(p.write_exec(&ids), 36);
    // ID register holds the last ID written.
    assert_eq!(p.results(), vec![0x00, 0x00, 0x00, 1, 0, 9, 2]);
    assert!(p.fdc.disk(0).unwrap().modified());

    let (data, res) = p.read_data(0x46, 0, 1, 0, 1, 2, 9);
    assert_eq!(data, vec![0xE5; 9 * 512]);
    assert_eq!(res, vec![0x40, 0x80, 0x00, 1, 0, 9, 2]);
    let id = p.read_id(0);
    assert_eq!(&id[..5], &[0x00, 0x00, 0x00, 1, 0]);

    // Track 0 is still unformatted.
    p.seek_rom(0, 0, 1);
    let (data, res) = p.read_data(0x46, 0, 0, 0, 1, 2, 1);
    assert!(data.is_empty());
    assert_eq!(res, vec![0x40, 0x01, 0x00, 0, 0, 1, 2]);

    // The saved image carries the new track.
    let img = p.fdc.disk(0).unwrap().to_dsk();
    assert_eq!(img[0x34], 0);
    assert_eq!(img[0x35] as usize, (256 + 9 * 512) / 256);
    assert_eq!(img[0x100 + 0x16], 0x2A);
    assert_eq!(img[0x100 + 0x17], 0xE5);
}

#[test]
fn format_beyond_the_image_extends_it() {
    let mut p = ready_plus3(Disk::blank(1, 40));
    p.seek_rom(0, 41, 41);
    p.drain();
    p.command(&[0x4D, 0x00, 0x02, 0x09, 0x2A, 0xE5]);
    let ids: Vec<u8> = (1..=9).flat_map(|r| [41, 0, r, 2]).collect();
    p.write_exec(&ids);
    assert_eq!(p.results()[0], 0x00);
    assert_eq!(p.fdc.disk(0).unwrap().tracks(), 42);
}

#[test]
fn format_timing_index_to_index() {
    let mut p = ready_plus3(Disk::blank(1, 40));
    p.drain();
    let start = p.t;
    p.command(&[0x4D, 0x00, 0x02, 0x09, 0x2A, 0xE5]);
    let ids: Vec<u8> = (1..=9).flat_map(|r| [0, 0, r, 2]).collect();
    p.write_exec(&ids);
    let end = p.t;
    p.results();
    // Waits for the index, writes one revolution, ends at the next index.
    assert!(
        end - start > REV && end - start < 2 * REV + 10_000,
        "{}",
        end - start
    );
    // The first ID request comes 146 + 0 bytes after the index; the
    // result phase starts at the following index: both are index-aligned.
    assert!(
        (end % REV) < 2_000 || (end % REV) > REV - 2_000,
        "{}",
        end % REV
    );
}

#[test]
fn not_ready_and_no_disk() {
    let mut p = ready_plus3(plus3_disk());
    // Drive B is not connected: every line inactive.
    assert_eq!(p.sense_drive(1), 0x01);
    let (d, res) = p.read_data(0x46, 1, 0, 0, 1, 2, 1);
    assert!(d.is_empty());
    assert_eq!(res, vec![0x49, 0x00, 0x00, 0, 0, 1, 2]);
    // Recalibrating it fails "not ready".
    p.command(&[0x07, 0x01]);
    p.wait_ms(1);
    assert_eq!(p.sense_int(), vec![0x69, 0]);

    // Eject drive A: not ready at once, and an empty drive reads as write
    // protected (WP and, through the +3 wiring, TS).
    let disk = p.fdc.eject(0).unwrap();
    assert_eq!(p.sense_drive(0), 0x58);
    assert_eq!(p.read_data(0x46, 0, 0, 0, 1, 2, 1).1[0], 0x48);
    // Re-insert with the motor running: ready after the spin-up.
    p.fdc.insert(0, disk);
    assert_eq!(p.sense_drive(0) & 0x20, 0);
    p.wait_ms(600);
    assert_eq!(p.sense_drive(0), 0x30);

    // Motor off: still ready while it spins down, then not.
    p.motor(false);
    p.wait_ms(100);
    assert_eq!(p.sense_drive(0), 0x30);
    p.wait_ms(300);
    assert_eq!(p.sense_drive(0), 0x10);
    let (_, res) = p.read_data(0x46, 0, 0, 0, 1, 2, 1);
    assert_eq!(res[0], 0x48);
    let (_, res) = p.write_data(0x45, 0, [0, 0, 1, 2], 1, &[0; 512]);
    assert_eq!(res[0], 0x48);
    // Seek to a not-ready drive.
    p.command(&[0x0F, 0x00, 0x05]);
    p.wait_ms(1);
    assert_eq!(p.sense_int(), vec![0x68, 0]);
}

#[test]
fn ready_change_interrupts() {
    let mut p = ready_plus3(plus3_disk());
    assert!(p.drain().is_empty());
    p.motor(false);
    p.wait_ms(400);
    // Ready dropped for units 0 and 2.
    assert!(p.fdc.interrupt(p.t));
    assert_eq!(p.drain(), vec![vec![0xC0, 0], vec![0xC2, 0]]);
    assert!(!p.fdc.interrupt(p.t));
    // Back on: ready again after the spin-up.
    p.motor(true);
    p.wait_ms(100);
    assert!(p.drain().is_empty());
    p.wait_ms(500);
    assert_eq!(p.drain(), vec![vec![0xC0, 0], vec![0xC2, 0]]);
    // A quick off/on inside the spin-down keeps the drive ready.
    p.motor(false);
    p.wait_ms(50);
    p.motor(true);
    p.wait_ms(50);
    assert!(p.drain().is_empty());
    assert_eq!(p.sense_drive(0), 0x30);
}

#[test]
fn write_protect() {
    let mut disk = plus3_disk();
    disk.set_write_protected(true);
    let mut p = ready_plus3(disk);
    assert_eq!(p.sense_drive(0), 0x78);
    let (n, res) = p.write_data(0x45, 0, [0, 0, 1, 2], 1, &[0; 512]);
    assert_eq!(n, 0);
    assert_eq!(res, vec![0x40, 0x02, 0x00, 0, 0, 1, 2]);
    p.drain();
    p.command(&[0x4D, 0x00, 0x02, 0x09, 0x2A, 0xE5]);
    assert_eq!(p.results()[..3], [0x40, 0x02, 0x00]);
    assert!(!p.fdc.disk(0).unwrap().modified());
    // Reads still work.
    let (d, _) = p.read_data(0x46, 0, 0, 0, 1, 2, 1);
    check_track(&d, 0, 0, &[1]);
}

#[test]
fn invalid_commands() {
    let mut p = Plus3::with_disk(plus3_disk());
    for cmd in [0x00, 0x01, 0x0B, 0x0E, 0x10, 0x1F, 0x43, 0x48, 0xFF] {
        p.command(&[cmd]);
        assert_eq!(p.in_msr(), 0xD0, "{cmd:02X}");
        assert_eq!(p.results(), vec![0x80], "{cmd:02X}");
        assert_eq!(p.in_msr(), 0x80);
        assert!(!p.fdc.interrupt(p.t));
    }
    // SENSE INTERRUPT STATUS with nothing pending.
    assert_eq!(p.sense_int(), vec![0x80]);
}

#[test]
fn multi_track_across_sides() {
    let mut p = ready_plus3(plus3_disk_ds());
    p.seek_rom(0, 3, 3);
    let (data, res) = p.read_data(0xC6, 0, 3, 0, 1, 2, 9);
    assert_eq!(data.len(), 18 * 512);
    check_track(&data[..9 * 512], 3, 0, &[1, 2, 3, 4, 5, 6, 7, 8, 9]);
    check_track(&data[9 * 512..], 3, 1, &[1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(res, vec![0x44, 0x80, 0x00, 3, 1, 9, 2]);
    // From the middle of side 0.
    let (data, res) = p.read_data(0xC6, 0, 3, 0, 8, 2, 9);
    assert_eq!(data.len(), 11 * 512);
    assert_eq!(res, vec![0x44, 0x80, 0x00, 3, 1, 9, 2]);
    // MT starting on side 1 ends at its EOT.
    let (data, res) = p.read_data(0xC6, 4, 3, 1, 9, 2, 9);
    check_track(&data, 3, 1, &[9]);
    assert_eq!(res, vec![0x44, 0x80, 0x00, 3, 1, 9, 2]);
    // Without MT, side 0 only.
    let (data, res) = p.read_data(0x46, 0, 3, 0, 9, 2, 9);
    check_track(&data, 3, 0, &[9]);
    assert_eq!(res, vec![0x40, 0x80, 0x00, 3, 0, 9, 2]);
}

#[test]
fn head_select_and_single_sided_drives() {
    // Double-sided image: head 1 reaches side 1.
    let mut p = ready_plus3(plus3_disk_ds());
    let (d, res) = p.read_data(0x46, 4, 0, 1, 2, 2, 2);
    check_track(&d, 0, 1, &[2]);
    assert_eq!(res, vec![0x44, 0x80, 0x00, 0, 1, 2, 2]);
    assert_eq!(p.sense_drive(4), 0x34);

    // Single-sided image (like the +3's own drive): side select is
    // ignored, so head 1 sees side 0 and its H = 0 IDs.
    let mut p = ready_plus3(plus3_disk());
    let (d, res) = p.read_data(0x46, 4, 0, 1, 2, 2, 2);
    assert!(d.is_empty());
    assert_eq!(res, vec![0x44, 0x04, 0x00, 0, 1, 2, 2]);
    let (d, res) = p.read_data(0x46, 4, 0, 0, 2, 2, 2);
    check_track(&d, 0, 0, &[2]);
    assert_eq!(res, vec![0x44, 0x80, 0x00, 0, 0, 2, 2]);
    // MT on a single-sided disk: side "1" has no H = 1 sectors.
    let (d, res) = p.read_data(0xC6, 0, 0, 0, 9, 2, 9);
    check_track(&d, 0, 0, &[9]);
    assert_eq!(res, vec![0x44, 0x04, 0x00, 0, 1, 1, 2]);
}

fn special_disk() -> Disk {
    Disk::from_dsk(&edsk(40, 1, |c, s| {
        let mut t = plus3_track(c, s);
        if c == 0 {
            t.sectors[4] = t.sectors[4].clone().flags(0x00, 0x40); // R5 deleted
            t.sectors[6] = t.sectors[6].clone().flags(0x20, 0x20); // R7 data CRC error
            t.sectors[7] = t.sectors[7].clone().flags(0x20, 0x00); // R8 ID CRC error
            t.sectors[8] = Sec::new([0, 0, 9, 2], vec![]).flags(0x01, 0x01); // R9 no data mark
        }
        if c == 1 {
            // R3 is weak: three copies.
            t.sectors[2].data = (0..1536).map(|i| (i / 512) as u8 * 0x11 + 1).collect();
            t.sectors[2] = t.sectors[2].clone().flags(0x20, 0x20);
        }
        if c == 2 {
            for (k, s) in t.sectors.iter_mut().enumerate() {
                s.id[0] = if k == 4 { 0xFF } else { 7 };
            }
        }
        Some(t)
    }))
    .unwrap()
}

#[test]
fn deleted_data_with_and_without_skip() {
    let mut p = ready_plus3(special_disk());
    // READ DATA meets the deleted mark: the sector is read, then the
    // command ends (normally) with CM.
    let (d, res) = p.read_data(0x46, 0, 0, 0, 5, 2, 5);
    check_track(&d, 0, 0, &[5]);
    assert_eq!(res, vec![0x00, 0x00, 0x40, 0, 0, 5, 2]);
    let (d, res) = p.read_data(0x46, 0, 0, 0, 4, 2, 6);
    check_track(&d, 0, 0, &[4, 5]);
    assert_eq!(res, vec![0x00, 0x00, 0x40, 0, 0, 5, 2]);
    // SK: skipped, not transferred, the command goes on.
    let (d, res) = p.read_data(0x66, 0, 0, 0, 4, 2, 6);
    check_track(&d, 0, 0, &[4, 6]);
    assert_eq!(res, vec![0x40, 0x80, 0x40, 0, 0, 6, 2]);
    // READ DELETED DATA: the deleted sector is the normal case.
    let (d, res) = p.read_data(0x4C, 0, 0, 0, 5, 2, 5);
    check_track(&d, 0, 0, &[5]);
    assert_eq!(res, vec![0x40, 0x80, 0x00, 0, 0, 5, 2]);
    let (d, res) = p.read_data(0x4C, 0, 0, 0, 4, 2, 4);
    check_track(&d, 0, 0, &[4]);
    assert_eq!(res, vec![0x00, 0x00, 0x40, 0, 0, 4, 2]);
    let (d, res) = p.read_data(0x6C, 0, 0, 0, 4, 2, 6);
    check_track(&d, 0, 0, &[5]);
    assert_eq!(res, vec![0x40, 0x80, 0x40, 0, 0, 6, 2]);
    // WRITE DELETED DATA turns a sector deleted.
    let (_, res) = p.write_data(0x49, 0, [0, 0, 2, 2], 2, &[0x77; 512]);
    assert_eq!(res, vec![0x40, 0x80, 0x00, 0, 0, 2, 2]);
    let (d, res) = p.read_data(0x46, 0, 0, 0, 2, 2, 2);
    assert_eq!(d, vec![0x77; 512]);
    assert_eq!(res, vec![0x00, 0x00, 0x40, 0, 0, 2, 2]);
}

#[test]
fn crc_errors_and_missing_marks() {
    let mut p = ready_plus3(special_disk());
    // Data CRC error: the data comes, then DE + DD.
    let (d, res) = p.read_data(0x46, 0, 0, 0, 7, 2, 7);
    check_track(&d, 0, 0, &[7]);
    assert_eq!(res, vec![0x40, 0x20, 0x20, 0, 0, 7, 2]);
    // ... and it stops a multi-sector read.
    let (d, res) = p.read_data(0x46, 0, 0, 0, 6, 2, 9);
    check_track(&d, 0, 0, &[6, 7]);
    assert_eq!(res, vec![0x40, 0x20, 0x20, 0, 0, 7, 2]);
    // ID CRC error: DE, no data.
    let (d, res) = p.read_data(0x46, 0, 0, 0, 8, 2, 8);
    assert!(d.is_empty());
    assert_eq!(res, vec![0x40, 0x20, 0x00, 0, 0, 8, 2]);
    // No data address mark: MA + MD.
    let (d, res) = p.read_data(0x46, 0, 0, 0, 9, 2, 9);
    assert!(d.is_empty());
    assert_eq!(res, vec![0x40, 0x01, 0x01, 0, 0, 9, 2]);
    // Writing it creates the data field.
    let (_, res) = p.write_data(0x45, 0, [0, 0, 9, 2], 9, &[0x99; 512]);
    assert_eq!(res, vec![0x40, 0x80, 0x00, 0, 0, 9, 2]);
    let (d, res) = p.read_data(0x46, 0, 0, 0, 9, 2, 9);
    assert_eq!(d, vec![0x99; 512]);
    assert_eq!(res, vec![0x40, 0x80, 0x00, 0, 0, 9, 2]);
    // Writing over the CRC error clears it.
    p.write_data(0x45, 0, [0, 0, 7, 2], 7, &[0x17; 512]);
    let (_, res) = p.read_data(0x46, 0, 0, 0, 7, 2, 7);
    assert_eq!(res, vec![0x40, 0x80, 0x00, 0, 0, 7, 2]);
}

#[test]
fn sector_not_found() {
    let mut p = ready_plus3(special_disk());
    p.drain();
    let start = p.t;
    p.command(&[0x46, 0, 0, 0, 10, 2, 10, 0x2A, 0xFF]);
    assert!(p.read_exec(usize::MAX).is_empty());
    let took = p.t - start;
    // Gives up at the second index pulse.
    assert!(took > REV && took <= 2 * REV + 20_000, "{took}");
    assert_eq!(p.results(), vec![0x40, 0x04, 0x00, 0, 0, 10, 2]);
    // Wrong N does not match either.
    assert_eq!(
        p.read_data(0x46, 0, 0, 0, 1, 3, 1).1,
        vec![0x40, 0x04, 0x00, 0, 0, 1, 3]
    );
    // Wrong cylinder: ND + WC; a C = 0xFF ID also sets BC.
    p.seek_rom(0, 2, 2);
    assert_eq!(
        p.read_data(0x46, 0, 2, 0, 1, 2, 1).1,
        vec![0x40, 0x04, 0x12, 2, 0, 1, 2]
    );
    assert_eq!(
        p.read_data(0x46, 0, 7, 0, 1, 2, 1).1,
        vec![0x40, 0x80, 0x00, 7, 0, 1, 2]
    );
    p.seek_rom(0, 1, 1);
    assert_eq!(
        p.read_data(0x46, 0, 0, 0, 1, 2, 1).1,
        vec![0x40, 0x04, 0x10, 0, 0, 1, 2]
    );
    // FM command on an MFM track: no address marks at all.
    assert_eq!(
        p.read_data(0x06, 0, 1, 0, 1, 2, 1).1,
        vec![0x40, 0x01, 0x00, 1, 0, 1, 2]
    );
    p.drain();
    p.command(&[0x0A, 0x00]);
    assert_eq!(p.results(), vec![0x40, 0x01, 0x00, 1, 0, 1, 2]);
}

#[test]
fn weak_sector_returns_a_different_copy_each_read() {
    let mut p = ready_plus3(special_disk());
    p.seek_rom(0, 1, 1);
    let mut seen = Vec::new();
    for _ in 0..4 {
        let (d, res) = p.read_data(0x46, 0, 1, 0, 3, 2, 3);
        assert_eq!(res, vec![0x40, 0x20, 0x20, 1, 0, 3, 2]);
        assert_eq!(d.len(), 512);
        assert!(d.iter().all(|&b| b == d[0]));
        seen.push(d[0]);
    }
    assert_eq!(seen, vec![0x01, 0x12, 0x23, 0x01]);
    // The image keeps all three copies.
    let img = p.fdc.disk(0).unwrap().to_dsk();
    let d = Disk::from_dsk(&img).unwrap();
    assert_eq!(d.to_dsk(), img);
}

#[test]
fn scan_commands() {
    let mut p = ready_plus3(plus3_disk());
    let sector = sector_data(0, 0, 4, 512);
    // DD_CHECK_SECTOR: SCAN EQUAL, R = EOT, STP = 1.
    let scan = |p: &mut Plus3, cmd: u8, data: &[u8]| {
        p.drain();
        p.command(&[cmd, 0, 0, 0, 4, 2, 4, 0x2A, 1]);
        assert_eq!(p.write_exec(data), 512);
        p.results()
    };
    assert_eq!(
        scan(&mut p, 0x51, &sector),
        vec![0x00, 0x00, 0x08, 1, 0, 1, 2]
    );
    let mut other = sector.clone();
    other[100] ^= 1;
    assert_eq!(
        scan(&mut p, 0x51, &other),
        vec![0x40, 0x80, 0x04, 0, 0, 4, 2]
    );
    // 0xFF from the processor matches anything.
    other[100] = 0xFF;
    assert_eq!(scan(&mut p, 0x51, &other)[2], 0x08);
    // Low or equal: disk <= processor.
    let higher: Vec<u8> = sector.iter().map(|&b| b.saturating_add(1)).collect();
    assert_eq!(scan(&mut p, 0x59, &higher)[..3], [0x00, 0x00, 0x00]);
    assert_eq!(scan(&mut p, 0x5D, &higher)[..3], [0x40, 0x80, 0x04]);
    let lower: Vec<u8> = sector.iter().map(|&b| b.saturating_sub(1)).collect();
    assert_eq!(scan(&mut p, 0x5D, &lower)[..3], [0x00, 0x00, 0x00]);
    assert_eq!(scan(&mut p, 0x59, &sector)[..3], [0x00, 0x00, 0x08]);
}

#[test]
fn read_track_reads_in_physical_order() {
    let order = [1, 6, 2, 7, 3, 8, 4, 9, 5];
    let disk = Disk::from_dsk(&edsk(40, 1, |c, s| Some(plus3_track_order(c, s, &order)))).unwrap();
    let mut p = ready_plus3(disk);
    p.drain();
    p.command(&[0x42, 0, 0, 0, 1, 2, 9, 0x2A, 0xFF]);
    let data = p.read_exec(usize::MAX);
    check_track(&data, 0, 0, &order);
    // IDs 6, 7... do not match the incrementing R: ND.
    assert_eq!(p.results(), vec![0x40, 0x84, 0x00, 0, 0, 9, 2]);
    // N = 3 reads 1024 bytes from each data field: the sector, then its
    // CRC, gap 3 and the next sector's header; then DE + DD.
    p.drain();
    p.command(&[0x42, 0, 0, 0, 1, 3, 1, 0x2A, 0xFF]);
    let data = p.read_exec(usize::MAX);
    assert_eq!(data.len(), 1024);
    check_track(&data[..512], 0, 0, &[1]);
    let gap = &data[512 + 2..512 + 2 + 0x52];
    assert!(gap.iter().all(|&b| b == 0x4E));
    assert_eq!(
        &data[512 + 2 + 0x52 + 12..512 + 2 + 0x52 + 20],
        &[0xA1, 0xA1, 0xA1, 0xFE, 0, 0, 6, 2]
    );
    assert_eq!(p.results(), vec![0x40, 0xA4, 0x20, 0, 0, 1, 3]);
}

#[test]
fn read_id_follows_rotation() {
    let order = [1, 6, 2, 7, 3, 8, 4, 9, 5];
    let disk = Disk::from_dsk(&edsk(40, 1, |c, s| Some(plus3_track_order(c, s, &order)))).unwrap();
    let mut p = ready_plus3(disk);
    // Back to back READ IDs see every sector in physical order.
    let first = p.read_id(0)[5];
    let k = order.iter().position(|&r| r == first).unwrap();
    let mut times = Vec::new();
    for i in 1..=18 {
        let id = p.read_id(0);
        assert_eq!(id[..3], [0, 0, 0]);
        assert_eq!(id[5], order[(k + i) % 9]);
        times.push(p.t);
    }
    // One ID every 60 + 512 + 2 + 0x52 = 656 bytes of 113.5 T-states,
    // except across the index: 6250 - 8 * 656 = 1002 bytes.
    let mut across_index = 0;
    for w in times.windows(2) {
        let dt = w[1] - w[0];
        let near = |bytes: u64| (bytes * 1135 / 10).abs_diff(dt) < 300;
        assert!(near(656) || near(1002), "{dt}");
        across_index += near(1002) as u32;
    }
    assert_eq!(across_index, 2);
    // After the index the first ID is sector 1: wait for an index pulse
    // (the index is at multiples of 200 ms on drive 0) and ask.
    p.drain();
    let next_index = (p.t / REV + 1) * REV;
    p.t = next_index;
    p.command(&[0x4A, 0x00]);
    let r = p.results();
    assert_eq!(r[5], 1);
    // It came back about 146 + 22 bytes after the index.
    let after = p.t - next_index;
    assert!(after > 168 * 113 && after < 168 * 114 + 2_000, "{after}");
}

#[test]
fn execution_byte_rate_and_msr() {
    let mut p = ready_plus3(plus3_disk());
    p.drain();
    assert_eq!(p.in_msr(), 0x80);
    // Command phase: CB set from the first byte.
    p.send(0x46);
    assert_eq!(p.in_msr(), 0x90);
    for b in [0x00, 0, 0, 1, 2, 1, 0x2A] {
        p.send(b);
        assert_eq!(p.in_msr(), 0x90);
    }
    p.send(0xFF);
    // Execution phase, nothing to transfer yet.
    assert_eq!(p.in_msr(), 0x30);
    // Find each RQM edge with fine polling.
    let mut edges = Vec::new();
    for _ in 0..512 {
        loop {
            let m = p.fdc.read_status(p.t);
            if m & 0x80 != 0 {
                assert_eq!(m, 0xF0);
                break;
            }
            assert_eq!(m, 0x30);
            p.t += 1;
        }
        edges.push(p.t);
        p.t += 20;
        p.fdc.read_data(p.t);
        assert_eq!(p.fdc.read_status(p.t), 0x30);
    }
    for w in edges.windows(2) {
        assert!(w[1] - w[0] == 113 || w[1] - w[0] == 114, "{}", w[1] - w[0]);
    }
    // 511 byte times of 32 us, exactly, no drift.
    let span = edges[511] - edges[0];
    assert!((57998..=57999).contains(&span), "{span}");
    // CRC, then the result phase (EN: R = EOT).
    let m = p.wait_rqm();
    assert_eq!(m, 0xD0);
    assert!(p.fdc.interrupt(p.t));
    let r = p.results();
    assert_eq!(r, vec![0x40, 0x80, 0x00, 0, 0, 1, 2]);
    assert!(!p.fdc.interrupt(p.t));
    assert_eq!(p.in_msr(), 0x80);

    // Writes: RQM with DIO clear.
    p.drain();
    p.command(&[0x45, 0, 0, 0, 1, 2, 1, 0x2A, 0xFF]);
    assert_eq!(p.wait_rqm(), 0xB0);
    assert!(p.fdc.interrupt(p.t));
    p.write_exec(&[0; 512]);
    assert_eq!(p.in_msr(), 0xD0);
    p.results();
}

#[test]
fn overrun_when_the_cpu_is_too_slow() {
    let mut p = ready_plus3(plus3_disk());
    p.drain();
    p.command(&[0x46, 0, 0, 0, 1, 2, 1, 0x2A, 0xFF]);
    // Read 10 bytes, then stop servicing.
    let mut got = 0;
    while got < 10 {
        if p.in_msr() & 0x80 != 0 {
            p.in_data();
            got += 1;
        }
    }
    p.wait(300);
    assert_eq!(p.in_msr(), 0xD0);
    assert_eq!(p.results(), vec![0x40, 0x10, 0x00, 0, 0, 1, 2]);

    // A reader that misses one byte time loses the next byte.
    p.drain();
    p.command(&[0x46, 0, 0, 0, 2, 2, 2, 0x2A, 0xFF]);
    p.wait_rqm();
    p.in_data();
    p.wait(300);
    assert_eq!(p.in_msr(), 0xD0);
    assert_eq!(p.results()[..2], [0x40, 0x10]);

    // µPD765A: missing only the last byte of a sector is not an overrun.
    p.drain();
    p.command(&[0x46, 0, 0, 0, 3, 2, 3, 0x2A, 0xFF]);
    let mut got = 0;
    while got < 511 {
        if p.in_msr() & 0x80 != 0 {
            p.in_data();
            got += 1;
        }
    }
    p.wait(1_000);
    assert_eq!(p.in_msr(), 0xD0);
    assert_eq!(p.results(), vec![0x40, 0x80, 0x00, 0, 0, 3, 2]);

    // Writes too.
    p.drain();
    p.command(&[0x45, 0, 0, 0, 4, 2, 4, 0x2A, 0xFF]);
    p.wait_rqm();
    p.fdc.write_data(1, p.t);
    // The first byte is asked for during gap 2, the second when the data
    // field starts 38 bytes later.
    p.wait(38 * 114);
    assert_eq!(p.in_msr() & 0xF0, 0xB0);
    p.wait(300);
    assert_eq!(p.in_msr(), 0xD0);
    assert_eq!(p.results(), vec![0x40, 0x10, 0x00, 0, 0, 4, 2]);
    // The sector was cut short: it now has a CRC error.
    let (d, res) = p.read_data(0x46, 0, 0, 0, 4, 2, 4);
    assert_eq!(d[0], 1);
    assert_eq!(res, vec![0x40, 0x20, 0x20, 0, 0, 4, 2]);
}

#[test]
fn dma_mode_never_transfers() {
    let mut p = ready_plus3(plus3_disk());
    p.command(&[0x03, 0xAF, 0x02]);
    p.drain();
    p.command(&[0x46, 0, 0, 0, 1, 2, 1, 0x2A, 0xFF]);
    assert_eq!(p.in_msr(), 0x10);
    assert!(p.read_exec(usize::MAX).is_empty());
    assert_eq!(p.results()[..2], [0x40, 0x10]);
}

#[test]
fn seek_and_recalibrate_status() {
    let mut p = ready_plus3(plus3_disk());
    p.command(&[0x0F, 0x00, 10]);
    // Seeking: D0B set, the FDC itself is free.
    assert_eq!(p.in_msr(), 0x81);
    assert!(!p.fdc.interrupt(p.t));
    // Nothing to report yet.
    assert_eq!(p.sense_int(), vec![0x80]);
    assert_eq!(p.in_msr(), 0x81);
    // 10 steps of 12 ms.
    p.wait_ms(119);
    assert_eq!(p.sense_int(), vec![0x80]);
    p.wait_ms(2);
    assert!(p.fdc.interrupt(p.t));
    assert_eq!(p.in_msr(), 0x81);
    assert_eq!(p.sense_int(), vec![0x20, 10]);
    assert_eq!(p.in_msr(), 0x80);
    assert_eq!(p.fdc.drive_cylinder(0), 10);
    // Seek to where it already is: immediate.
    p.command(&[0x0F, 0x04, 10]);
    p.wait_ms(1);
    assert_eq!(p.sense_int(), vec![0x20, 10]);

    // Unit 2 is drive 0 on the +3, with its own PCN in the FDC.
    p.command(&[0x0F, 0x02, 3]);
    p.wait_ms(100);
    assert_eq!(p.sense_int(), vec![0x22, 3]);
    assert_eq!(p.fdc.drive_cylinder(0), 13);
    assert_eq!(p.sense_drive(2), 0x22);

    // RECALIBRATE gives up after 77 steps.
    p.command(&[0x0F, 0x00, 80]);
    p.wait_ms(70 * 12 + 30);
    assert_eq!(p.sense_int(), vec![0x20, 80]);
    assert_eq!(p.fdc.drive_cylinder(0), 83);
    p.command(&[0x07, 0x00]);
    p.wait_ms(76 * 12);
    assert_eq!(p.in_msr(), 0x81);
    p.wait_ms(20);
    assert_eq!(p.sense_int(), vec![0x70, 0]);
    assert_eq!(p.fdc.drive_cylinder(0), 6);
    // The second one gets there.
    assert_eq!(p.recalibrate_rom(0, 40), vec![0x20, 0]);
    assert_eq!(p.fdc.drive_cylinder(0), 0);
    assert_eq!(p.sense_drive(0), 0x30);
}

#[test]
fn reads_wait_for_the_head_to_settle() {
    let mut p = ready_plus3(plus3_disk());
    p.read_id(0); // load the head
    // Sector 3's ID mark (third on the track) passes at `mark`.
    let mark = (p.t / REV + 1) * REV + (146 + 12 + 656 * 2) * REV / 6250;
    // READ ID 8 ms before sees it.
    p.t = mark - 8 * MS;
    p.command(&[0x4A, 0x00]);
    assert_eq!(p.results(), vec![0, 0, 0, 0, 0, 3, 2]);
    // One revolution later, step the head 9 ms before the mark and ask
    // straight away: the head is still settling when the ID passes.
    let mark = mark + REV;
    let step = mark - 9 * MS;
    p.fdc.write_data(0x0F, step - 200);
    p.fdc.write_data(0x00, step - 100);
    p.fdc.write_data(0x01, step);
    p.t = step + 100;
    p.command(&[0x4A, 0x00]);
    assert_eq!(p.results(), vec![0, 0, 0, 1, 0, 4, 2]);
    assert_eq!(p.sense_int(), vec![0x20, 1]);
}

#[test]
fn reset_keeps_specify_and_positions() {
    let mut p = ready_plus3(plus3_disk());
    p.seek_rom(0, 5, 5);
    p.command(&[0x46, 0, 5, 0]);
    p.fdc.reset();
    assert_eq!(p.in_msr(), 0x80);
    // Drive 0 is ready, so the polling reports it again after the reset.
    p.wait_ms(5);
    assert_eq!(p.drain(), vec![vec![0xC0, 5], vec![0xC2, 0]]);
    let (d, _) = p.read_data(0x46, 0, 5, 0, 1, 2, 1);
    check_track(&d, 5, 0, &[1]);
}

#[test]
fn active_drive_for_the_led() {
    let mut p = ready_plus3(plus3_disk());
    assert_eq!(p.fdc.active_drive(), None);
    p.command(&[0x0F, 0x00, 4]);
    assert_eq!(p.fdc.active_drive(), Some(0));
    p.wait_ms(100);
    p.in_msr();
    assert_eq!(p.fdc.active_drive(), None);
    p.drain();
    p.command(&[0x4A, 0x00]);
    assert_eq!(p.fdc.active_drive(), Some(0));
    p.results();
    assert_eq!(p.fdc.active_drive(), None);
    assert!(p.fdc.motor());
}
