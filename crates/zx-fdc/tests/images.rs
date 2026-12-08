//! DSK / EDSK parsing and round trips.

mod common;

use common::*;
use zx_fdc::Disk;

/// An EDSK using every feature the format has.
fn feature_edsk() -> Vec<u8> {
    edsk(42, 2, |c, s| match (c, s) {
        // Unformatted tracks (size 0 in the table).
        (5, 1) | (41, 0) => None,
        // IDs out of order, odd sizes, status bytes, weak sector.
        (0, 0) => Some(Trk {
            n: 2,
            gap3: 0x2A,
            filler: 0xE5,
            sectors: vec![
                Sec::new([0, 0, 0xC1, 2], sector_data(0, 0, 0xC1, 512)),
                Sec::new([0, 0, 0xC6, 2], sector_data(0, 0, 0xC6, 512)).flags(0x20, 0x20),
                Sec::new([0, 0, 0xC2, 2], sector_data(0, 0, 0xC2, 512)).flags(0, 0x40),
                // Weak sector: three different copies.
                Sec::new(
                    [0, 0, 0xC7, 2],
                    (0..1536).map(|i| (i * 7 / 3) as u8).collect(),
                )
                .flags(0x20, 0x20),
                // Shorter than 128 << N.
                Sec::new([0, 0, 0xC3, 6], sector_data(0, 0, 0xC3, 0x1800)),
                // Longer than 128 << N, not a multiple: data + CRC + gap.
                Sec::new([0, 0, 0xC8, 1], sector_data(0, 0, 0xC8, 256 + 2 + 40)),
                // Missing data address mark: no data.
                Sec::new([0, 0, 0xC4, 2], vec![]).flags(0x01, 0x01),
                // ID with odd C/H.
                Sec::new([0xFF, 7, 0xC9, 0], sector_data(0, 0, 0xC9, 128)),
            ],
        }),
        // More than 29 sectors (extended Track-Info block).
        (1, 1) => Some(Trk {
            n: 0,
            gap3: 0x07,
            filler: 0x00,
            sectors: (0..32)
                .map(|r| Sec::new([1, 1, r, 0], sector_data(1, 1, r, 128)))
                .collect(),
        }),
        _ => Some(plus3_track(c, s)),
    })
}

#[test]
fn edsk_round_trip_is_byte_exact() {
    let img = feature_edsk();
    let disk = Disk::from_dsk(&img).unwrap();
    assert_eq!(disk.sides(), 2);
    assert_eq!(disk.tracks(), 42);
    assert!(!disk.modified());
    let out = disk.to_dsk();
    assert_eq!(&out[..0x22], &img[..0x22], "signature");
    assert_eq!(&out[0x22..0x30], b"Ferrite zx-fdc");
    assert_eq!(out.len(), img.len());
    assert_eq!(&out[0x30..], &img[0x30..]);
    // And once more through the parser.
    assert_eq!(Disk::from_dsk(&out).unwrap().to_dsk(), out);
}

#[test]
fn standard_dsk_parses_and_converts() {
    let img = std_dsk(40, 1, plus3_track);
    let disk = Disk::from_dsk(&img).unwrap();
    assert_eq!(disk.tracks(), 40);
    assert_eq!(disk.sides(), 1);
    let ext = disk.to_dsk();
    assert!(ext.starts_with(b"EXTENDED CPC DSK File\r\nDisk-Info\r\n"));
    // The EDSK version is what an EDSK writer would have produced.
    let expect = edsk(40, 1, |c, s| Some(plus3_track(c, s)));
    assert_eq!(&ext[0x30..], &expect[0x30..]);
}

#[test]
fn standard_dsk_double_sided_interleaving() {
    let img = std_dsk(40, 2, plus3_track);
    let ext = Disk::from_dsk(&img).unwrap().to_dsk();
    let expect = edsk(40, 2, |c, s| Some(plus3_track(c, s)));
    assert_eq!(&ext[0x30..], &expect[0x30..]);
}

#[test]
fn standard_dsk_with_8k_sectors_stored_as_0x1800() {
    // CPCEMU stored N = 6 sectors in 0x1800 bytes.
    let mut img = std_dsk(1, 1, |c, s| Trk {
        n: 2,
        gap3: 0x2A,
        filler: 0xE5,
        sectors: vec![Sec::new([c, s, 1, 6], sector_data(c, s, 1, 512))],
    });
    // Rewrite as track N = 6 with a 0x1900-byte track block.
    let size = 0x100 + 0x1800;
    img[0x32] = size as u8;
    img[0x33] = (size >> 8) as u8;
    img[0x100 + 0x14] = 6;
    img.resize(0x100 + size, 0x55);
    let disk = Disk::from_dsk(&img).unwrap();
    let ext = disk.to_dsk();
    // One sector of 0x1800 bytes: block = 256 + 0x1800.
    assert_eq!(ext[0x34], ((0x100 + 0x1800) / 256) as u8);
    assert_eq!(&ext[0x100 + 0x18 + 6..0x100 + 0x18 + 8], &[0x00, 0x18]);
}

#[test]
fn blank_disk_is_unformatted() {
    let d = Disk::blank(2, 80);
    assert_eq!(d.sides(), 2);
    assert_eq!(d.tracks(), 80);
    let img = d.to_dsk();
    assert_eq!(img.len(), 256);
    assert_eq!(img[0x30], 80);
    assert_eq!(img[0x31], 2);
    assert!(img[0x34..].iter().all(|&b| b == 0));
    let back = Disk::from_dsk(&img).unwrap();
    assert_eq!(back.tracks(), 80);
}

#[test]
fn bad_images_are_rejected() {
    assert!(Disk::from_dsk(&[]).is_err());
    assert!(Disk::from_dsk(&[0u8; 300]).is_err());
    let mut img = edsk(1, 1, |c, s| Some(plus3_track(c, s)));
    img[0x31] = 3;
    assert!(Disk::from_dsk(&img).is_err());
    let mut img = edsk(1, 1, |c, s| Some(plus3_track(c, s)));
    img[0x100] = b'X'; // broken Track-Info signature
    assert!(Disk::from_dsk(&img).is_err());
}

#[test]
fn truncated_image_is_padded() {
    let mut img = edsk(2, 1, |c, s| Some(plus3_track(c, s)));
    img.truncate(img.len() - 1000);
    let d = Disk::from_dsk(&img).unwrap();
    assert_eq!(d.tracks(), 2);
}

#[test]
fn write_protect_and_modified_flags() {
    let mut d = plus3_disk();
    assert!(!d.write_protected());
    d.set_write_protected(true);
    assert!(d.write_protected());
    assert!(!d.modified());
    d.clear_modified();
    assert!(!d.modified());
}

#[test]
fn legacy_edsk_with_zero_lengths_uses_n() {
    let mut img = edsk(1, 1, |c, s| Some(plus3_track(c, s)));
    for k in 0..9 {
        img[0x100 + 0x18 + 8 * k + 6] = 0;
        img[0x100 + 0x18 + 8 * k + 7] = 0;
    }
    let out = Disk::from_dsk(&img).unwrap().to_dsk();
    assert_eq!(
        &out[0x30..],
        &edsk(1, 1, |c, s| Some(plus3_track(c, s)))[0x30..]
    );
}
