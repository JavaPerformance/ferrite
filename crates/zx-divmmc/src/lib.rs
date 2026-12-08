//! DivMMC: the ZX Spectrum's SD card interface, as used with the esxDOS
//! firmware.
//!
//! The interface has an 8 KB EEPROM (the firmware, supplied by the user),
//! 32-512 KB of RAM in 8 KB banks, a control register at port 0xE3 and an
//! SPI port to two SD card slots (0xE7 chip select, 0xEB data). Its memory
//! replaces the Spectrum's 0x0000-0x3FFF either when forced (CONMEM) or
//! automatically, when the CPU fetches an instruction from one of the ROM
//! entry points. See README.md for the exact rules and the integration
//! contract; in short, a machine:
//!
//! * calls [`DivMmc::m1`] at every opcode fetch below 0x4000 and uses the
//!   byte it returns, if any, instead of its own memory;
//! * routes other reads and writes of 0x0000-0x3FFF to [`DivMmc::read`] /
//!   [`DivMmc::write`] while [`DivMmc::mapped`] is true;
//! * offers every I/O read / write to [`DivMmc::port_read`] /
//!   [`DivMmc::port_write`] first;
//! * on the NMI button calls [`DivMmc::nmi`] and, if it returns true,
//!   latches the CPU's NMI;
//! * tells it what its own slot 0 holds ([`DivMmc::set_host_slot0`]).
//!
//! DivMMC memory is never contended and the SPI transfer completes within
//! the I/O cycle, so the interface adds no wait states.

#![forbid(unsafe_code)]

pub mod fat;

mod crc;
mod sd;
mod state;
#[cfg(test)]
mod tests;

pub use crc::{crc7, crc16};
pub use sd::{BLOCK, BUSY_BYTES, BUSY_RELEASE, CardKind, INIT_POLLS, SDSC_MAX, SdCard};
pub use state::StateError;

use std::ops::RangeInclusive;

/// Size of the EEPROM and of each RAM bank.
pub const PAGE_SIZE: usize = 0x2000;

/// Control register (write only): CONMEM, MAPRAM, bank.
pub const PORT_CONTROL: u8 = 0xE3;
/// Card select (write only): bit 0 card 0, bit 1 card 1, active low.
pub const PORT_CARD_SELECT: u8 = 0xE7;
/// SPI data (read / write).
pub const PORT_SPI: u8 = 0xEB;

/// Port 0xE3 bit 7: map EEPROM and the selected bank now.
pub const CONMEM: u8 = 0x80;
/// Port 0xE3 bit 6: RAM bank 3 replaces the EEPROM, read-only. Once set it
/// stays set until power-off.
pub const MAPRAM: u8 = 0x40;
/// Port 0xE3 bits 0-5: the RAM bank at 0x2000-0x3FFF.
pub const BANK_MASK: u8 = 0x3F;

/// Entry points that map DivMMC memory after the opcode fetch.
pub const ENTRY_POINTS: [u16; 6] = [0x0000, 0x0008, 0x0038, 0x0066, 0x04C6, 0x0562];
/// Fetches here map DivMMC memory before the opcode is read (the TR-DOS
/// entry points).
pub const INSTANT_AREA: RangeInclusive<u16> = 0x3D00..=0x3DFF;
/// Fetches here unmap DivMMC memory after the opcode fetch.
pub const OFF_AREA: RangeInclusive<u16> = 0x1FF8..=0x1FFF;

/// Which fetches trap. See README.md.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AutomapRule {
    /// The original DivMMC / DivIDE logic, which only sees the address bus
    /// and /M1: every entry point traps whatever ROM is paged in, and so
    /// does 0x0066 for any NMI. (On a 128K machine the 128 editor in ROM 0
    /// therefore runs into the 0x3Dxx traps, as on real hardware.)
    #[default]
    Original,
    /// As the ZX Spectrum Next (its default entry point registers) and
    /// ZX-Uno: 0x0000 and the off-area always; 0x0008, 0x0038, 0x04C6,
    /// 0x0562 and 0x3Dxx only while the 48K BASIC ROM is in slot 0; 0x0066
    /// only after the NMI button, and the button is ignored while DivMMC
    /// memory is mapped by an entry point or an NMI is already pending.
    BasicRomOnly,
}

/// What the machine itself has at 0x0000-0x3FFF.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostSlot0 {
    /// The 48K BASIC ROM: 16K/48K; 128K/+2 ROM 1; +2A/+3 ROM 3.
    #[default]
    BasicRom,
    /// Another ROM page (the 128 editor, +3DOS, a third-party ROM ...).
    OtherRom,
    /// RAM (+2A/+3 special paging). DivMMC only replaces ROM, so it is not
    /// mapped (CONMEM included) while this lasts; the automap latch still
    /// follows the fetches.
    Ram,
}

/// The DivMMC interface: memory, paging, the SPI port and two card slots.
#[derive(Clone)]
pub struct DivMmc {
    /// EEPROM (one page) followed by the RAM banks.
    mem: Vec<u8>,
    banks: usize,
    control: u8,
    /// The automap latch: set by the entry points, cleared by the off-area.
    automap: bool,
    /// NMI button pressed, 0x0066 not reached yet (BasicRomOnly).
    nmi_armed: bool,
    eeprom_writable: bool,
    eeprom_modified: bool,
    rule: AutomapRule,
    slot0: HostSlot0,
    card_select: u8,
    spi_latch: u8,
    cards: [Option<SdCard>; 2],
    // Derived from the above by `refresh`.
    active: bool,
    base: [usize; 2],
    writable: [bool; 2],
    key: u32,
    generation: u32,
}

impl std::fmt::Debug for DivMmc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DivMmc")
            .field("ram_kb", &(self.banks * 8))
            .field("control", &format_args!("{:#04x}", self.control))
            .field("automap", &self.automap)
            .field("mapped", &self.active)
            .field("rule", &self.rule)
            .field("slot0", &self.slot0)
            .field("eeprom_writable", &self.eeprom_writable)
            .field("card_select", &format_args!("{:#04x}", self.card_select))
            .field("cards", &self.cards)
            .finish()
    }
}

impl DivMmc {
    /// A DivMMC in the power-on state with `firmware` in its EEPROM and
    /// `ram_kb` KB of RAM (32, 64, 128, 256 or 512; 128 is the usual
    /// DivMMC, 512 some later boards). The firmware is the EEPROM image:
    /// only the first 8 KB are used and a shorter image is padded with
    /// 0xFF (erased EEPROM). No firmware is included with this crate.
    ///
    /// The EEPROM is write-protected (the jumper in its normal position)
    /// and the rule is [`AutomapRule::Original`].
    ///
    /// # Panics
    /// If `ram_kb` is not one of the sizes above.
    pub fn new(firmware: Vec<u8>, ram_kb: usize) -> DivMmc {
        assert!(
            matches!(ram_kb, 32 | 64 | 128 | 256 | 512),
            "DivMMC RAM must be 32, 64, 128, 256 or 512 KB, not {ram_kb}"
        );
        let banks = ram_kb / 8;
        let mut mem = vec![0u8; PAGE_SIZE * (1 + banks)];
        let n = firmware.len().min(PAGE_SIZE);
        mem[..n].copy_from_slice(&firmware[..n]);
        mem[n..PAGE_SIZE].fill(0xFF);
        let mut d = DivMmc {
            mem,
            banks,
            control: 0,
            automap: false,
            nmi_armed: false,
            eeprom_writable: false,
            eeprom_modified: false,
            rule: AutomapRule::Original,
            slot0: HostSlot0::BasicRom,
            card_select: 0xFF,
            spi_latch: 0xFF,
            cards: [None, None],
            active: false,
            base: [0; 2],
            writable: [false; 2],
            key: u32::MAX,
            generation: 0,
        };
        d.refresh();
        d
    }

    /// /RESET (`power_on` false: the reset button, MAPRAM is kept) or
    /// power-on (MAPRAM cleared, RAM cleared, cards power-cycled). Both
    /// clear CONMEM, the bank number, the automap latch and the card
    /// select (all cards deselected).
    pub fn reset(&mut self, power_on: bool) {
        self.control = if power_on { 0 } else { self.control & MAPRAM };
        self.automap = false;
        self.nmi_armed = false;
        self.spi_latch = 0xFF;
        if power_on {
            self.mem[PAGE_SIZE..].fill(0);
        }
        self.write_card_select(0xFF);
        if power_on {
            for card in self.cards.iter_mut().flatten() {
                card.power_cycle();
            }
        }
        self.refresh();
    }

    // ---- configuration -------------------------------------------------

    /// The EEPROM write-enable jumper. When set, the EEPROM can be written
    /// at 0x0000-0x1FFF under CONMEM, and the entry points do not map
    /// (unless MAPRAM is set), so the Spectrum boots its own ROM: this is
    /// how firmware is installed.
    pub fn set_eeprom_writable(&mut self, on: bool) {
        self.eeprom_writable = on;
        self.refresh();
    }

    pub fn eeprom_writable(&self) -> bool {
        self.eeprom_writable
    }

    pub fn set_automap_rule(&mut self, rule: AutomapRule) {
        self.rule = rule;
        self.refresh();
    }

    pub fn automap_rule(&self) -> AutomapRule {
        self.rule
    }

    /// Tell the interface what the machine has at 0x0000-0x3FFF. Call it
    /// whenever the machine's paging changes (and after loading a state);
    /// it is cheap when nothing changes.
    pub fn set_host_slot0(&mut self, slot0: HostSlot0) {
        if self.slot0 != slot0 {
            self.slot0 = slot0;
            self.refresh();
        }
    }

    pub fn host_slot0(&self) -> HostSlot0 {
        self.slot0
    }

    // ---- cards ---------------------------------------------------------

    /// Put a card in slot 0 or 1 (replacing and dropping any card there).
    /// The card is powered up from scratch.
    pub fn insert_card(&mut self, slot: usize, mut card: SdCard) {
        card.power_cycle();
        card.set_selected(self.card_select & (1 << slot) == 0);
        self.cards[slot] = Some(card);
    }

    pub fn eject_card(&mut self, slot: usize) -> Option<SdCard> {
        let mut card = self.cards[slot].take()?;
        card.set_selected(false);
        Some(card)
    }

    pub fn card(&self, slot: usize) -> Option<&SdCard> {
        self.cards[slot].as_ref()
    }

    pub fn card_mut(&mut self, slot: usize) -> Option<&mut SdCard> {
        self.cards[slot].as_mut()
    }

    // ---- the CPU side ----------------------------------------------------

    /// An M1 opcode fetch at `pc`. Call it for every opcode fetch below
    /// 0x4000 (it does nothing for higher addresses), *before* reading
    /// memory: prefixes and the opcode after a prefix, each HALT cycle and
    /// the NMI acknowledge cycle are opcode fetches; the maskable interrupt
    /// acknowledge and the operand reads (including `d` and the opcode of
    /// DD CB d op) are not.
    ///
    /// Returns the opcode when it comes from DivMMC memory, `None` when the
    /// machine must read its own memory. Afterwards [`DivMmc::mapped`] is
    /// the state for the following memory cycles: an entry point maps from
    /// the operand reads of its instruction onwards, the off-area unmaps
    /// likewise, and 0x3D00-0x3DFF has already mapped for this fetch.
    #[inline]
    pub fn m1(&mut self, pc: u16) -> Option<u8> {
        if pc >= 0x4000 {
            return None;
        }
        if pc & 0xFF00 == 0x3D00 && !self.automap && self.rom_traps() {
            self.set_automap(true);
        }
        let opcode = if self.active {
            Some(self.read(pc))
        } else {
            None
        };
        match pc {
            0x0000 => self.set_automap(true),
            0x0008 | 0x0038 | 0x04C6 | 0x0562 => {
                if self.rom_traps() {
                    self.set_automap(true);
                }
            }
            0x0066 => {
                if self.rule == AutomapRule::Original || self.nmi_armed {
                    self.set_automap(true);
                }
            }
            0x1FF8..=0x1FFF => self.set_automap(false),
            _ => {}
        }
        opcode
    }

    /// The NMI button. Returns true if the NMI reaches the CPU: the machine
    /// then latches it (`z80::Z80::nmi`), and the CPU's fetch at 0x0066
    /// maps the firmware's NMI handler. Always true with
    /// [`AutomapRule::Original`].
    pub fn nmi(&mut self) -> bool {
        match self.rule {
            AutomapRule::Original => true,
            AutomapRule::BasicRomOnly => {
                if self.automap || self.nmi_armed {
                    false
                } else {
                    self.nmi_armed = true;
                    self.refresh();
                    true
                }
            }
        }
    }

    /// True while 0x0000-0x3FFF is DivMMC memory (for every access other
    /// than an opcode fetch, which goes through [`DivMmc::m1`]).
    #[inline]
    pub fn mapped(&self) -> bool {
        self.active
    }

    /// The byte DivMMC memory has at `addr` (0x0000-0x3FFF; higher bits
    /// ignored) in the current layout. For the machine's reads while
    /// [`DivMmc::mapped`]; it also works when not mapped (a debugger's
    /// view).
    #[inline]
    pub fn read(&self, addr: u16) -> u8 {
        let half = (addr >> 13) as usize & 1;
        self.mem[self.base[half] + (addr as usize & (PAGE_SIZE - 1))]
    }

    /// Write `value` at `addr` (0x0000-0x3FFF) in DivMMC memory, if that
    /// half is writable in the current layout. Call it instead of the
    /// machine's own write while [`DivMmc::mapped`]; the Spectrum's own
    /// memory does not see the write.
    #[inline]
    pub fn write(&mut self, addr: u16, value: u8) {
        let half = (addr >> 13) as usize & 1;
        if self.writable[half] {
            self.mem[self.base[half] + (addr as usize & (PAGE_SIZE - 1))] = value;
            if half == 0 {
                self.eeprom_modified = true;
            }
        }
    }

    /// An I/O read. `Some` for port 0xEB (only the low byte of the port is
    /// decoded): the byte received during the previous SPI transfer; the
    /// read then starts a new transfer, sending 0xFF. `None` for every
    /// other port, 0xE3 and 0xE7 included (they are write-only): the
    /// machine supplies the value as usual.
    #[inline]
    pub fn port_read(&mut self, port: u16) -> Option<u8> {
        if port as u8 != PORT_SPI {
            return None;
        }
        let value = self.spi_latch;
        self.spi_latch = self.spi_exchange(0xFF);
        Some(value)
    }

    /// An I/O write. Returns true for the DivMMC's ports (0xE3, 0xE7, 0xEB;
    /// low byte decoded). No other Spectrum device decodes these addresses.
    #[inline]
    pub fn port_write(&mut self, port: u16, value: u8) -> bool {
        match port as u8 {
            PORT_CONTROL => {
                // MAPRAM can only be set.
                self.control = value | (self.control & MAPRAM);
                self.refresh();
            }
            PORT_CARD_SELECT => self.write_card_select(value),
            PORT_SPI => self.spi_latch = self.spi_exchange(value),
            _ => return false,
        }
        true
    }

    // ---- memory for fast engines, debuggers and snapshots ----------------

    /// The 8 KB of DivMMC memory at `half` 0 (0x0000-0x1FFF) or 1
    /// (0x2000-0x3FFF) in the current layout, whether mapped or not.
    pub fn page(&self, half: usize) -> &[u8] {
        let b = self.base[half];
        &self.mem[b..b + PAGE_SIZE]
    }

    /// The same page for writing, if it is writable in the current layout.
    /// Writing page 0 (the EEPROM) through this marks the EEPROM modified.
    pub fn page_mut(&mut self, half: usize) -> Option<&mut [u8]> {
        if !self.writable[half] {
            return None;
        }
        if half == 0 {
            self.eeprom_modified = true;
        }
        let b = self.base[half];
        Some(&mut self.mem[b..b + PAGE_SIZE])
    }

    pub fn page_writable(&self, half: usize) -> bool {
        self.writable[half]
    }

    /// Identity of the memory in `half`: 0 for the EEPROM, 1 + n for RAM
    /// bank n. Stable for the life of the interface.
    pub fn page_id(&self, half: usize) -> u16 {
        (self.base[half] / PAGE_SIZE) as u16
    }

    /// Changes whenever the mapping, the layout of the pages (CONMEM,
    /// MAPRAM, bank), their writability, the host slot 0 or the rule
    /// changes: compare it with the value seen last to know when to
    /// refresh cached pointers or [`DivMmc::trap_pcs`].
    #[inline]
    pub fn map_generation(&self) -> u32 {
        self.generation
    }

    /// The opcode fetch addresses at which [`DivMmc::m1`] would change the
    /// mapping in the current state. A machine running a fast engine
    /// (without per-fetch calls) can stop at these and execute the
    /// instruction there through the cycle-exact path instead. Valid until
    /// [`DivMmc::map_generation`] changes.
    pub fn trap_pcs(&self) -> Vec<u16> {
        if self.automap {
            return OFF_AREA.collect();
        }
        let mut pcs = vec![0x0000];
        if self.rom_traps() {
            pcs.extend_from_slice(&[0x0008, 0x0038, 0x04C6, 0x0562]);
            pcs.extend(INSTANT_AREA);
        }
        if self.rule == AutomapRule::Original || self.nmi_armed {
            pcs.push(0x0066);
        }
        pcs.sort_unstable();
        pcs
    }

    pub fn eeprom(&self) -> &[u8] {
        &self.mem[..PAGE_SIZE]
    }

    /// The EEPROM, e.g. to install firmware directly (marks it modified).
    pub fn eeprom_mut(&mut self) -> &mut [u8] {
        self.eeprom_modified = true;
        &mut self.mem[..PAGE_SIZE]
    }

    /// True once the EEPROM has been written (by the CPU under CONMEM with
    /// the jumper set, or through [`DivMmc::eeprom_mut`]): the frontend may
    /// want to save the firmware back.
    pub fn eeprom_modified(&self) -> bool {
        self.eeprom_modified
    }

    pub fn clear_eeprom_modified(&mut self) {
        self.eeprom_modified = false;
    }

    /// All RAM, bank 0 first.
    pub fn ram(&self) -> &[u8] {
        &self.mem[PAGE_SIZE..]
    }

    pub fn ram_mut(&mut self) -> &mut [u8] {
        &mut self.mem[PAGE_SIZE..]
    }

    pub fn ram_kb(&self) -> usize {
        self.banks * 8
    }

    /// The last value written to port 0xE3 (with MAPRAM kept set).
    pub fn control(&self) -> u8 {
        self.control
    }

    /// The automap latch (true: an entry point was reached and the
    /// off-area not yet). Mapped is this or CONMEM, subject to the jumper,
    /// MAPRAM and the host slot 0.
    pub fn automap(&self) -> bool {
        self.automap
    }

    /// The RAM bank at 0x2000-0x3FFF.
    pub fn bank(&self) -> usize {
        (self.control & BANK_MASK) as usize & (self.banks - 1)
    }

    pub fn card_select(&self) -> u8 {
        self.card_select
    }

    // ---- internals -------------------------------------------------------

    fn rom_traps(&self) -> bool {
        self.rule == AutomapRule::Original || self.slot0 == HostSlot0::BasicRom
    }

    #[inline]
    fn set_automap(&mut self, on: bool) {
        if self.automap != on {
            self.automap = on;
            if on {
                self.nmi_armed = false;
            }
            self.refresh();
        }
    }

    fn write_card_select(&mut self, value: u8) {
        self.card_select = value;
        for (i, card) in self.cards.iter_mut().enumerate() {
            if let Some(card) = card {
                card.set_selected(value & (1 << i) == 0);
            }
        }
    }

    /// One byte on the SPI bus. Deselected cards (and empty slots) leave
    /// MISO pulled up; if both cards are selected their outputs are ANDed.
    fn spi_exchange(&mut self, mosi: u8) -> u8 {
        let mut miso = 0xFF;
        for card in self.cards.iter_mut().flatten() {
            miso &= card.exchange(mosi);
        }
        miso
    }

    /// Recompute the layout after any change of state or configuration.
    fn refresh(&mut self) {
        let conmem = self.control & CONMEM != 0;
        let mapram = self.control & MAPRAM != 0;
        let bank = self.bank();
        self.base[0] = if conmem || !mapram { 0 } else { PAGE_SIZE * 4 }; // EEPROM or bank 3
        self.writable[0] = conmem && self.eeprom_writable;
        self.base[1] = PAGE_SIZE * (1 + bank);
        self.writable[1] = conmem || !(mapram && bank == 3);
        self.active = self.slot0 != HostSlot0::Ram
            && (conmem || (self.automap && (mapram || !self.eeprom_writable)));
        let key = self.active as u32
            | (self.page_id(0) as u32) << 1
            | (self.writable[0] as u32) << 8
            | (self.writable[1] as u32) << 9
            | (bank as u32) << 10
            | (self.slot0 as u32) << 16
            | (self.rule as u32) << 18
            | (self.automap as u32) << 20
            | (self.nmi_armed as u32) << 21;
        if key != self.key {
            self.key = key;
            self.generation = self.generation.wrapping_add(1);
        }
    }
}
