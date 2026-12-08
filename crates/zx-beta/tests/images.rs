//! TRD / SCL / UDI / FDI images and the TR-DOS catalogue.

mod common;

use common::pattern_trd;
use zx_beta::trdos::build_scl;
use zx_beta::{Disk, ImageFormat};

#[test]
fn trd_round_trip() {
    for (cyls, sides) in [(80, 2), (40, 2), (80, 1), (40, 1)] {
        let img = pattern_trd(cyls, sides);
        let d = Disk::from_trd(&img).unwrap();
        assert_eq!((d.cylinders() as usize, d.sides() as usize), (cyls, sides));
        assert!(!d.modified());
        assert_eq!(d.to_trd(), img, "{cyls} x {sides}");
        // Logical track numbering: cylinder x sides + side.
        let lt = if sides == 2 { 2 * 3 + 1 } else { 3 };
        let side = if sides == 2 { 1 } else { 0 };
        let (s, ok) = d.read_sector(3, side, 5).unwrap();
        assert!(ok);
        assert_eq!(s, &img[(lt * 16 + 4) * 256..][..256]);
    }
}

#[test]
fn truncated_trd_is_padded_to_its_geometry() {
    let mut img = pattern_trd(80, 2);
    img.truncate(100 * 256);
    let d = Disk::from_trd(&img).unwrap();
    assert_eq!((d.cylinders(), d.sides()), (80, 2));
    let out = d.to_trd();
    assert_eq!(out.len(), 655_360);
    assert_eq!(&out[..img.len()], &img[..]);
    assert!(out[img.len()..].iter().all(|&b| b == 0));
    // A file larger than its disk type says: more cylinders.
    let mut big = pattern_trd(40, 2);
    big.extend(vec![0x11; 4 * 8192]);
    assert_eq!(Disk::from_trd(&big).unwrap().cylinders(), 44);
}

#[test]
fn bad_trd_images() {
    assert!(Disk::from_trd(&[]).is_err());
    assert!(Disk::from_trd(&[0; 1000]).is_err());
    assert!(Disk::from_trd(&vec![0; 87 * 8192]).is_err());
}

fn header(name: &str, ext: u8, start: u16, len: u16, sectors: u8) -> [u8; 14] {
    let mut h = [0x20u8; 14];
    h[..name.len()].copy_from_slice(name.as_bytes());
    h[8] = ext;
    h[9..11].copy_from_slice(&start.to_le_bytes());
    h[11..13].copy_from_slice(&len.to_le_bytes());
    h[13] = sectors;
    h
}

#[test]
fn scl_to_trd() {
    let boot: Vec<u8> = (0..300).map(|i| i as u8).collect();
    let code: Vec<u8> = (0..6912).map(|i| (i * 7) as u8).collect();
    let tiny = vec![0xEE; 10];
    let files = vec![
        (header("boot", b'B', 300, 280, 2), boot.clone()),
        (header("screen", b'C', 16384, 6912, 27), code.clone()),
        (header("x", b'C', 32768, 10, 1), tiny.clone()),
    ];
    let scl = build_scl(&files);
    let (d, fmt) = Disk::open(&scl).unwrap();
    assert_eq!(fmt, ImageFormat::Scl);
    assert_eq!((d.cylinders(), d.sides()), (80, 2));
    let cat = d.catalogue();
    let names: Vec<String> = cat.iter().map(|f| f.display_name()).collect();
    assert_eq!(names, ["boot    <B>", "screen  <C>", "x       <C>"]);
    assert_eq!(cat[0].name(), "boot");
    assert_eq!(
        (cat[0].first_track, cat[0].first_sector, cat[0].sectors),
        (1, 0, 2)
    );
    assert_eq!(
        (cat[1].first_track, cat[1].first_sector, cat[1].sectors),
        (1, 2, 27)
    );
    assert_eq!((cat[2].first_track, cat[2].first_sector), (2, 13));
    assert_eq!((cat[1].start, cat[1].length), (16384, 6912));
    assert_eq!(&d.file_data(&cat[0])[..300], &boot[..]);
    assert_eq!(&d.file_data(&cat[1])[..6912], &code[..]);
    assert_eq!(&d.file_data(&cat[2])[..10], &tiny[..]);
    let info = d.info().unwrap();
    assert_eq!(
        (info.files, info.free_sectors, info.disk_type),
        (3, 2544 - 30, 0x16)
    );
    assert_eq!((info.first_free_track, info.first_free_sector), (2, 14));
    // The TRD image: catalogue in sector 0, file data from track 1.
    let trd = d.to_trd();
    assert_eq!(&trd[..14], &files[0].0);
    assert_eq!(&trd[14..16], &[0, 1]);
    assert_eq!(&trd[4096..4096 + 300], &boot[..]);
    assert_eq!(trd[0x8E7], 0x10);
    // A wrong checksum is tolerated, truncation is not.
    let mut bad = scl.clone();
    let n = bad.len();
    bad[n - 1] ^= 0xFF;
    assert!(Disk::from_scl(&bad).is_ok());
    assert!(Disk::from_scl(&scl[..scl.len() - 300]).is_err());
    assert!(Disk::from_scl(b"SINCLAIR").is_err());
    assert!(Disk::from_scl(b"NOTSCL").is_err());
}

#[test]
fn scl_too_big() {
    let files: Vec<_> = (0..11)
        .map(|i| {
            (
                header(&format!("f{i}"), b'C', 0, 0, 255),
                vec![0; 255 * 256],
            )
        })
        .collect();
    assert!(
        Disk::from_scl(&build_scl(&files)).is_err(),
        "2805 sectors do not fit"
    );
}

#[test]
fn new_disk_catalogue_and_add_file() {
    let mut d = Disk::new_trdos(80, 2, "MYDISK");
    assert!(d.catalogue().is_empty());
    let info = d.info().unwrap();
    assert_eq!(info.label, "MYDISK");
    assert_eq!(
        (info.free_sectors, info.files, info.disk_type),
        (2544, 0, 0x16)
    );
    let data: Vec<u8> = (0..1000).map(|i| (i % 251) as u8).collect();
    d.add_file("prog", b'C', 0x8000, 1000, &data).unwrap();
    d.add_file("two", b'B', 50, 40, &[1; 50]).unwrap();
    assert!(d.modified());
    let cat = d.catalogue();
    assert_eq!(cat.len(), 2);
    assert_eq!(cat[0].display_name(), "prog    <C>");
    assert_eq!(
        (cat[0].first_track, cat[0].first_sector, cat[0].sectors),
        (1, 0, 4)
    );
    assert_eq!(
        (cat[1].first_track, cat[1].first_sector, cat[1].sectors),
        (1, 4, 1)
    );
    assert_eq!(&d.file_data(&cat[0])[..1000], &data[..]);
    assert_eq!(d.info().unwrap().free_sectors, 2544 - 5);
    // Survives a TRD round trip.
    let d2 = Disk::from_trd(&d.to_trd()).unwrap();
    assert_eq!(d2.catalogue(), cat);
    // Single-sided 40-track disk.
    let d = Disk::new_trdos(40, 1, "S");
    assert_eq!(d.info().unwrap().disk_type, 0x19);
    assert_eq!(d.info().unwrap().free_sectors, 624);
    assert_eq!(d.to_trd().len(), 40 * 4096);
}

#[test]
fn deleted_files_are_hidden() {
    let mut img = Disk::new_trdos(80, 2, "").to_trd();
    let mut e = [0x20u8; 16];
    e[0] = 0x01;
    e[8] = b'C';
    e[13] = 1;
    e[15] = 1;
    img[..16].copy_from_slice(&e);
    e[0] = b'k';
    img[16..32].copy_from_slice(&e);
    let d = Disk::from_trd(&img).unwrap();
    let cat = d.catalogue();
    assert_eq!(cat.len(), 1);
    assert_eq!(cat[0].name(), "k");
}

#[test]
fn blank_disk_has_no_catalogue() {
    let d = Disk::blank(80, 2);
    assert!(d.catalogue().is_empty());
    assert!(d.info().is_none());
    assert_eq!(d.read_sector(0, 0, 1), None);
    assert_eq!(d.to_trd(), vec![0; 655_360]);
    assert_eq!(Disk::blank(40, 1).to_trd().len(), 40 * 4096);
}

#[test]
fn udi_round_trip() {
    let d = Disk::from_trd(&pattern_trd(80, 2)).unwrap();
    let udi = d.to_udi();
    assert_eq!(&udi[..4], b"UDI!");
    let (back, fmt) = Disk::open(&udi).unwrap();
    assert_eq!(fmt, ImageFormat::Udi);
    assert_eq!(back, d);
    assert_eq!(back.to_trd(), d.to_trd());
    let mut bad = udi.clone();
    bad[100] ^= 1;
    assert!(Disk::from_udi(&bad).unwrap_err().contains("CRC"));
    assert!(Disk::from_udi(&udi[..udi.len() - 1]).is_err());
}

#[test]
fn udi_crc_matches_reference_code() {
    // The format's reference CRC ("udi_buggy_crc": a signed 32-bit register,
    // so the right shift is arithmetic), reimplemented with i64 arithmetic
    // truncated to 32 bits, against the CRC stored by to_udi.
    let udi = Disk::new_trdos(40, 1, "CRC").to_udi();
    let (body, stored) = udi.split_at(udi.len() - 4);
    let mut crc: i64 = -1;
    for &b in body {
        crc = (crc ^ (-1 ^ b as i64)) as i32 as i64;
        for _ in 0..8 {
            let temp = -(crc & 1);
            crc >>= 1; // sign-extending, as on the i32
            crc = (crc ^ (0xEDB8_8320u32 as i32 as i64 & temp)) as i32 as i64;
        }
        crc = (crc ^ -1) as i32 as i64;
    }
    assert_eq!(
        crc as i32 as u32,
        u32::from_le_bytes(stored.try_into().unwrap())
    );
}

#[test]
fn fdi_image() {
    // Two cylinders, one side, 2 sectors per track (sector 2 deleted).
    let mut f = b"FDI".to_vec();
    f.push(0); // not write protected
    f.extend(2u16.to_le_bytes());
    f.extend(1u16.to_le_bytes());
    let text_off = 0u16;
    f.extend(text_off.to_le_bytes());
    let hdr_len = 14 + 2 * (7 + 2 * 7);
    f.extend((hdr_len as u16).to_le_bytes()); // data offset
    f.extend(0u16.to_le_bytes()); // no extra header
    for c in 0..2u8 {
        f.extend(((c as u32) * 512).to_le_bytes());
        f.extend([0, 0]);
        f.push(2);
        for (k, r) in [1u8, 2].iter().enumerate() {
            f.extend([c, 0, *r, 1, if *r == 2 { 0x82 } else { 0x02 }]);
            f.extend(((k * 256) as u16).to_le_bytes());
        }
    }
    assert_eq!(f.len(), hdr_len);
    for c in 0..2u8 {
        for r in 1..=2u8 {
            f.extend(vec![c * 16 + r; 256]);
        }
    }
    let (d, fmt) = Disk::open(&f).unwrap();
    assert_eq!(fmt, ImageFormat::Fdi);
    assert_eq!((d.cylinders(), d.sides()), (2, 1));
    assert_eq!(d.read_sector(1, 0, 2).unwrap(), (vec![18; 256], true));
    assert_eq!(d.read_sector(0, 0, 1).unwrap(), (vec![1; 256], true));
}

#[test]
fn open_detects_formats() {
    let trd = pattern_trd(80, 2);
    assert_eq!(Disk::open(&trd).unwrap().1, ImageFormat::Trd);
    assert!(Disk::open(b"udi!xxxxxxxxxxxxxxxxxxxx").is_err());
}

#[test]
fn write_protect_flag() {
    let mut d = Disk::new_trdos(80, 2, "");
    assert!(!d.write_protected());
    d.set_write_protected(true);
    assert!(d.write_protected());
    d.clear_modified();
    assert!(!d.modified());
}
