//! Paging and automap rules.

use super::*;

/// A firmware image whose every byte tells where it is: 0xE0 | addr >> 8
/// at even addresses, the low byte at odd ones. Bank n of RAM is filled
/// with 0x80 | n so a read shows which bank answered.
fn divmmc(ram_kb: usize) -> DivMmc {
    let fw: Vec<u8> = (0..PAGE_SIZE)
        .map(|a| {
            if a & 1 == 0 {
                0xE0 | (a >> 8) as u8
            } else {
                a as u8
            }
        })
        .collect();
    let mut d = DivMmc::new(fw, ram_kb);
    for (n, bank) in d.ram_mut().chunks_mut(PAGE_SIZE).enumerate() {
        bank.fill(0x80 | n as u8);
    }
    d
}

fn eeprom_byte(addr: u16) -> u8 {
    if addr & 1 == 0 {
        0xE0 | (addr >> 8) as u8
    } else {
        addr as u8
    }
}

#[test]
fn power_on_state() {
    let d = divmmc(128);
    assert!(!d.mapped());
    assert!(!d.automap());
    assert_eq!(d.control(), 0);
    assert_eq!(d.ram_kb(), 128);
    assert_eq!(d.page_id(0), 0);
    assert_eq!(d.page_id(1), 1);
    assert_eq!(d.eeprom()[0x1234], eeprom_byte(0x1234));
}

#[test]
fn short_firmware_is_padded_with_ff() {
    let d = DivMmc::new(vec![0x12, 0x34], 128);
    assert_eq!(&d.eeprom()[..3], &[0x12, 0x34, 0xFF]);
    assert_eq!(d.eeprom()[PAGE_SIZE - 1], 0xFF);
}

#[test]
#[should_panic]
fn bad_ram_size_panics() {
    DivMmc::new(vec![], 100);
}

#[test]
fn delayed_entry_points() {
    for &entry in &ENTRY_POINTS {
        let mut d = divmmc(128);
        // The opcode at the entry point comes from the Spectrum's ROM ...
        assert_eq!(d.m1(entry), None, "{entry:#06x}");
        // ... and DivMMC memory is there from the next memory cycle on:
        // the operand reads of that instruction and the next fetch.
        assert!(d.mapped(), "{entry:#06x}");
        assert_eq!(d.read(entry + 1), eeprom_byte(entry + 1));
        assert_eq!(d.m1(entry + 1), Some(eeprom_byte(entry + 1)));
        assert!(d.mapped());
    }
}

#[test]
fn other_addresses_do_not_map() {
    let mut d = divmmc(128);
    for pc in 0..0x4000u16 {
        if ENTRY_POINTS.contains(&pc) || INSTANT_AREA.contains(&pc) {
            continue;
        }
        assert_eq!(d.m1(pc), None, "{pc:#06x}");
        assert!(!d.mapped(), "{pc:#06x}");
    }
    // Above 0x4000 nothing ever happens, not even at the entry points'
    // mirrors.
    for pc in [0x4000u16, 0x8000, 0xC000, 0xC038, 0xFD00, 0x5FF8] {
        assert_eq!(d.m1(pc), None);
        assert!(!d.mapped());
    }
}

#[test]
fn entry_point_when_already_mapped_reads_divmmc() {
    // The nested-NMI trick: the second fetch at 0x0066 executes the
    // firmware's byte, not the ROM's.
    let mut d = divmmc(128);
    assert_eq!(d.m1(0x0066), None);
    assert_eq!(d.m1(0x0066), Some(eeprom_byte(0x0066)));
    assert_eq!(d.m1(0x0038), Some(eeprom_byte(0x0038)));
    assert!(d.mapped());
}

#[test]
fn instant_area_maps_for_the_fetch_itself() {
    for pc in [0x3D00u16, 0x3D2F, 0x3DFF] {
        let mut d = divmmc(128);
        // 0x3Dxx lies in the RAM half: the fetch reads the selected bank (0).
        assert_eq!(d.m1(pc), Some(0x80), "{pc:#06x}");
        assert!(d.mapped());
        assert_eq!(d.m1(pc + 1), Some(0x80));
    }
    let mut d = divmmc(128);
    assert_eq!(d.m1(0x3CFF), None);
    assert_eq!(d.m1(0x3E00), None);
    assert!(!d.mapped());
}

#[test]
fn off_area_unmaps_after_the_fetch() {
    for pc in OFF_AREA {
        let mut d = divmmc(128);
        d.m1(0x0000);
        assert!(d.mapped());
        // The opcode in the off-area is still DivMMC's ...
        assert_eq!(d.m1(pc), Some(eeprom_byte(pc)), "{pc:#06x}");
        // ... its operands and everything after are the Spectrum's.
        assert!(!d.mapped(), "{pc:#06x}");
        assert_eq!(d.m1(pc.wrapping_add(1).min(0x1FFF)), None);
    }
    let mut d = divmmc(128);
    d.m1(0x0000);
    assert_eq!(d.m1(0x1FF7), Some(eeprom_byte(0x1FF7)));
    assert!(d.mapped());
    // Unmapped: the off-area is an ordinary ROM fetch.
    let mut d = divmmc(128);
    assert_eq!(d.m1(0x1FFB), None);
    assert!(!d.mapped());
}

#[test]
fn esxdos_style_interrupt_detour() {
    // esxDOS 0x0038 handler: PUSH AF from the ROM, then its own code, then
    // a RET at 0x1FFA in the off-area back to 0x0039 of the ROM.
    let mut d = divmmc(128);
    assert_eq!(d.m1(0x0038), None);
    assert_eq!(d.m1(0x0039), Some(eeprom_byte(0x0039)));
    assert_eq!(d.m1(0x1FFA), Some(eeprom_byte(0x1FFA)));
    assert!(!d.mapped());
    assert_eq!(d.m1(0x0039), None);
}

#[test]
fn conmem_maps_eeprom_and_bank() {
    let mut d = divmmc(128);
    assert!(d.port_write(0x00E3, CONMEM | 5));
    assert!(d.mapped());
    assert_eq!(d.read(0x0100), eeprom_byte(0x0100));
    assert_eq!(d.read(0x2000), 0x85);
    assert_eq!(d.page_id(1), 6);
    // Fetches come from DivMMC too.
    assert_eq!(d.m1(0x1234), Some(eeprom_byte(0x1234)));
    // The bank is writable, the EEPROM is not (jumper in normal position).
    d.write(0x2345, 0x11);
    d.write(0x0345, 0x22);
    assert_eq!(d.read(0x2345), 0x11);
    assert_eq!(d.ram()[5 * PAGE_SIZE + 0x345], 0x11);
    assert_eq!(d.read(0x0345), eeprom_byte(0x0345));
    assert!(!d.eeprom_modified());
    // Clearing CONMEM unmaps (the automap latch is not set).
    d.port_write(0xE3, 5);
    assert!(!d.mapped());
}

#[test]
fn eeprom_write_enable_jumper() {
    let mut d = divmmc(128);
    d.set_eeprom_writable(true);
    // Automap is off: the Spectrum boots its own ROM.
    assert_eq!(d.m1(0x0000), None);
    assert!(!d.mapped());
    assert_eq!(d.m1(0x0001), None);
    // CONMEM still maps, and the EEPROM can now be written.
    d.port_write(0xE3, CONMEM);
    assert!(d.mapped());
    assert!(d.page_writable(0));
    d.write(0x0010, 0x5A);
    assert_eq!(d.eeprom()[0x10], 0x5A);
    assert!(d.eeprom_modified());
    d.clear_eeprom_modified();
    assert!(!d.eeprom_modified());
}

#[test]
fn latch_follows_fetches_even_when_automap_is_disabled() {
    // The programming model: with the jumper open the latch is still set by
    // the power-on fetch at 0x0000 and becomes visible when MAPRAM is set,
    // unless the off-area was fetched first.
    let mut d = divmmc(128);
    d.set_eeprom_writable(true);
    d.m1(0x0000);
    assert!(d.automap());
    assert!(!d.mapped());
    d.port_write(0xE3, MAPRAM);
    assert!(d.mapped());
    assert_eq!(d.read(0x0000), 0x83);

    let mut d = divmmc(128);
    d.set_eeprom_writable(true);
    d.m1(0x0000);
    d.m1(0x1FFB); // CALL 1FFBh (a RET in the 48K ROM)
    d.port_write(0xE3, MAPRAM);
    assert!(!d.mapped());
}

#[test]
fn mapram_rules() {
    let mut d = divmmc(128);
    d.port_write(0xE3, MAPRAM | 2);
    assert!(!d.mapped());
    d.m1(0x0000);
    assert!(d.mapped());
    // Bank 3 replaces the EEPROM, read-only.
    assert_eq!(d.read(0x0000), 0x83);
    assert_eq!(d.page_id(0), 4);
    d.write(0x0000, 0x00);
    assert_eq!(d.read(0x0000), 0x83);
    // Bank 2 at 0x2000 is writable ...
    d.write(0x2000, 0x01);
    assert_eq!(d.read(0x2000), 0x01);
    // ... bank 3 there is not.
    d.port_write(0xE3, MAPRAM | 3);
    assert!(!d.page_writable(1));
    d.write(0x2001, 0x01);
    assert_eq!(d.read(0x2001), 0x83);
    // MAPRAM cannot be cleared.
    d.port_write(0xE3, 0);
    assert_eq!(d.control(), MAPRAM);
    // CONMEM overrides MAPRAM: EEPROM at 0x0000, bank 3 writable at 0x2000.
    d.port_write(0xE3, CONMEM | 3);
    assert_eq!(d.control(), CONMEM | MAPRAM | 3);
    assert_eq!(d.read(0x0000), eeprom_byte(0));
    assert!(d.page_writable(1));
    d.write(0x2002, 0x77);
    assert_eq!(d.ram()[3 * PAGE_SIZE + 2], 0x77);
    assert!(!d.page_writable(0));
}

#[test]
fn mapram_with_jumper_open_still_automaps() {
    let mut d = divmmc(128);
    d.set_eeprom_writable(true);
    d.port_write(0xE3, MAPRAM);
    d.m1(0x0038);
    assert!(d.mapped());
    assert_eq!(d.read(0x0100), 0x83);
}

#[test]
fn bank_switching_and_mirroring() {
    for (kb, banks) in [(32usize, 4usize), (64, 8), (128, 16), (256, 32), (512, 64)] {
        let mut d = divmmc(kb);
        for value in 0..=0x3Fu8 {
            d.port_write(0xE3, CONMEM | value);
            let bank = value as usize % banks;
            assert_eq!(d.bank(), bank);
            assert_eq!(
                d.read(0x2000),
                0x80 | bank as u8,
                "{kb} KB bank value {value}"
            );
            assert_eq!(d.page(1)[0x1FFF], 0x80 | bank as u8);
            assert_eq!(d.page_id(1), 1 + bank as u16);
        }
    }
}

#[test]
fn reset_versus_power_on() {
    let mut d = divmmc(128);
    d.port_write(0xE3, CONMEM | MAPRAM | 7);
    d.m1(0x0000);
    d.reset(false);
    // MAPRAM survives a reset; CONMEM, the bank and the latch do not.
    assert_eq!(d.control(), MAPRAM);
    assert!(!d.automap());
    assert!(!d.mapped());
    assert_eq!(d.ram()[0], 0x80, "RAM survives a reset");
    // The fetch at 0x0000 after reset maps bank 3 (MAPRAM).
    d.m1(0x0000);
    assert_eq!(d.read(0x0000), 0x83);
    d.reset(true);
    assert_eq!(d.control(), 0);
    assert!(!d.mapped());
    assert!(d.ram().iter().all(|&b| b == 0), "power-on clears RAM");
    assert_eq!(d.eeprom()[1], eeprom_byte(1), "the EEPROM is kept");
}

#[test]
fn generation_changes_with_the_mapping_only() {
    let mut d = divmmc(128);
    let g0 = d.map_generation();
    d.m1(0x1234);
    d.m1(0x0001);
    assert_eq!(d.map_generation(), g0);
    d.m1(0x0000);
    let g1 = d.map_generation();
    assert_ne!(g1, g0);
    d.m1(0x0008); // already mapped: no change
    assert_eq!(d.map_generation(), g1);
    d.port_write(0xE3, 1);
    let g2 = d.map_generation();
    assert_ne!(g2, g1);
    d.port_write(0xE3, 1);
    assert_eq!(d.map_generation(), g2);
    d.port_write(0xE7, 0xFE);
    d.port_write(0xEB, 0xFF);
    assert_eq!(d.map_generation(), g2);
    d.m1(0x1FF8);
    assert_ne!(d.map_generation(), g2);
}

#[test]
fn pages_match_reads_and_writes() {
    let mut d = divmmc(128);
    d.port_write(0xE3, CONMEM | 9);
    assert_eq!(d.page(0), d.eeprom());
    assert!(d.page_mut(0).is_none());
    d.page_mut(1).unwrap()[0x10] = 0x42;
    assert_eq!(d.read(0x2010), 0x42);
    assert_eq!(d.ram()[9 * PAGE_SIZE + 0x10], 0x42);
}

#[test]
fn basic_rom_only_rule() {
    let mut d = divmmc(128);
    d.set_automap_rule(AutomapRule::BasicRomOnly);
    d.set_host_slot0(HostSlot0::OtherRom);
    for pc in [0x0008u16, 0x0038, 0x04C6, 0x0562, 0x3D00, 0x3D2F, 0x0066] {
        assert_eq!(d.m1(pc), None);
        assert!(!d.mapped(), "{pc:#06x} must not trap in another ROM");
    }
    // 0x0000 and the off-area work whatever the ROM.
    d.m1(0x0000);
    assert!(d.mapped());
    d.m1(0x1FFB);
    assert!(!d.mapped());
    d.set_host_slot0(HostSlot0::BasicRom);
    for pc in [0x0008u16, 0x0038, 0x04C6, 0x0562] {
        d.m1(pc);
        assert!(d.mapped(), "{pc:#06x}");
        d.m1(0x1FF8);
    }
    assert_eq!(d.m1(0x3D13), Some(0x80));
    d.m1(0x1FF8);
    // 0x0066 only after the button.
    d.m1(0x0066);
    assert!(!d.mapped());
    assert!(d.nmi());
    assert!(!d.nmi(), "a second press while one is pending is ignored");
    d.m1(0x0066);
    assert!(d.mapped());
    assert!(!d.nmi(), "ignored while mapped");
    d.m1(0x1FF8);
    // The press was used up by the trap.
    d.m1(0x0066);
    assert!(!d.mapped());
}

#[test]
fn original_rule_ignores_the_rom_page() {
    let mut d = divmmc(128);
    d.set_host_slot0(HostSlot0::OtherRom);
    for pc in [0x0008u16, 0x0038, 0x0066, 0x04C6, 0x0562] {
        d.m1(pc);
        assert!(d.mapped(), "{pc:#06x}");
        d.m1(0x1FF8);
    }
    assert!(d.m1(0x3D00).is_some());
    assert!(d.nmi());
    assert!(d.nmi());
}

#[test]
fn host_ram_in_slot0_hides_divmmc() {
    let mut d = divmmc(128);
    d.set_host_slot0(HostSlot0::Ram);
    d.port_write(0xE3, CONMEM);
    assert!(!d.mapped());
    assert_eq!(d.m1(0x0100), None);
    d.port_write(0xE3, 0);
    d.m1(0x0000);
    assert!(d.automap(), "the latch still follows the fetches");
    assert!(!d.mapped());
    let g = d.map_generation();
    d.set_host_slot0(HostSlot0::BasicRom);
    assert!(d.mapped());
    assert_ne!(d.map_generation(), g);
}

#[test]
fn trap_pcs_follow_the_state() {
    let mut d = divmmc(128);
    let pcs = d.trap_pcs();
    assert_eq!(pcs.len(), 6 + 256);
    for pc in ENTRY_POINTS.iter().copied().chain(INSTANT_AREA) {
        assert!(pcs.contains(&pc));
    }
    d.m1(0x0000);
    assert_eq!(d.trap_pcs(), OFF_AREA.collect::<Vec<_>>());
    d.m1(0x1FFF);
    d.set_automap_rule(AutomapRule::BasicRomOnly);
    d.set_host_slot0(HostSlot0::OtherRom);
    assert_eq!(d.trap_pcs(), vec![0x0000]);
    let g = d.map_generation();
    d.nmi();
    assert_ne!(d.map_generation(), g, "the trap set changed");
    assert_eq!(d.trap_pcs(), vec![0x0000, 0x0066]);
}

#[test]
fn port_decoding() {
    let mut d = divmmc(128);
    for port in [0x00E3u16, 0xFFE3, 0x12E7, 0x00EB, 0xABEB] {
        assert!(d.port_write(port, 0xFF), "{port:#06x}");
    }
    for port in [0x00FEu16, 0x7FFD, 0x1FFD, 0xFFFD, 0x001F, 0x00E2, 0xE300] {
        assert!(!d.port_write(port, 0), "{port:#06x}");
        assert_eq!(d.port_read(port), None, "{port:#06x}");
    }
    // Control and card select are write-only.
    assert_eq!(d.port_read(0x00E3), None);
    assert_eq!(d.port_read(0x00E7), None);
    // No card: MISO is pulled up.
    assert_eq!(d.port_read(0x00EB), Some(0xFF));
    assert_eq!(d.port_read(0x00EB), Some(0xFF));
}

#[test]
fn state_round_trip() {
    let mut d = divmmc(128);
    d.port_write(0xE3, MAPRAM | 6);
    d.m1(0x0038);
    d.ram_mut()[12345] = 0x99;
    d.insert_card(0, SdCard::from_image(vec![0; 1 << 20]));
    d.port_write(0xE7, 0xFE);
    for b in [0x40u8, 0, 0, 0, 0, 0x95] {
        d.port_write(0xEB, b);
    }
    let saved = d.save_state();
    let mut e = divmmc(128);
    e.insert_card(0, SdCard::from_image(vec![0; 1 << 20]));
    e.load_state(&saved).unwrap();
    assert_eq!(e.save_state(), saved);
    assert!(e.mapped());
    assert_eq!(e.read(0x0000), 0x83);
    assert_eq!(e.ram()[12345], 0x99);
    // The CMD0 response is still to come.
    assert_eq!(e.port_read(0xEB), Some(0xFF));
    assert_eq!(e.port_read(0xEB), Some(0xFF));
    assert_eq!(e.port_read(0xEB), Some(0x01));

    assert_eq!(
        divmmc(512).load_state(&saved),
        Err(StateError::RamSize {
            state_kb: 128,
            ours_kb: 512
        })
    );
    assert_eq!(e.load_state(&saved[..100]), Err(StateError::Corrupt));
    assert_eq!(e.load_state(b"nope"), Err(StateError::Format));
}
