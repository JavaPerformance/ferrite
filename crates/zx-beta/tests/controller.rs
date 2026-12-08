//! WD1793 commands driven through the Beta 128 ports the way TR-DOS does.

mod common;

use common::{MS, Sim, pattern_trd};
use zx_beta::Disk;
use zx_beta::status::*;

fn pattern_disk() -> (Disk, Vec<u8>) {
    let img = pattern_trd(80, 2);
    (Disk::from_trd(&img).unwrap(), img)
}

fn sector_of(img: &[u8], lt: usize, sector: usize) -> &[u8] {
    &img[(lt * 16 + sector) * 256..][..256]
}

#[test]
fn reset_release_runs_restore() {
    let (disk, _) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    // Sim::new released the reset; the RESTORE (03: h = 0, 30 ms) found
    // track 0 at once.
    assert_eq!(s.inp(0x3F), 0);
    assert_eq!(
        s.inp(0x5F),
        1,
        "master reset loads 1 into the sector register"
    );
    // Move away, hold reset, release: RESTORE steps back at 30 ms a step.
    s.seek(5);
    assert_eq!(s.b.drive_cylinder(0), 5);
    s.out(0xFF, 0x38); // bit 2 = 0: reset
    assert_eq!(s.inp(0x1F) & S_NOT_READY, 0, "NOT READY is reset during MR");
    s.out(0xFF, 0x3C);
    let t0 = s.t;
    let st = s.wait_intrq(1000 * MS);
    let ms = (s.t - t0) / MS;
    assert_eq!(s.b.drive_cylinder(0), 0);
    assert_eq!(s.inp(0x3F), 0);
    assert!(st & S_TRACK0 != 0);
    assert!((150..=160).contains(&ms), "5 steps of 30 ms took {ms} ms");
    // h = 0: head not loaded, so on the Beta not ready either.
    assert_eq!(st & (S_HEAD | S_NOT_READY), S_NOT_READY);
}

#[test]
fn restore_seek_and_step_rates() {
    let (disk, _) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    for (rate, ms) in [(0u8, 6u64), (1, 12), (2, 20), (3, 30)] {
        s.out(0x7F, 10);
        let t0 = s.t;
        let st = s.command(0x18 | rate);
        let took = (s.t - t0) / MS;
        assert_eq!(s.inp(0x3F), 10);
        assert_eq!(s.b.drive_cylinder(0), 10);
        assert!(
            took >= 10 * ms && took <= 10 * ms + 2,
            "rate {rate}: 10 steps took {took} ms"
        );
        assert_eq!(st & (S_BUSY | S_SEEK | S_TRACK0), 0);
        assert!(st & S_HEAD != 0, "h = 1 loads the head");
        let t0 = s.t;
        let st = s.command(0x08 | rate); // restore
        let took = (s.t - t0) / MS;
        assert!(
            took >= 10 * ms && took <= 10 * ms + 2,
            "restore rate {rate} took {took} ms"
        );
        assert_eq!(s.inp(0x3F), 0);
        assert!(st & S_TRACK0 != 0);
    }
}

#[test]
fn step_commands_and_update_flag() {
    let (disk, _) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    s.command(0x58); // step in, update
    assert_eq!((s.inp(0x3F), s.b.drive_cylinder(0)), (1, 1));
    s.command(0x48); // step in, no update
    assert_eq!((s.inp(0x3F), s.b.drive_cylinder(0)), (1, 2));
    s.command(0x38); // step (same direction: in), update
    assert_eq!((s.inp(0x3F), s.b.drive_cylinder(0)), (2, 3));
    s.command(0x78); // step out, update
    assert_eq!((s.inp(0x3F), s.b.drive_cylinder(0)), (1, 2));
    s.command(0x38); // step: now out
    assert_eq!((s.inp(0x3F), s.b.drive_cylinder(0)), (0, 1));
    let st = s.command(0x68); // step out, no update: head reaches 0
    assert_eq!(s.b.drive_cylinder(0), 0);
    assert!(st & S_TRACK0 != 0);
    s.command(0x68); // the head cannot go below 0
    assert_eq!(s.b.drive_cylinder(0), 0);
}

#[test]
fn seek_with_verify() {
    let (disk, _) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    s.out(0x7F, 3);
    let st = s.command(0x1C); // seek, h, V
    assert_eq!(st & (S_SEEK | S_CRC), 0, "verify of track 3 passes");
    // Track register out of step with the head: verify fails.
    s.out(0x3F, 7);
    s.out(0x7F, 8);
    let st = s.command(0x1C);
    assert_eq!(s.b.drive_cylinder(0), 4);
    assert!(st & S_SEEK != 0, "ID says 4, track register 8");
    // Unformatted disk: no ID within 5 revolutions.
    let mut s = Sim::new(Some(Disk::blank(80, 2)));
    s.out(0x7F, 2);
    let t0 = s.t;
    let st = s.command(0x1C);
    let ms = (s.t - t0) / MS;
    assert!(st & S_SEEK != 0);
    assert!(
        (12 + 30 + 800..=12 + 30 + 1000).contains(&ms),
        "verify gave up after {ms} ms"
    );
}

#[test]
fn read_sector_with_drq_polling() {
    let (disk, img) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    for &(cyl, side, sec) in &[
        (0u8, 0u8, 9u8),
        (0, 0, 1),
        (5, 0, 16),
        (5, 1, 3),
        (79, 1, 16),
    ] {
        s.seek(cyl);
        s.side(side);
        let (data, st) = s.read_sector(cyl, sec);
        assert_eq!(st, 0, "status after reading {cyl}/{side}/{sec}");
        assert_eq!(data.len(), 256);
        assert_eq!(
            data,
            sector_of(&img, cyl as usize * 2 + side as usize, sec as usize - 1)
        );
    }
}

#[test]
fn read_sector_timing_follows_rotation() {
    let (disk, _) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    s.seek(1);
    // Read sector 1, then immediately sector 2: with the TR-DOS interleave
    // (1, 9, 2, ...) sector 2 comes two sector slots (2 x 368 bytes) later.
    s.read_sector(1, 1);
    let t1 = s.t;
    s.read_sector(1, 2);
    let t2 = s.t;
    let bytes = (t2 - t1) as f64 / 112.0;
    assert!(
        (2.0 * 368.0 - 10.0..2.0 * 368.0 + 10.0).contains(&bytes),
        "{bytes} byte cells"
    );
    // Sector 1 again: a whole revolution minus one slot.
    s.read_sector(1, 1);
    let bytes = (s.t - t2) as f64 / 112.0;
    assert!(
        (6250.0 - 2.0 * 368.0 - 10.0..6250.0 - 2.0 * 368.0 + 10.0).contains(&bytes),
        "{bytes} byte cells"
    );
}

#[test]
fn drq_every_byte_cell() {
    let (disk, _) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    s.out(0x3F, 0);
    s.out(0x5F, 1);
    s.out(0x1F, 0x80);
    // Poll DRQ quickly and note when each byte becomes available.
    let mut times = Vec::new();
    loop {
        let v = s.inp(0xFF);
        if v & 0x80 != 0 {
            break;
        }
        if v & 0x40 != 0 {
            times.push(s.t);
            s.inp(0x7F);
        }
        s.t += 4;
    }
    assert_eq!(times.len(), 256);
    for w in times.windows(2) {
        let d = w[1] - w[0];
        assert!(
            (112 - 26..=112 + 26).contains(&d),
            "DRQ spacing {d} T (one byte cell = 112 T at 3.5 MHz)"
        );
    }
    let total = times[255] - times[0];
    assert!(
        (255 * 112 - 15..=255 * 112 + 15).contains(&total),
        "{total}"
    );
}

#[test]
fn multi_sector_read() {
    let (disk, img) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    s.seek(2);
    s.out(0x3F, 2);
    s.out(0x5F, 1);
    let t0 = s.t;
    s.out(0x1F, 0x90);
    let data = s.read_loop(0, 20_000 * MS);
    let st = s.inp(0x1F);
    assert_eq!(data.len(), 16 * 256);
    assert_eq!(data, &img[4 * 4096..5 * 4096]);
    assert_eq!(s.inp(0x5F), 17);
    assert_eq!(
        st & (S_RNF | S_BUSY),
        S_RNF,
        "runs off the end of the track: RNF"
    );
    // Interleave 2: two revolutions for the 16 sectors, then 5 more to give up.
    let ms = (s.t - t0) / MS;
    assert!((1300..=1500).contains(&ms), "{ms} ms");
}

#[test]
fn write_sector_and_read_back() {
    let (disk, img) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    assert!(!s.b.disk(0).unwrap().modified());
    s.seek(3);
    s.side(1);
    let data: Vec<u8> = (0..256).map(|i| (i * 3 + 1) as u8).collect();
    let (n, st) = s.write_sector(3, 7, &data);
    assert_eq!((n, st), (256, 0));
    let (back, st) = s.read_sector(3, 7);
    assert_eq!(st, 0);
    assert_eq!(back, data);
    let d = s.b.disk(0).unwrap();
    assert!(d.modified());
    assert_eq!(d.read_sector(3, 1, 7).unwrap(), (data.clone(), true));
    // Nothing else changed.
    let mut expect = img.clone();
    expect[(7 * 16 + 6) * 256..][..256].copy_from_slice(&data);
    assert_eq!(d.to_trd(), expect);
}

#[test]
fn write_protect() {
    let (mut disk, _) = pattern_disk();
    disk.set_write_protected(true);
    let mut s = Sim::new(Some(disk));
    assert!(s.inp(0x1F) & S_WP != 0, "Type I status shows write protect");
    let (n, st) = s.write_sector(0, 1, &[0; 256]);
    assert_eq!(n, 0);
    assert_eq!(st & (S_WP | S_BUSY), S_WP);
    let st = s.write_track(&[0x4E; 100]);
    assert_eq!(st & (S_WP | S_BUSY), S_WP);
    assert!(!s.b.disk(0).unwrap().modified());
}

#[test]
fn deleted_data_mark_and_record_type() {
    let (disk, _) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    s.out(0x3F, 0);
    s.out(0x5F, 4);
    s.out(0x1F, 0xA1); // write sector with deleted data mark
    s.write_loop(&[0x55; 256], 0, 20_000 * MS);
    assert_eq!(s.inp(0x1F), 0);
    let (d, st) = s.read_sector(0, 4);
    assert_eq!(d, vec![0x55; 256]);
    assert_eq!(st, S_RECORD, "record type: deleted data mark");
    let (_, st) = s.read_sector(0, 5);
    assert_eq!(st, 0);
}

#[test]
fn read_address() {
    let (disk, _) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    s.seek(6);
    let mut ids = Vec::new();
    let mut times = Vec::new();
    for _ in 0..17 {
        s.out(0x1F, 0xC0);
        let b = s.read_loop(0, 1000 * MS);
        times.push(s.t);
        assert_eq!(s.inp(0x1F), 0);
        assert_eq!(b.len(), 6);
        assert_eq!(
            s.inp(0x5F),
            b[0],
            "READ ADDRESS puts the track into the sector register"
        );
        ids.push(b);
    }
    let order: Vec<u8> = ids.iter().map(|b| b[2]).collect();
    // Consecutive commands see consecutive IDs in rotational order.
    let pos = order.iter().position(|&r| r == 1).unwrap();
    let il = [1u8, 9, 2, 10, 3, 11, 4, 12, 5, 13, 6, 14, 7, 15, 8, 16];
    for k in 0..16 {
        assert_eq!(order[(pos + k) % 16], il[k]);
    }
    for b in &ids {
        assert_eq!(
            (b[0], b[1], b[3]),
            (6, 0, 1),
            "C H N as TR-DOS formats them"
        );
    }
    for w in times.windows(2) {
        let cells = (w[1] - w[0]) as f64 / 112.0;
        // 368 bytes per sector slot; 730 from sector 16 across the index
        // to sector 1 (TR-DOS leaves 352 bytes of 4E before the index).
        let slot = (368.0 - 3.0..368.0 + 3.0).contains(&cells)
            || (730.0 - 3.0..730.0 + 3.0).contains(&cells);
        assert!(slot, "IDs {cells} cells apart");
    }
}

#[test]
fn record_not_found_after_five_revolutions() {
    let (disk, _) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    let t0 = s.t;
    let (d, st) = s.read_sector(0, 17);
    let ms = (s.t - t0) / MS;
    assert!(d.is_empty());
    assert_eq!(st, S_RNF);
    assert!((800..=1000).contains(&ms), "RNF after {ms} ms");
    // Wrong track register: also RNF.
    let (_, st) = s.read_sector(5, 1);
    assert_eq!(st, S_RNF);
    // Side compare: C = 1, S = 1 does not match the H = 0 IDs; S = 0 does.
    s.out(0x3F, 0);
    s.out(0x5F, 1);
    s.out(0x1F, 0x8A);
    s.read_loop(0, 2000 * MS);
    assert_eq!(s.inp(0x1F), S_RNF);
    s.out(0x1F, 0x82);
    assert_eq!(s.read_loop(0, 2000 * MS).len(), 256);
    assert_eq!(s.inp(0x1F), 0);
}

#[test]
fn lost_data_when_the_cpu_is_too_slow() {
    let (disk, img) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    // A loop of ~180 T per byte cannot keep up with 112 T per byte.
    s.out(0x3F, 0);
    s.out(0x5F, 2);
    s.out(0x1F, 0x80);
    let d = s.read_loop(120, 20_000 * MS);
    let st = s.inp(0x1F);
    assert!(st & S_LOST != 0, "status {st:#04x}");
    assert!(d.len() < 256);
    assert_ne!(d, sector_of(&img, 0, 1)[..d.len()]);
    // The same for writing: missing bytes are written as zeros.
    s.out(0x3F, 0);
    s.out(0x5F, 3);
    s.out(0x1F, 0xA0);
    let data = vec![0xAA; 256];
    s.write_loop(&data, 120, 20_000 * MS);
    let st = s.inp(0x1F);
    assert!(st & S_LOST != 0);
    let (back, crc_ok) = s.b.disk(0).unwrap().read_sector(0, 0, 3).unwrap();
    assert!(crc_ok, "the CRC covers what was written");
    assert!(back.contains(&0) && back.contains(&0xAA));
    // Write sector without supplying the first byte in gap 2: nothing written.
    s.out(0x5F, 5);
    s.out(0x1F, 0xA0);
    let st = s.wait_intrq(1000 * MS);
    assert_eq!(st & (S_LOST | S_BUSY), S_LOST);
    assert_eq!(
        s.b.disk(0).unwrap().read_sector(0, 0, 5).unwrap().0,
        sector_of(&img, 0, 4)
    );
}

#[test]
fn format_a_tr_dos_disk_with_write_track() {
    let mut s = Sim::new(Some(Disk::blank(80, 2)));
    for cyl in 0..80u8 {
        s.seek(cyl);
        for side in 0..2 {
            s.side(side);
            let st = s.format_track_trdos(cyl);
            assert_eq!(st & !S_HEAD, 0, "write track status {st:#04x}");
        }
    }
    s.side(0);
    // Byte for byte the raw tracks of a TRD image converted with the TR-DOS
    // layout (all sectors zero).
    let zeros = Disk::from_trd(&vec![0; 80 * 2 * 4096]).unwrap();
    assert!(
        s.b.disk(0).unwrap().to_udi() == zeros.to_udi(),
        "raw tracks differ from the TR-DOS layout"
    );
    // Write the disk information sector as FORMAT does, then read back.
    s.seek(0);
    let reference = Disk::new_trdos(80, 2, "FERRITE");
    let info = reference.read_sector(0, 0, 9).unwrap().0;
    let (n, st) = s.write_sector(0, 9, &info);
    assert_eq!((n, st), (256, 0));
    let d = s.b.disk(0).unwrap();
    assert!(d.modified());
    assert_eq!(d.info().unwrap().label, "FERRITE");
    assert_eq!(d.info().unwrap().free_sectors, 2544);
    assert_eq!(d.to_trd(), reference.to_trd());
    // And the controller reads them.
    s.seek(40);
    let (data, st) = s.read_sector(40, 12);
    assert_eq!((data.len(), st), (256, 0));
}

#[test]
fn write_track_special_bytes_and_crc_errors() {
    let mut s = Sim::new(Some(Disk::blank(80, 2)));
    // Sector 1: good. Sector 2: data CRC replaced by two plain bytes.
    // Sector 3: ID CRC wrong. Sector 4: deleted.
    let mut t = vec![0x4E; 20];
    let sector = |t: &mut Vec<u8>, r: u8, id_crc: bool, mark: u8, data_crc: bool| {
        t.extend([0; 12]);
        t.extend([0xF5; 3]);
        t.extend([0xFE, 0, 0, r, 1]);
        if id_crc {
            t.push(0xF7)
        } else {
            t.extend([0x12, 0x34])
        }
        t.extend([0x4E; 22]);
        t.extend([0; 12]);
        t.extend([0xF5; 3]);
        t.push(mark);
        t.extend(vec![r; 256]);
        if data_crc {
            t.push(0xF7)
        } else {
            t.extend([0x12, 0x34])
        }
        t.extend([0x4E; 40]);
    };
    sector(&mut t, 1, true, 0xFB, true);
    sector(&mut t, 2, true, 0xFB, false);
    sector(&mut t, 3, false, 0xFB, true);
    sector(&mut t, 4, true, 0xF8, true);
    t.extend(vec![0x4E; 6000]);
    assert_eq!(s.write_track(&t) & !S_HEAD, 0);
    let (d, st) = s.read_sector(0, 1);
    assert_eq!((d, st), (vec![1; 256], 0));
    let (d, st) = s.read_sector(0, 2);
    assert_eq!(
        (d, st),
        (vec![2; 256], S_CRC),
        "data CRC error after the data"
    );
    let (d, st) = s.read_sector(0, 3);
    assert!(d.is_empty());
    assert_eq!(st, S_RNF | S_CRC, "ID CRC error: RNF with CRC");
    let (d, st) = s.read_sector(0, 4);
    assert_eq!((d, st), (vec![4; 256], S_RECORD));
    // READ TRACK gives the raw bytes from the index: the F5s are A1, F7 two
    // CRC bytes.
    s.out(0x1F, 0xE4);
    let raw = s.read_loop(0, 2000 * MS);
    assert_eq!(s.inp(0x1F) & !S_HEAD, 0);
    assert_eq!(raw.len(), 6250);
    assert_eq!(&raw[..20], &[0x4E; 20]);
    assert_eq!(&raw[32..36], &[0xA1, 0xA1, 0xA1, 0xFE]);
    let id_crc = !0u16; // placeholder, checked below through READ ADDRESS
    let _ = id_crc;
    // READ ADDRESS of sector 3 reports the CRC error.
    let mut seen_bad = false;
    for _ in 0..4 {
        s.out(0x1F, 0xC0);
        let b = s.read_loop(0, 1000 * MS);
        let st = s.inp(0x1F);
        if b[2] == 3 {
            assert_eq!(st, S_CRC);
            assert_eq!(&b[4..6], &[0x12, 0x34]);
            seen_bad = true;
        } else {
            assert_eq!(st, 0);
        }
    }
    assert!(seen_bad);
}

#[test]
fn write_track_without_data_is_lost_data() {
    let mut s = Sim::new(Some(Disk::blank(80, 2)));
    s.out(0x1F, 0xF0);
    let st = s.wait_intrq(1000 * MS);
    assert_eq!(st & (S_LOST | S_BUSY), S_LOST);
    assert!(!s.b.disk(0).unwrap().modified());
}

#[test]
fn force_interrupt() {
    let (disk, _) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    // D0 during a read: terminated, busy off, no INTRQ.
    s.out(0x3F, 0);
    s.out(0x5F, 17); // never found
    s.out(0x1F, 0x80);
    s.idle(50 * MS);
    assert!(s.inp(0x1F) & S_BUSY != 0);
    s.out(0x1F, 0xD0);
    assert_eq!(s.inp(0xFF) & 0x80, 0);
    let st = s.inp(0x1F);
    assert_eq!(st & S_BUSY, 0);
    s.idle(2000 * MS);
    assert_eq!(s.inp(0xFF) & 0x80, 0, "no interrupt later either");
    // D0 when idle: Type I status (index, track 0 ...).
    s.out(0x1F, 0xD0);
    let mut saw_index = false;
    for _ in 0..100 {
        let st = s.inp(0x1F);
        assert!(st & S_TRACK0 != 0);
        saw_index |= st & S_INDEX != 0;
        s.idle(3 * MS);
    }
    assert!(saw_index);
    // D8: immediate interrupt, not cleared by reading the status.
    s.out(0x1F, 0xD8);
    assert!(s.inp(0xFF) & 0x80 != 0);
    s.inp(0x1F);
    assert!(s.inp(0xFF) & 0x80 != 0, "D8 holds INTRQ");
    s.out(0x1F, 0xD0);
    assert_eq!(s.inp(0xFF) & 0x80, 0, "D0 clears it");
    // D4: an interrupt at every index pulse.
    s.out(0x1F, 0xD4);
    let mut edges = Vec::new();
    let t_end = s.t + 1000 * MS;
    while s.t < t_end {
        if s.inp(0xFF) & 0x80 != 0 {
            edges.push(s.t);
            s.inp(0x1F); // clears INTRQ until the next pulse
        }
        s.idle(100);
    }
    assert!(
        (4..=6).contains(&edges.len()),
        "{} index interrupts in 1 s",
        edges.len()
    );
    for w in edges.windows(2) {
        let ms = (w[1] - w[0]) / MS;
        assert!((199..=201).contains(&ms), "{ms} ms between index pulses");
    }
    s.out(0x1F, 0xD0);
}

#[test]
fn index_pulse_and_head_unload() {
    let (disk, _) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    s.command(0x08); // restore with h = 1
    assert_eq!(s.b.activity(), Some(0));
    // Index bit: 4 ms of every 200 ms.
    let mut on = 0;
    let mut changes = 0;
    let mut last = s.inp(0x1F) & S_INDEX;
    for _ in 0..1000 {
        let st = s.inp(0x1F);
        assert_eq!(st & (S_HEAD | S_NOT_READY), S_HEAD);
        if st & S_INDEX != 0 {
            on += 1;
        }
        if st & S_INDEX != last {
            changes += 1;
            last = st & S_INDEX;
        }
        s.idle(MS - 11);
    }
    assert!((19..=21).contains(&on), "index active {on} ms of 1000");
    assert!((9..=11).contains(&changes));
    // Idle for 15 revolutions in all: HLD drops, the motor stops, not ready.
    s.idle(2500 * MS);
    let st = s.inp(0x1F);
    assert_eq!(st & (S_HEAD | S_NOT_READY), S_NOT_READY);
    assert_eq!(s.b.activity(), None);
    for _ in 0..300 {
        assert_eq!(s.inp(0x1F) & S_INDEX, 0, "no index with the motor off");
        s.idle(MS);
    }
    // A read sector now is refused: not ready.
    s.out(0x3F, 0);
    s.out(0x5F, 1);
    s.out(0x1F, 0x80);
    let st = s.wait_intrq(10 * MS);
    assert_eq!(st & (S_NOT_READY | S_BUSY), S_NOT_READY);
}

#[test]
fn bit3_bitbang_index_pulses_stop_the_motor() {
    // TR-DOS (02B9) toggles bit 3 to give the controller index pulses when
    // there is no disk, so that HLD drops after 15 of them.
    let mut s = Sim::new(None);
    s.command(0x08);
    assert_eq!(s.b.activity(), Some(0));
    assert_eq!(s.inp(0x1F) & S_INDEX, 0, "no disk: no index");
    let mut v = 0x3C;
    for _ in 0..32 {
        v ^= 0x08;
        s.out(0xFF, v);
        assert_eq!(s.inp(0x1F) & S_INDEX != 0, v & 0x08 == 0);
        s.idle(500);
    }
    assert_eq!(s.b.activity(), None);
}

#[test]
fn no_disk_command_hangs_busy() {
    let mut s = Sim::new(None);
    s.seek(0);
    s.out(0x3F, 0);
    s.out(0x5F, 1);
    s.out(0x1F, 0x80);
    s.idle(3000 * MS);
    let st = s.inp(0x1F);
    assert_eq!(
        st & S_BUSY,
        S_BUSY,
        "no index pulses: the search never gives up"
    );
    assert_eq!(s.inp(0xFF) & 0xC0, 0);
    s.out(0x1F, 0xD0);
    assert_eq!(s.inp(0x1F) & S_BUSY, 0);
}

#[test]
fn fm_density_does_not_read_mfm() {
    let (disk, _) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    s.sys = 0x7C;
    s.side(0);
    let (d, st) = s.read_sector(0, 1);
    assert!(d.is_empty());
    assert_eq!(st, S_RNF);
    // Format an FM track and read it back in FM.
    let mut t = vec![0xFF; 16];
    for r in 1..=5u8 {
        t.extend([0u8; 6]);
        t.extend([0xFE, 1, 0, r, 1, 0xF7]);
        t.extend([0xFF; 11]);
        t.extend([0u8; 6]);
        t.push(0xFB);
        t.extend(vec![r ^ 0x80; 256]);
        t.push(0xF7);
        t.extend([0xFF; 27]);
    }
    t.extend(vec![0xFF; 3000]);
    s.seek(1);
    assert_eq!(s.write_track(&t) & !S_HEAD, 0);
    let (d, st) = s.read_sector(1, 4);
    assert_eq!((d, st), (vec![0x84; 256], 0));
    // FM byte cells are 64 µs: 224 T.
    s.out(0x1F, 0xE0);
    let t0 = s.t;
    let raw = s.read_loop(0, 2000 * MS);
    assert_eq!(raw.len(), 3125);
    assert!(s.t - t0 > 200 * MS);
    // MFM cannot read the FM track.
    s.sys = 0x3C;
    s.side(0);
    let (_, st) = s.read_sector(1, 4);
    assert_eq!(st, S_RNF);
}

#[test]
fn drives_and_sides_are_independent() {
    let (disk, img) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    let other = Disk::new_trdos(80, 2, "B");
    s.b.insert(1, other);
    s.seek(10);
    s.out(0xFF, 0x3D); // drive B
    s.command(0x08); // B's head is at 0 already
    assert_eq!(s.b.drive_cylinder(0), 10);
    assert_eq!(s.b.drive_cylinder(1), 0);
    let (d, st) = s.read_sector(0, 9);
    assert_eq!(st, 0);
    assert_eq!(&d[0xF5..0xF6], b"B");
    assert_eq!(s.b.activity(), Some(1));
    s.out(0xFF, 0x3C);
    s.out(0x3F, 10);
    let (d, _) = s.read_sector(10, 1);
    assert_eq!(d, sector_of(&img, 20, 0));
    // An empty, unconnected drive C gives no TRACK 00.
    s.b.set_drive_connected(2, false);
    s.out(0xFF, 0x3E);
    s.out(0x1F, 0x0B);
    s.idle(500 * MS);
    assert_eq!(
        s.inp(0x1F) & (S_BUSY | S_TRACK0),
        S_BUSY,
        "restore still stepping"
    );
}

#[test]
fn ports_follow_tr_dos_paging() {
    let (disk, _) = pattern_disk();
    let mut s = Sim::new(Some(disk));
    assert!(!s.b.m1(0x8000, true));
    assert_eq!(s.b.port_read(0x1F, s.t + 10), None);
    assert!(!s.b.port_write(0x1F, 0x08, s.t + 20));
    assert!(s.b.m1(0x3D2F, true));
    assert!(s.b.port_read(0x1F, s.t + 30).is_some());
}

#[test]
fn command_while_busy_replaces_the_running_one() {
    // TR-DOS's retry path issues RESTORE while a READ SECTOR is still
    // searching (no disk: no index pulses, so the read never ends).
    let mut s = Sim::new(None);
    s.seek(3);
    s.out(0x3F, 3);
    s.out(0x5F, 1);
    s.out(0x1F, 0x80);
    s.idle(100 * MS);
    assert!(s.inp(0x1F) & S_BUSY != 0);
    let st = s.command(0x0B); // restore, h, 30 ms
    assert_eq!(st & S_BUSY, 0);
    assert!(
        st & S_TRACK0 != 0,
        "the RESTORE ran: Type I status, track 0"
    );
    assert_eq!(s.b.drive_cylinder(0), 0);
}
