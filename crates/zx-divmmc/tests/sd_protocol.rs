//! The SD card's SPI protocol, driven through the DivMMC's ports exactly as
//! a Spectrum driver does (OUT to 0xE7 / 0xEB, IN from 0xEB).

mod common;

use common::{Fat, FatReader, Host, format};
use zx_divmmc::{BUSY_BYTES, CardKind, DivMmc, INIT_POLLS, SdCard, crc7, crc16};

/// An image whose sector n starts with n (u32 LE) and is otherwise
/// filled with a pattern depending on n and the offset.
fn pattern_image(sectors: usize) -> Vec<u8> {
    let mut img = vec![0u8; sectors * 512];
    for (n, s) in img.chunks_mut(512).enumerate() {
        for (i, b) in s.iter_mut().enumerate() {
            *b = (n * 7 + i * 13) as u8;
        }
        s[..4].copy_from_slice(&(n as u32).to_le_bytes());
    }
    img
}

fn divmmc_with(card: SdCard) -> DivMmc {
    let mut d = DivMmc::new(vec![0xFF; 8192], 128);
    d.insert_card(0, card);
    d
}

#[test]
fn power_up_needs_cmd0_with_crc() {
    let mut d = divmmc_with(SdCard::from_image(pattern_image(64)));
    let mut h = Host { d: &mut d, slot: 0 };
    h.select();
    // SD mode: CMD8 or a CMD0 with a wrong CRC are not answered.
    assert_eq!(h.command(8, 0x1AA), 0xFF);
    assert_eq!(h.frame([0x40, 0, 0, 0, 0, 0x01]), 0xFF);
    // Deselected, nothing is answered either.
    h.deselect();
    assert_eq!(h.command(0, 0), 0xFF);
    h.select();
    assert_eq!(h.frame([0x40, 0, 0, 0, 0, 0x95]), 0x01);
}

#[test]
fn response_timing_and_pipelined_reads() {
    let mut d = divmmc_with(SdCard::from_image(pattern_image(64)));
    let mut h = Host { d: &mut d, slot: 0 };
    h.select();
    for b in [0x40, 0, 0, 0, 0, 0x95] {
        h.out(b);
    }
    // The first IN returns the byte received during the CRC byte (the card
    // was still listening: 0xFF), the second the one of the N_CR byte, the
    // third R1.
    assert_eq!(h.inp(), 0xFF);
    assert_eq!(h.inp(), 0xFF);
    assert_eq!(h.inp(), 0x01);
    assert_eq!(h.inp(), 0xFF);
    // A write after a response: the byte received during the OUT is what
    // the next IN returns.
    for b in [0x48, 0, 0, 1, 0xAA, 0x87] {
        h.out(b);
    }
    h.out(0xFF); // N_CR
    h.out(0xFF); // receives R1
    assert_eq!(h.inp(), 0x01);
    assert_eq!(h.bytes(4), [0, 0, 1, 0xAA]);
}

#[test]
fn init_sequence_sdsc() {
    let mut d = divmmc_with(SdCard::with_kind(pattern_image(2048), CardKind::Sdsc));
    let mut h = Host { d: &mut d, slot: 0 };
    let (ocr, polls) = h.init();
    assert_eq!(polls, INIT_POLLS as usize + 1);
    assert_eq!(ocr, 0x80FF_8000, "powered up, standard capacity");
    assert!(h.d.card(0).unwrap().ready());
}

#[test]
fn init_sequence_sdhc() {
    let mut d = divmmc_with(SdCard::with_kind(pattern_image(2048), CardKind::Sdhc));
    let mut h = Host { d: &mut d, slot: 0 };
    let (ocr, _) = h.init();
    assert_eq!(ocr, 0xC0FF_8000, "powered up, CCS");
}

#[test]
fn ocr_before_init_and_sdhc_without_hcs() {
    let mut d = divmmc_with(SdCard::with_kind(pattern_image(2048), CardKind::Sdhc));
    let mut h = Host { d: &mut d, slot: 0 };
    h.select();
    assert_eq!(h.command(0, 0), 0x01);
    assert_eq!(h.command(58, 0), 0x01);
    assert_eq!(h.bytes(4), [0x00, 0xFF, 0x80, 0x00], "not powered up yet");
    // ACMD41 without HCS: an SDHC card stays idle.
    for _ in 0..20 {
        h.command(55, 0);
        assert_eq!(h.command(41, 0), 0x01);
    }
    h.command(55, 0);
    assert_eq!(h.command(41, 0x4000_0000), 0x00);
}

#[test]
fn idle_state_rejects_other_commands_and_cmd8_checks_crc() {
    let mut d = divmmc_with(SdCard::from_image(pattern_image(64)));
    let mut h = Host { d: &mut d, slot: 0 };
    h.select();
    assert_eq!(h.command(0, 0), 0x01);
    assert_eq!(h.command(17, 0), 0x05, "illegal command, idle");
    assert_eq!(h.command(9, 0), 0x05);
    assert_eq!(
        h.frame([0x48, 0, 0, 1, 0xAA, 0x00]),
        0x09,
        "CRC error, idle"
    );
    // An unknown command after initialisation.
    h.init();
    assert_eq!(h.command(5, 0), 0x04);
    // CRC is not checked by default, except for CMD8.
    assert_eq!(h.frame([0x40 | 13, 0, 0, 0, 0, 0xFF]), 0x00);
}

#[test]
fn cmd1_initialises_a_standard_card_only() {
    let mut d = divmmc_with(SdCard::with_kind(pattern_image(64), CardKind::Sdsc));
    let mut h = Host { d: &mut d, slot: 0 };
    h.select();
    h.command(0, 0);
    let mut n = 0;
    while h.command(1, 0) != 0 {
        n += 1;
        assert!(n < 10);
    }
    let mut d = divmmc_with(SdCard::with_kind(pattern_image(2048), CardKind::Sdhc));
    let mut h = Host { d: &mut d, slot: 0 };
    h.select();
    h.command(0, 0);
    assert_eq!(h.command(1, 0), 0x05);
}

/// Capacity from a CSD, as the specification defines it.
fn csd_capacity(csd: &[u8]) -> u64 {
    let bits = |high: u32, width: u32| -> u64 {
        let mut v = 0u64;
        for i in 0..width {
            let bit = high - i;
            let byte = csd[15 - (bit / 8) as usize];
            v = v << 1 | ((byte >> (bit % 8)) & 1) as u64;
        }
        v
    };
    match bits(127, 2) {
        0 => (bits(73, 12) + 1) << (bits(49, 3) + 2 + bits(83, 4)),
        1 => (bits(69, 22) + 1) * 512 * 1024,
        v => panic!("CSD structure {v}"),
    }
}

#[test]
fn csd_and_cid() {
    for (kind, sectors) in [
        (CardKind::Sdsc, 65536usize),
        (CardKind::Sdsc, 1000),
        (CardKind::Sdhc, 65536),
        (CardKind::Sdhc, 4096),
    ] {
        let card = SdCard::with_kind(vec![0; sectors * 512], kind);
        let reported = card.capacity();
        let mut d = divmmc_with(card);
        let mut h = Host { d: &mut d, slot: 0 };
        h.init();
        assert_eq!(h.command(9, 0), 0x00);
        let csd = h.data(16).unwrap();
        assert_eq!(csd[15], crc7(&csd[..15]) << 1 | 1, "CSD CRC7");
        let cap = csd_capacity(&csd);
        assert_eq!(cap, reported);
        assert!(
            cap <= sectors as u64 * 512 && cap * 100 >= sectors as u64 * 512 * 95,
            "{kind:?} {sectors}: {cap}"
        );
        assert_eq!(csd[0] >> 6, if kind == CardKind::Sdhc { 1 } else { 0 });
        assert_eq!(h.command(10, 0), 0x00);
        let cid = h.data(16).unwrap();
        assert_eq!(&cid[3..8], b"FERRT");
        assert_eq!(cid[15], crc7(&cid[..15]) << 1 | 1, "CID CRC7");
    }
}

#[test]
fn single_block_reads_sdsc_and_sdhc() {
    let img = pattern_image(256);
    for kind in [CardKind::Sdsc, CardKind::Sdhc] {
        let sdhc = kind == CardKind::Sdhc;
        let mut d = divmmc_with(SdCard::with_kind(img.clone(), kind));
        let mut h = Host { d: &mut d, slot: 0 };
        h.init();
        for lba in [0u64, 1, 77, 255] {
            let s = h.read_sector(lba, sdhc);
            assert_eq!(s, img[lba as usize * 512..][..512], "{kind:?} sector {lba}");
        }
        // Past the end: parameter error.
        let arg = if sdhc { 256 } else { 256 * 512 };
        assert_eq!(h.command(17, arg), 0x40);
        // The card still works.
        assert_eq!(h.read_sector(3, sdhc)[..4], [3, 0, 0, 0]);
    }
}

#[test]
fn sdsc_addresses_are_bytes_and_block_length_applies() {
    let img = pattern_image(64);
    let mut d = divmmc_with(SdCard::with_kind(img.clone(), CardKind::Sdsc));
    let mut h = Host { d: &mut d, slot: 0 };
    h.init();
    assert_eq!(h.command(16, 16), 0x00);
    assert_eq!(h.command(17, 512 * 5 + 32), 0x00);
    assert_eq!(h.data(16).unwrap(), img[512 * 5 + 32..][..16]);
    // Crossing a physical block: address error.
    assert_eq!(h.command(17, 512 * 5 + 500), 0x20);
    // Writes need 512.
    assert_eq!(h.command(24, 0), 0x40);
    assert_eq!(h.command(16, 0), 0x40);
    assert_eq!(h.command(16, 513), 0x40);
    assert_eq!(h.command(16, 512), 0x00);
    assert_eq!(h.command(24, 100), 0x20, "misaligned write");
}

#[test]
fn multiple_block_read_and_stop() {
    let img = pattern_image(64);
    for kind in [CardKind::Sdsc, CardKind::Sdhc] {
        let sdhc = kind == CardKind::Sdhc;
        let mut d = divmmc_with(SdCard::with_kind(img.clone(), kind));
        let mut h = Host { d: &mut d, slot: 0 };
        h.init();
        let first = 10u64;
        assert_eq!(
            h.command(
                18,
                if sdhc {
                    first as u32
                } else {
                    first as u32 * 512
                }
            ),
            0x00
        );
        for n in first..first + 5 {
            assert_eq!(
                h.data(512).unwrap(),
                img[n as usize * 512..][..512],
                "{kind:?} block {n}"
            );
        }
        // CMD12 in the middle of the next block: a stuff byte, then R1.
        h.bytes(100);
        assert_eq!(h.stop(), 0x00);
        // Back to normal.
        assert_eq!(h.command(13, 0), 0x00);
        assert_eq!(h.inp(), 0x00);
        assert_eq!(h.read_sector(0, sdhc)[..4], [0, 0, 0, 0]);
    }
}

#[test]
fn multiple_block_read_runs_into_the_end() {
    let img = pattern_image(16);
    let mut d = divmmc_with(SdCard::with_kind(img, CardKind::Sdhc));
    let mut h = Host { d: &mut d, slot: 0 };
    h.init();
    assert_eq!(h.command(18, 14), 0x00);
    assert!(h.data(512).is_ok());
    assert!(h.data(512).is_ok());
    // Error token: out of range.
    assert_eq!(h.data(512), Err(0x08));
    assert_eq!(h.stop(), 0x00);
    // CMD13 reports it once.
    assert_eq!(h.command(13, 0), 0x00);
    assert_eq!(h.inp(), 0x80);
    assert_eq!(h.command(13, 0), 0x00);
    assert_eq!(h.inp(), 0x00);
}

#[test]
fn single_block_write() {
    for kind in [CardKind::Sdsc, CardKind::Sdhc] {
        let sdhc = kind == CardKind::Sdhc;
        let mut d = divmmc_with(SdCard::with_kind(pattern_image(64), kind));
        let mut h = Host { d: &mut d, slot: 0 };
        h.init();
        let data: Vec<u8> = (0..512).map(|i| (i * 3 + 1) as u8).collect();
        let lba = 9;
        let arg = if sdhc { lba } else { lba * 512 };
        assert_eq!(h.command(24, arg), 0x00);
        h.out(0xFF);
        h.out(0xFE);
        for &b in &data {
            h.out(b);
        }
        let crc = crc16(&data);
        h.out((crc >> 8) as u8);
        h.out(crc as u8);
        // The data response comes in the byte after the CRC, then busy.
        assert_eq!(h.inp(), 0xFF, "received during the second CRC byte");
        assert_eq!(h.inp() & 0x1F, 0x05);
        assert_eq!(h.wait_busy(), BUSY_BYTES as usize - 1);
        assert_eq!(h.read_sector(lba as u64, sdhc), data);
        let card = h.d.card(0).unwrap();
        assert!(card.modified());
        assert_eq!(card.dirty_blocks().collect::<Vec<_>>(), [lba as u64]);
        assert_eq!(&card.image()[lba as usize * 512..][..512], &data[..]);
    }
}

#[test]
fn multiple_block_write_with_stop_token() {
    let mut d = divmmc_with(SdCard::with_kind(pattern_image(64), CardKind::Sdhc));
    let mut h = Host { d: &mut d, slot: 0 };
    h.init();
    assert_eq!(h.command(25, 20), 0x00);
    for n in 0..3u8 {
        h.out(0xFF);
        h.out(0xFC);
        for _ in 0..512 {
            h.out(0xA0 + n);
        }
        h.out(0x12);
        h.out(0x34);
        assert_eq!(h.response() & 0x1F, 0x05);
        h.wait_busy();
    }
    h.out(0xFD);
    assert_eq!(h.wait_busy(), BUSY_BYTES as usize - 1);
    // ACMD22: blocks written.
    assert_eq!(h.command(55, 0), 0x00);
    assert_eq!(h.command(22, 0), 0x00);
    assert_eq!(h.data(4).unwrap(), [0, 0, 0, 3]);
    for n in 0..3u64 {
        assert!(
            h.read_sector(20 + n, true)
                .iter()
                .all(|&b| b == 0xA0 + n as u8)
        );
    }
    assert_eq!(h.read_sector(23, true)[..4], [23, 0, 0, 0]);
    let dirty: Vec<u64> = h.d.card(0).unwrap().dirty_blocks().collect();
    assert_eq!(dirty, [20, 21, 22]);
}

#[test]
fn crc_checking_with_cmd59() {
    let mut d = divmmc_with(SdCard::with_kind(pattern_image(64), CardKind::Sdhc));
    let mut h = Host { d: &mut d, slot: 0 };
    h.init();
    assert_eq!(h.command(59, 1), 0x00);
    assert_eq!(
        h.frame([0x40 | 13, 0, 0, 0, 0, 0xFF]),
        0x08,
        "command CRC now checked"
    );
    h.inp();
    assert_eq!(h.command(24, 1), 0x00);
    h.out(0xFE);
    for _ in 0..512 {
        h.out(0x55);
    }
    h.out(0);
    h.out(0);
    assert_eq!(h.response() & 0x1F, 0x0B, "data CRC error");
    h.wait_busy();
    assert!(!h.d.card(0).unwrap().modified());
    // With the right CRC it is written.
    let data = [0x55u8; 512];
    assert_eq!(h.write_sector(1, true, &data), 0x05);
    assert_eq!(h.read_sector(1, true), data);
}

#[test]
fn write_protected_card() {
    let mut card = SdCard::with_kind(pattern_image(64), CardKind::Sdhc);
    card.set_write_protected(true);
    let mut d = divmmc_with(card);
    let mut h = Host { d: &mut d, slot: 0 };
    h.init();
    assert_eq!(h.write_sector(2, true, &[0u8; 512]), 0x0D);
    assert!(!h.d.card(0).unwrap().modified());
    assert_eq!(h.command(13, 0), 0x00);
    assert_eq!(h.inp(), 0x20, "WP violation");
}

#[test]
fn erase() {
    let mut d = divmmc_with(SdCard::with_kind(pattern_image(64), CardKind::Sdsc));
    let mut h = Host { d: &mut d, slot: 0 };
    h.init();
    assert_eq!(h.command(32, 4 * 512), 0x00);
    assert_eq!(h.command(33, 6 * 512), 0x00);
    assert_eq!(h.command(38, 0), 0x00);
    h.wait_busy();
    for n in 4..=6 {
        assert!(h.read_sector(n, false).iter().all(|&b| b == 0));
    }
    assert_eq!(h.read_sector(7, false)[0], 7);
}

#[test]
fn scr_status_and_switch() {
    let mut d = divmmc_with(SdCard::with_kind(pattern_image(64), CardKind::Sdhc));
    let mut h = Host { d: &mut d, slot: 0 };
    h.init();
    h.command(55, 0);
    assert_eq!(h.command(51, 0), 0x00);
    let scr = h.data(8).unwrap();
    assert_eq!(scr[0] & 0x0F, 2, "SD spec 2.00");
    h.command(55, 0);
    assert_eq!(h.command(13, 0), 0x00);
    assert_eq!(h.inp(), 0x00);
    assert_eq!(h.data(64).unwrap().len(), 64);
    // CMD6 query of high speed: not supported.
    assert_eq!(h.command(6, 0x00FF_FFF1), 0x00);
    let s = h.data(64).unwrap();
    assert_eq!(s[16] & 0x0F, 0x0F);
}

#[test]
fn deselect_keeps_the_app_command_flag() {
    // esxDOS deselects the card between CMD55 and ACMD41.
    let mut d = divmmc_with(SdCard::from_image(pattern_image(64)));
    let mut h = Host { d: &mut d, slot: 0 };
    h.select();
    h.command(0, 0);
    h.command(8, 0x1AA);
    h.bytes(4);
    loop {
        h.command(55, 0);
        h.deselect();
        h.inp();
        h.select();
        if h.command(41, 0x4000_0000) == 0 {
            break;
        }
    }
    assert!(h.d.card(0).unwrap().ready());
}

#[test]
fn deselect_abandons_a_read() {
    let mut d = divmmc_with(SdCard::with_kind(pattern_image(64), CardKind::Sdhc));
    let mut h = Host { d: &mut d, slot: 0 };
    h.init();
    assert_eq!(h.command(18, 0), 0x00);
    h.bytes(300);
    h.deselect();
    h.inp(); // the byte of the last transfer while selected
    assert_eq!(h.inp(), 0xFF, "deselected card does not drive MISO");
    h.select();
    assert_eq!(h.read_sector(5, true)[..4], [5, 0, 0, 0]);
}

#[test]
fn two_cards() {
    let mut d = DivMmc::new(vec![], 128);
    d.insert_card(0, SdCard::with_kind(pattern_image(64), CardKind::Sdhc));
    let mut img1 = pattern_image(64);
    img1[0] = 0xC1;
    d.insert_card(1, SdCard::with_kind(img1, CardKind::Sdhc));
    {
        let mut h = Host { d: &mut d, slot: 1 };
        h.init();
        assert_eq!(h.read_sector(0, true)[0], 0xC1);
    }
    assert!(!d.card(0).unwrap().ready(), "card 0 saw nothing");
    {
        let mut h = Host { d: &mut d, slot: 0 };
        h.init();
        assert_eq!(h.read_sector(0, true)[0], 0);
    }
    let card = d.eject_card(1).unwrap();
    assert_eq!(card.image()[0], 0xC1);
    assert!(d.card(1).is_none());
    let mut h = Host { d: &mut d, slot: 1 };
    h.select();
    assert_eq!(h.command(0, 0), 0xFF, "empty slot");
}

#[test]
fn power_on_reset_needs_reinitialisation() {
    let mut d = divmmc_with(SdCard::with_kind(pattern_image(64), CardKind::Sdhc));
    Host { d: &mut d, slot: 0 }.init();
    d.reset(false);
    assert!(
        d.card(0).unwrap().ready(),
        "a Spectrum reset does not power-cycle the card"
    );
    d.reset(true);
    assert!(!d.card(0).unwrap().ready());
    let mut h = Host { d: &mut d, slot: 0 };
    h.select();
    assert_eq!(h.command(17, 0), 0xFF, "back in SD mode");
    h.init();
}

#[test]
fn image_of_any_size() {
    // 1000.5 sectors: the last partial sector reads as zero padding and
    // writes there are dropped.
    let mut img = pattern_image(1001);
    img.truncate(1000 * 512 + 256);
    let mut d = divmmc_with(SdCard::with_kind(img.clone(), CardKind::Sdsc));
    let mut h = Host { d: &mut d, slot: 0 };
    h.init();
    let s = h.read_sector(1000, false);
    assert_eq!(s[..256], img[1000 * 512..]);
    assert!(s[256..].iter().all(|&b| b == 0));
    assert_eq!(h.write_sector(1000, false, &[0x77; 512]), 0x05);
    assert_eq!(h.d.card(0).unwrap().image().len(), img.len());
    assert!(
        h.d.card(0).unwrap().image()[1000 * 512..]
            .iter()
            .all(|&b| b == 0x77)
    );
    assert_eq!(h.command(17, 1001 * 512), 0x40);
}

fn fat_round_trip(fat: Fat, sectors: u64, kind: CardKind) {
    let big: Vec<u8> = (0..70_000u32).map(|i| (i * 31 + i / 256) as u8).collect();
    let files = vec![
        ("HELLO.TXT".to_string(), b"Hello from Ferrite\r\n".to_vec()),
        (
            "SYS/CONFIG/ESXDOS.CFG".to_string(),
            b"AutoBoot=0\n".to_vec(),
        ),
        ("BIN/LS".to_string(), vec![0xC9; 1189]),
        ("GAMES/BIG.TAP".to_string(), big.clone()),
        ("EMPTY.DAT".to_string(), vec![]),
    ];
    let img = format(sectors, fat, &files);
    let sdhc = kind == CardKind::Sdhc;
    let mut d = divmmc_with(SdCard::with_kind(img, kind));
    let mut h = Host { d: &mut d, slot: 0 };
    h.init();
    let mut reads = 0;
    let mut fs = FatReader::open(|lba| {
        reads += 1;
        h.read_sector(lba, sdhc)
    });
    assert_eq!(fs.fat, fat);
    let mut root = fs.list("");
    root.sort();
    assert_eq!(root, ["BIN", "EMPTY.DAT", "GAMES", "HELLO.TXT", "SYS"]);
    assert_eq!(fs.list("SYS"), ["CONFIG"]);
    for (path, data) in &files {
        assert_eq!(fs.read_file(path).as_ref(), Some(data), "{fat:?} {path}");
    }
    assert_eq!(fs.read_file("GAMES/BIG.TAP").unwrap(), big);
    assert!(fs.find("NOPE.TXT").is_none());
    assert!(reads > 100);
}

#[test]
fn fat16_image_through_spi_sdsc() {
    fat_round_trip(Fat::Fat16, 65536, CardKind::Sdsc);
}

#[test]
fn fat16_image_through_spi_sdhc() {
    fat_round_trip(Fat::Fat16, 65536, CardKind::Sdhc);
}

#[test]
fn fat32_image_through_spi() {
    fat_round_trip(Fat::Fat32, 80_000, CardKind::Sdhc);
    fat_round_trip(Fat::Fat32, 80_000, CardKind::Sdsc);
}

#[test]
fn card_image_with_empty_directory() {
    let img = zx_divmmc::fat::card_image(&[("TMP/".into(), vec![]), ("long file name.tap".into(), vec![1, 2, 3])], 32).unwrap();
    // The root directory of the FAT16 partition holds TMP (a directory)
    // and LONG_F~1.TAP; find them by scanning for their 8.3 entries.
    let find = |name: &[u8; 11]| img.windows(11).position(|w| w == name);
    let tmp = find(b"TMP        ").expect("TMP entry");
    assert_eq!(img[tmp + 11] & 0x10, 0x10, "TMP is a directory");
    assert!(find(b"LONG_F~1TAP").is_some());
}
