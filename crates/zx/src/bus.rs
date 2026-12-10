//! Everything the CPU can see: memory paging, contention, the ULA ports,
//! the AY, joysticks, the mouse, ULAplus and the tape input.
//!
//! The bus owns the clock (`t`, T-states since the start of the frame); see
//! the `z80` crate for the contract.

use crate::timing::{ContentionKind, Timing};
use crate::video::{UlaPlus, Video};
use crate::{JoystickKind, Model};
use zx_sound::{Ay, AyChip, Blip};
use zx_fdc::Upd765;
use zx_tape::TapePlayer;

// Time travel: the write watch and the input registers (docs/studio/S4.md).
mod history;
pub(crate) use history::WriteWatch;
pub use history::{InputRegs, WriteHit, INPUT_REGS};

pub(crate) const PAGE: usize = 0x4000;
pub(crate) const ROM_PAGES: usize = 4;
pub(crate) const RAM_BANKS: usize = 8;
/// Index (in pages) of a read-only page of 0xFF (16K model's missing RAM).
const FF_PAGE: usize = ROM_PAGES + RAM_BANKS;
/// Where fast engines' writes to read-only slots go.
const SINK_PAGE: usize = FF_PAGE + 1;
/// The Beta 128's TR-DOS ROM, while one is attached.
const TRDOS_PAGE: usize = SINK_PAGE + 1;
/// The Interface 1's 8 KB ROM (mirrored), while one is attached.
const IF1_PAGE: usize = TRDOS_PAGE + 1;
const PAGES: usize = IF1_PAGE + 1;
/// Pages allocated up front; the TR-DOS and Interface 1 pages are added
/// when one of those is attached (`load_trdos_rom` / `load_if1_rom`).
const BASE_PAGES: usize = TRDOS_PAGE;
/// `slot_bank` value for slots that do not hold a RAM bank.
const NOT_RAM: u8 = 0xFF;

/// Beeper amplitudes (Blip full scale is 32767) for EAR output, MIC output
/// and the tape input heard through the speaker.
const AMP_EAR: f32 = 11_000.0;
const AMP_MIC: f32 = 1_400.0;
const AMP_TAPE: f32 = 2_000.0;

pub(crate) struct Bus {
    /// T-states since the start of the frame.
    pub t: u32,
    pub model: Model,
    pub timing: Timing,
    /// Wait states of a contended access starting at each T-state, up to
    /// the last contended one (zero after it: `delay_at`).
    delay: Vec<u8>,
    contend_io: bool,
    /// CPU speed multiplier: 1 = the real machine (cycle-exact). Above 1
    /// the CPU gets that many times the T-states per frame, without
    /// contention, and all times on the bus are CPU T-states (the picture
    /// and sound divide them by `turbo`; the tape plays in CPU time, so it
    /// loads `turbo` times faster).
    pub turbo: u32,

    /// ROM pages 0-3, RAM banks 0-7, the 0xFF page.
    pub mem: Vec<u8>,
    base: [usize; 4],
    writable: [bool; 4],
    contended: [bool; 4],
    slot_bank: [u8; 4],
    pub p7ffd: u8,
    pub p1ffd: u8,
    pub screen_bank: u8,

    // ULA
    pub border: u8,
    /// Last value written to port 0xFE (bit 3 MIC, bit 4 EAR).
    pub port_fe: u8,
    pub issue2: bool,
    pub video: Video,
    /// Timex SCLD screen mode register (port 0xFF): bits 0-2 mode, 3-5
    /// hi-res ink, 6 interrupt disable.
    pub scld: u8,
    pub ulaplus: UlaPlus,
    pub ulaplus_available: bool,

    // Input
    /// Pressed keys per half-row (bit set = pressed).
    pub keys: [u8; 8],
    /// Keys pressed by Sinclair / cursor joysticks, merged with `keys`.
    pub joy_keys: [u8; 8],
    /// Matrix contributions of Sinclair 1, Sinclair 2 and cursor joysticks.
    joy_parts: [[u8; 8]; 3],
    pub kempston: u8,
    /// Fuller box, active low.
    pub fuller: u8,
    pub mouse_enabled: bool,
    pub mouse_x: u8,
    pub mouse_y: u8,
    /// Kempston mouse buttons, active low: bit 0 right, bit 1 left, bit 2 middle.
    pub mouse_buttons: u8,

    // Sound
    pub ay: Ay,
    /// The second chip of a TurboSound.
    pub ay2: Option<Ay>,
    /// Which chip port 0xFFFD/0xBFFD talk to (0 or 1).
    pub ay_current: u8,
    pub ay_on_48k: bool,
    pub specdrum: bool,
    pub covox: bool,
    /// Current DAC level (Specdrum/Covox), as a Blip amplitude.
    dac_level: i32,
    pub left: Blip,
    pub right: Blip,
    beeper_level: i32,
    pub beeper_volume: f32,
    pub tape_sound: bool,

    // Tape
    pub tape: Option<TapePlayer>,
    /// Time up to which the tape has been advanced.
    pub tape_t: u32,
    /// Set on every read of the ULA port; the machine runs its loader
    /// detection after the instruction (it needs the CPU's B register).
    pub ear_read: Option<u32>,
    /// ULA port reads this frame.
    pub ear_reads: u32,
    /// Which inputs the program has read (see `Machine::input_probe`).
    pub input_probe: crate::InputProbe,

    /// DivMMC interface (esxDOS), when attached.
    pub divmmc: Option<zx_divmmc::DivMmc>,
    /// Beta 128 disk interface (TR-DOS), when attached.
    pub beta: Option<zx_beta::Beta128>,
    /// Interface 1 (Microdrives, RS232), and whether its ROM is paged in.
    pub if1: Option<zx_peripherals::Interface1>,
    pub if1_mapped: bool,
    pub printer: Option<zx_peripherals::ZxPrinter>,
    pub gun: Option<zx_peripherals::LightGun>,

    // +3 disk
    /// The µPD765 (the +3 only).
    pub fdc: Option<Upd765>,
    /// T-states before the start of this frame since power-on (the FDC's
    /// clock is absolute).
    pub frame_base: u64,

    /// Debugger watchpoints (checked only when any are set).
    pub watches: crate::debug::Watches,
    /// Time travel's write watch (None: off; see `Machine::set_write_watch`).
    pub(crate) write_watch: Option<Box<WriteWatch>>,
    /// Wait states inserted by memory/IO contention this frame.
    pub contention_t: u32,
    /// $7FFD writes that changed the displayed screen (bit 3), since
    /// power-on: picture flips (the performance view; always counted).
    pub flips: u32,
    /// Interrupts accepted since power-on.
    pub int_acks: u32,
    /// Performance recording: the frame's events (port writes, flips),
    /// while it is on.
    pub(crate) perf: Option<Box<crate::perf::PerfEvents>>,
    /// Machine-specific port writes seen (a tape's trial run,
    /// `machine_hint`), while it is on.
    pub(crate) port_use: Option<Box<crate::machine_hint::PortUse>>,
    /// The address of the instruction being executed (set by the
    /// interpreter loop for the port recorder, which tells the ROM's port
    /// accesses from the program's).
    pub(crate) insn_pc: u16,
    /// Access tracking for the debugger's memory map: per address, bit 0
    /// read, bit 1 written, bit 2 executed (opcode fetched).
    pub access: Option<Vec<u8>>,

    // RZX
    /// M1 cycles (R increments) since the start of the frame.
    pub m1: u32,
    /// Port values to return during RZX playback, and the read position.
    pub rzx_play: Option<(Vec<u8>, usize)>,
    /// Playback asked for more port values than the frame recorded.
    pub rzx_overrun: bool,
    /// Port values read this frame, while recording.
    pub rzx_rec: Option<Vec<u8>>,

    /// Something watches or intercepts memory cycles (DivMMC, Interface 1,
    /// Beta 128, watchpoints, access tracking): `fetch`/`read`/`write` take
    /// their full path. Kept up to date by `refresh_hooks`.
    hooks: bool,
    /// `contention_t` when performance recording last attributed wait
    /// states (the next memory access is blamed for those since).
    pub(crate) perf_mark: u32,
    /// The 48 BASIC ROM is at 0x0000 (`basic_rom_paged`), kept by
    /// `update_paging`.
    rom48_paged: bool,
}

impl Bus {
    pub fn new(model: Model, roms: &[&[u8]]) -> Bus {
        let timing = Timing::for_model(model);
        let mut mem = vec![0u8; BASE_PAGES * PAGE];
        for (i, rom) in roms.iter().enumerate() {
            mem[i * PAGE..i * PAGE + rom.len()].copy_from_slice(rom);
        }
        mem[FF_PAGE * PAGE..SINK_PAGE * PAGE].fill(0xFF);
        let mut bus = Bus {
            t: 0,
            model,
            delay: timing.contention_table(),
            contend_io: timing.contends_io(),
            turbo: 1,
            video: Video::new(&timing, model.framebuffer_width() / crate::SCREEN_WIDTH),
            scld: 0,
            timing,
            mem,
            base: [0; 4],
            writable: [false; 4],
            contended: [false; 4],
            slot_bank: [NOT_RAM; 4],
            p7ffd: 0,
            p1ffd: 0,
            screen_bank: 5,
            border: 7,
            port_fe: 0,
            issue2: false,
            ulaplus: UlaPlus::default(),
            ulaplus_available: false,
            keys: [0; 8],
            joy_keys: [0; 8],
            joy_parts: [[0; 8]; 3],
            kempston: 0,
            fuller: 0xFF,
            mouse_enabled: false,
            mouse_x: 0,
            mouse_y: 0,
            mouse_buttons: 0xFF,
            ay: Ay::new(AyChip::Ay8912),
            ay2: None,
            ay_current: 0,
            ay_on_48k: false,
            specdrum: false,
            covox: false,
            dac_level: 0,
            left: Blip::new(),
            right: Blip::new(),
            beeper_level: 0,
            beeper_volume: 0.8,
            tape_sound: true,
            tape: None,
            tape_t: 0,
            ear_read: None,
            ear_reads: 0,
            input_probe: crate::InputProbe::default(),
            fdc: (model == Model::SpectrumPlus3).then(Upd765::new),
            divmmc: None,
            beta: None,
            if1: None,
            if1_mapped: false,
            printer: None,
            gun: None,
            watches: Default::default(),
            write_watch: None,
            contention_t: 0,
            flips: 0,
            int_acks: 0,
            perf: None,
            port_use: None,
            insn_pc: 0,
            access: None,
            frame_base: 0,
            m1: 0,
            rzx_play: None,
            rzx_overrun: false,
            rzx_rec: None,
            hooks: false,
            perf_mark: 0,
            rom48_paged: false,
        };
        bus.ay.set_clock_divider(2);
        bus.update_paging();
        bus.refresh_hooks();
        bus
    }

    /// Recompute `hooks` after attaching or detaching a DivMMC, Interface 1
    /// or Beta 128, or changing watchpoints or access tracking.
    pub fn refresh_hooks(&mut self) {
        self.hooks = self.divmmc.is_some()
            || self.if1.is_some()
            || self.beta.is_some()
            || self.watches.any
            || self.write_watch.is_some()
            || self.access.is_some()
            || self.perf.is_some();
    }

    /// Allocate the TR-DOS and Interface 1 pages (0xFF until a ROM is
    /// loaded). Moves `mem`: a fast engine's memory map must be refreshed.
    fn add_peripheral_pages(&mut self) {
        if self.mem.len() < PAGES * PAGE {
            self.mem.resize(PAGES * PAGE, 0xFF);
        }
    }

    pub fn set_turbo(&mut self, turbo: u32) {
        self.turbo = turbo.max(1);
        self.contend_io = self.turbo == 1 && self.timing.contends_io();
        self.update_paging();
    }

    /// T-states of CPU time per frame.
    pub fn frame_cpu_len(&self) -> u32 {
        self.timing.frame_len * self.turbo
    }

    /// "Late" ULA timings: some 48K/128K boards' ULA runs one T-state later
    /// relative to the CPU (contention, the floating bus and the picture).
    /// Only Sinclair ULA machines have the variants: the +2A/+3 gate array
    /// has one timing and the Pentagon no contention, so it is ignored
    /// there (a saved configuration may still have it on).
    pub fn set_late_timings(&mut self, late: bool) {
        let mut timing = Timing::for_model(self.model);
        if late && timing.kind == ContentionKind::Ula {
            timing.first_pixel += 1;
            timing.contention_start += 1;
        }
        if timing.first_pixel != self.timing.first_pixel {
            self.delay = timing.contention_table();
            self.video = Video::new(&timing, self.model.framebuffer_width() / crate::SCREEN_WIDTH);
            self.timing = timing;
        }
    }

    /// Reset the hardware registers (paging, border, AY). `clear_ram` for a
    /// power cycle.
    pub fn reset(&mut self, clear_ram: bool) {
        if clear_ram {
            self.mem[ROM_PAGES * PAGE..FF_PAGE * PAGE].fill(0);
        }
        self.p7ffd = 0;
        self.p1ffd = 0;
        self.port_fe = 0;
        self.border = 7;
        self.ulaplus.enabled = false;
        self.ulaplus.register = 0;
        self.scld = 0;
        self.ay.reset();
        if let Some(ay2) = self.ay2.as_mut() {
            ay2.reset();
        }
        self.ay_current = 0;
        if let Some(f) = self.fdc.as_mut() {
            f.reset();
        }
        if let Some(d) = self.divmmc.as_mut() {
            d.reset(clear_ram);
        }
        if let Some(b) = self.beta.as_mut() {
            b.reset();
        }
        let now = self.frame_base + self.t as u64;
        if let Some(i) = self.if1.as_mut() {
            i.reset(now);
        }
        self.if1_mapped = false;
        if let Some(p) = self.printer.as_mut() {
            p.reset(now);
        }
        self.update_paging();
        self.refresh_hooks();
    }

    /// Put the Interface 1 ROM (8 KB, mirrored) into its page.
    pub fn load_if1_rom(&mut self, rom: &[u8]) {
        self.add_peripheral_pages();
        for half in 0..2 {
            let start = IF1_PAGE * PAGE + half * 0x2000;
            let n = rom.len().min(0x2000);
            self.mem[start..start + n].copy_from_slice(&rom[..n]);
        }
    }

    /// The light gun's view of the picture: pixels drawn so far.
    fn gun_bits(&mut self, port: Option<u16>, t: u32) -> Option<zx_peripherals::lightgun::PortBits> {
        self.gun.as_ref()?;
        self.catch_up_video(t);
        let tv = t / self.turbo;
        let video = &self.video;
        let pixel_at = |x: usize, y: usize| video.pixel(x, y);
        let gun = self.gun.as_ref()?;
        match port {
            Some(p) => gun.port_read(p, tv, &pixel_at),
            None => gun.ay_port_a(tv, &pixel_at),
        }
    }

    /// Put the TR-DOS ROM into its page (attaching a Beta 128).
    pub fn load_trdos_rom(&mut self, rom: &[u8]) {
        self.add_peripheral_pages();
        let n = rom.len().min(PAGE);
        self.mem[TRDOS_PAGE * PAGE..TRDOS_PAGE * PAGE + n].copy_from_slice(&rom[..n]);
    }

    /// The 48 BASIC ROM is selected (what the Beta 128 looks at; true even
    /// while TR-DOS itself is paged in).
    fn rom48_selected(&self) -> bool {
        self.rom_page() == self.basic_rom_page()
    }

    // ------------------------------------------------------------ memory map

    pub fn is_48k_class(&self) -> bool {
        self.model.is_48k_class()
    }

    pub fn paging_locked(&self) -> bool {
        !self.is_48k_class() && self.p7ffd & 0x20 != 0
    }

    pub fn rom_page(&self) -> usize {
        match self.model {
            Model::Spectrum16k | Model::Spectrum48k | Model::TimexTc2048 => 0,
            Model::SpectrumPlus2A | Model::SpectrumPlus3 => {
                (((self.p1ffd >> 1) & 2) | ((self.p7ffd >> 4) & 1)) as usize
            }
            _ => ((self.p7ffd >> 4) & 1) as usize,
        }
    }

    /// The ROM page that holds 48K BASIC (where the tape traps live).
    pub fn basic_rom_page(&self) -> usize {
        match self.model {
            Model::Spectrum16k | Model::Spectrum48k | Model::TimexTc2048 => 0,
            Model::SpectrumPlus2A | Model::SpectrumPlus3 => 3,
            _ => 1,
        }
    }

    /// True when 48K BASIC's ROM is at 0x0000-0x3FFF.
    #[inline]
    pub fn basic_rom_paged(&self) -> bool {
        self.rom48_paged
    }

    fn bank_contended(&self, bank: u8) -> bool {
        match self.timing.kind {
            ContentionKind::None => false,
            ContentionKind::GateArray => bank >= 4,
            ContentionKind::Ula => match self.model {
                Model::Spectrum16k | Model::Spectrum48k | Model::TimexTc2048 => bank == 5,
                _ => bank & 1 == 1,
            },
        }
    }

    pub fn update_paging(&mut self) {
        let ram = |bank: u8| (ROM_PAGES + bank as usize) * PAGE;
        let banks: [Option<u8>; 4] = match self.model {
            Model::Spectrum16k => [None, Some(5), None, None],
            Model::Spectrum48k | Model::TimexTc2048 => [None, Some(5), Some(2), Some(0)],
            Model::SpectrumPlus2A | Model::SpectrumPlus3 if self.p1ffd & 1 != 0 => {
                let cfg: [[u8; 4]; 4] = [[0, 1, 2, 3], [4, 5, 6, 7], [4, 5, 6, 3], [4, 7, 6, 3]];
                cfg[((self.p1ffd >> 1) & 3) as usize].map(Some)
            }
            _ => [None, Some(5), Some(2), Some(self.p7ffd & 7)],
        };
        for (slot, bank) in banks.into_iter().enumerate() {
            match bank {
                Some(b) => {
                    self.base[slot] = ram(b);
                    self.writable[slot] = true;
                    self.contended[slot] = self.turbo == 1 && self.bank_contended(b);
                    self.slot_bank[slot] = b;
                }
                None if slot == 0 => {
                    self.base[0] = self.rom_page() * PAGE;
                    self.writable[0] = false;
                    self.contended[0] = false;
                    self.slot_bank[0] = NOT_RAM;
                }
                None => {
                    self.base[slot] = FF_PAGE * PAGE;
                    self.writable[slot] = false;
                    self.contended[slot] = false;
                    self.slot_bank[slot] = NOT_RAM;
                }
            }
        }
        self.screen_bank = if !self.is_48k_class() && self.p7ffd & 8 != 0 { 7 } else { 5 };
        if self.beta.as_ref().is_some_and(|b| b.active()) && self.slot_bank[0] == NOT_RAM {
            self.base[0] = TRDOS_PAGE * PAGE;
            self.writable[0] = false;
            self.contended[0] = false;
        }
        if self.if1_mapped && self.slot_bank[0] == NOT_RAM {
            self.base[0] = IF1_PAGE * PAGE;
            self.writable[0] = false;
            self.contended[0] = false;
        }
        if self.divmmc.is_some() {
            let host = if self.slot_bank[0] != NOT_RAM {
                zx_divmmc::HostSlot0::Ram
            } else if self.base[0] == self.basic_rom_page() * PAGE {
                zx_divmmc::HostSlot0::BasicRom
            } else {
                zx_divmmc::HostSlot0::OtherRom
            };
            if let Some(d) = self.divmmc.as_mut() {
                d.set_host_slot0(host);
            }
        }
        self.rom48_paged = self.slot_bank[0] == NOT_RAM && self.base[0] == self.basic_rom_page() * PAGE;
    }

    /// Read memory as the CPU sees it, without timing or side effects.
    #[inline]
    pub fn peek(&self, addr: u16) -> u8 {
        if addr < 0x4000
            && let Some(d) = &self.divmmc
            && d.mapped()
        {
            return d.read(addr);
        }
        self.mem[self.base[(addr >> 14) as usize] + (addr as usize & 0x3FFF)]
    }

    /// Write memory as the CPU would, without timing (ROM is not written).
    pub fn poke(&mut self, addr: u16, value: u8) {
        if addr < 0x4000
            && let Some(d) = &mut self.divmmc
            && d.mapped()
        {
            d.write(addr, value);
            return;
        }
        if self.write_watch.is_some() {
            self.watch_write(addr, value, false);
        }
        let slot = (addr >> 14) as usize;
        if self.writable[slot] {
            let off = addr as usize & 0x3FFF;
            if self.slot_bank[slot] == self.screen_bank && off < self.screen_span() {
                self.catch_up_video(self.t);
            }
            self.mem[self.base[slot] + off] = value;
        }
    }

    /// A write to `addr` would land in the machine's RAM (not ROM, not
    /// the 16K's missing upper memory, not a peripheral's paged memory).
    pub fn is_ram(&self, addr: u16) -> bool {
        if addr < 0x4000 && self.divmmc.as_ref().is_some_and(|d| d.mapped()) {
            return false;
        }
        let slot = (addr >> 14) as usize;
        self.writable[slot] && self.slot_bank[slot] != NOT_RAM
    }

    pub fn bank(&self, bank: u8) -> &[u8] {
        let b = (ROM_PAGES + bank as usize) * PAGE;
        &self.mem[b..b + PAGE]
    }

    pub fn bank_mut(&mut self, bank: u8) -> &mut [u8] {
        let b = (ROM_PAGES + bank as usize) * PAGE;
        &mut self.mem[b..b + PAGE]
    }

    pub fn slot_bank(&self, slot: usize) -> Option<u8> {
        (self.slot_bank[slot] != NOT_RAM).then_some(self.slot_bank[slot])
    }

    fn screen(&self) -> &[u8] {
        let b = (ROM_PAGES + self.screen_bank as usize) * PAGE;
        &self.mem[b..b + 0x1B00]
    }

    // ------------------------------------------------------------ video

    /// At normal speed, draw columns fetched before `t` using the current
    /// display state. Call this before changing visible RAM, the displayed
    /// bank or the border so earlier columns retain their original pixels.
    #[inline]
    pub fn catch_up_video(&mut self, t: u32) {
        if self.turbo != 1 {
            // Faster than the beam: the frame is drawn when it ends.
            return;
        }
        let b = (ROM_PAGES + self.screen_bank as usize) * PAGE;
        let screen = &self.mem[b..b + PAGE];
        self.video.catch_up(t, screen, self.border, &self.ulaplus, self.scld);
    }

    pub fn end_frame_video(&mut self) {
        let b = (ROM_PAGES + self.screen_bank as usize) * PAGE;
        let screen = &self.mem[b..b + PAGE];
        self.video.end_frame(screen, self.border, &self.ulaplus, self.scld);
    }

    pub fn redraw_video(&mut self) {
        let b = (ROM_PAGES + self.screen_bank as usize) * PAGE;
        let screen = &self.mem[b..b + PAGE];
        self.video.redraw(screen, self.border, &self.ulaplus, self.scld);
    }

    /// Bytes of the screen bank the picture is drawn from.
    #[inline]
    fn screen_span(&self) -> usize {
        if self.model == Model::TimexTc2048 { 0x3B00 } else { 0x1B00 }
    }

    // ------------------------------------------------------------ contention

    /// Wait states for a contended access starting at T-state `t`.
    #[inline(always)]
    fn delay_at(&self, t: u32) -> u32 {
        self.delay.get(t as usize).map_or(0, |&d| d as u32)
    }

    #[inline(always)]
    fn contend(&mut self, slot: usize) {
        if self.contended[slot] {
            let d = self.delay_at(self.t);
            self.t += d;
            self.contention_t += d;
        }
    }

    /// Performance recording: the wait states of the access to `addr` just
    /// timed (in `slot`), by what it was and where. (Internal and I/O
    /// cycles move the mark past theirs, so only this access's are left.)
    #[inline(never)]
    fn perf_contended(&mut self, kind: crate::perf::AccessKind, addr: u16, slot: usize) {
        let d = self.contention_t.wrapping_sub(self.perf_mark);
        self.perf_mark = self.contention_t;
        if d > 0
            && self.contended[slot]
            && let Some(p) = self.perf.as_mut()
        {
            let bank = self.slot_bank[slot];
            p.contended(kind, if bank == NOT_RAM { 0xFF } else { bank }, addr, d);
        }
    }

    /// Performance recording: a write that changes the displayed screen at
    /// `off`, just timed. Did it race the beam ([`crate::PerfFrame::races`])?
    #[inline(never)]
    fn perf_screen_write(&mut self, off: u16) {
        let tm = &self.timing;
        let Some(rel) = self.t.checked_sub(tm.first_pixel) else { return };
        let (line, x) = (rel / tm.line_len, rel % tm.line_len);
        if line >= 192 {
            return;
        }
        let line = line as u16;
        // The paper lines the byte shows on.
        let (lo, hi) = if off < 0x1800 {
            let y = ((off >> 8) & 7) | ((off >> 2) & 0x38) | ((off >> 5) & 0xC0);
            (y, y)
        } else {
            let row = (off - 0x1800) / 32;
            (row * 8, row * 8 + 7)
        };
        // The beam is drawing one of them (its paper; past the last one's
        // paper, they are all drawn).
        if (lo..=hi).contains(&line)
            && (x < 128 || line < hi)
            && let Some(p) = self.perf.as_mut()
        {
            p.race(line as u8, self.t, off);
        }
    }

    #[inline(always)]
    fn contend_cycle(&mut self) {
        let d = self.delay_at(self.t);
        self.contention_t += d;
        self.t += d + 1;
    }

    fn io_contention(&mut self, port: u16) {
        let end = self.io_cycle_end(port, self.t);
        self.contention_t += end - self.t - 4;
        self.t = end;
        if self.hooks {
            self.perf_mark = self.contention_t;
        }
    }

    /// End time of a 4 T-state I/O cycle on `port` starting at `t`, with
    /// the ULA's contention pattern (C:1 C:3, N:1 C:3, C:1 C:1 C:1 C:1, N:4).
    pub fn io_cycle_end(&self, port: u16, mut t: u32) -> u32 {
        if !self.contend_io {
            return t + 4;
        }
        let d = |t: u32| self.delay_at(t);
        let high = self.contended[(port >> 14) as usize];
        if port & 1 != 0 {
            if high {
                for _ in 0..4 {
                    t += d(t) + 1;
                }
            } else {
                t += 4;
            }
        } else {
            if high {
                t += d(t) + 1;
            } else {
                t += 1;
            }
            t += d(t) + 3;
        }
        t
    }

    /// /INT as the CPU samples it now (`z80::Bus::int_line` without `&mut`).
    #[inline]
    pub fn int_asserted(&self) -> bool {
        self.t < self.timing.int_len && self.scld & 0x40 == 0
    }

    /// A halted CPU's NOP M1 cycles at `pc` until the clock reaches `end`, in
    /// one go: exactly what `fetch` does for each of them (contention, M1
    /// count), without the instruction loop around it. Returns the number of
    /// cycles. Only for a bus where no M1 observer is attached (DivMMC,
    /// Interface 1, Beta 128) and no watchpoint / access tracking is active.
    pub fn halt_until(&mut self, pc: u16, end: u32) -> u32 {
        let slot = (pc >> 14) as usize;
        let mut n = 0;
        if self.contended[slot] {
            while self.t < end {
                let d = self.delay_at(self.t);
                self.t += d + 4;
                self.contention_t += d;
                n += 1;
            }
        } else if self.t < end {
            n = (end - self.t).div_ceil(4);
            self.t += 4 * n;
        }
        self.m1 += n;
        n
    }

    /// Whether an access to `addr` would be contended, including no-MREQ
    /// cycles (false on the +2A/+3, where those never are).
    pub fn internal_contended(&self, addr: u16) -> bool {
        self.contend_io && self.contended[(addr >> 14) as usize]
    }

    /// EAR input level as the ULA port would read it now: the issue 2/3
    /// feedback of the output bits, which the tape signal flips (as Fuse
    /// has it). The tape's edges stay edges whatever the output bits: the
    /// ROM's LD-BYTES sets MIC (OUT $0F), which on an Issue 2 reads 1, and
    /// with the signal OR'ed in an Issue 2 could not load a tape.
    pub fn ear_level(&self) -> bool {
        let feedback = match self.model {
            Model::SpectrumPlus2A | Model::SpectrumPlus3 => false,
            _ if self.issue2 => self.port_fe & 0x18 != 0,
            _ => self.port_fe & 0x10 != 0,
        };
        self.tape_input() != feedback
    }

    // ------------------------------------------------------------ sound

    /// Time for audio events: those in the few T-states an instruction runs
    /// past the end of the frame are placed at its last T-state.
    #[inline]
    fn audio_t(&self, t: u32) -> u32 {
        (t / self.turbo).min(self.timing.frame_len - 1)
    }

    fn speaker_level(&self) -> i32 {
        let ear = if self.port_fe & 0x10 != 0 { AMP_EAR } else { 0.0 };
        let mic = if self.port_fe & 0x08 != 0 { AMP_MIC } else { 0.0 };
        let tape = if self.tape_sound && self.tape_input() { AMP_TAPE } else { 0.0 };
        ((ear + mic + tape) * self.beeper_volume) as i32
    }

    /// Restart sound output from silence (after a snapshot or state load):
    /// the Blips are emptied and the beeper level re-established at `t`.
    pub fn restart_audio(&mut self, t: u32) {
        self.left.clear();
        self.right.clear();
        self.beeper_level = 0;
        self.update_speaker(t);
    }

    pub fn update_speaker(&mut self, t: u32) {
        let level = self.speaker_level();
        if level != self.beeper_level {
            let at = self.audio_t(t);
            let delta = level - self.beeper_level;
            self.left.add_delta(at, delta);
            self.right.add_delta(at, delta);
            self.beeper_level = level;
        }
    }

    // ------------------------------------------------------------ tape

    fn tape_input(&self) -> bool {
        matches!(&self.tape, Some(p) if p.is_playing() && p.level())
    }

    /// Advance the tape to time `t`, putting each edge into the sound.
    pub fn catch_up_tape(&mut self, t: u32) {
        if t <= self.tape_t {
            return;
        }
        let Some(player) = self.tape.as_mut() else {
            self.tape_t = t;
            return;
        };
        if !player.is_playing() {
            self.tape_t = t;
            return;
        }
        let mut now = self.tape_t;
        while let Some(player) = self.tape.as_mut() {
            match player.next_edge() {
                Some(d) if now + d.max(1) <= t => {
                    let d = d.max(1);
                    player.advance(d);
                    now += d;
                    if self.tape_sound {
                        self.update_speaker(now);
                    }
                }
                _ => {
                    player.advance(t - now);
                    if self.tape_sound {
                        self.update_speaker(t);
                    }
                    break;
                }
            }
        }
        self.tape_t = t;
    }

    // ------------------------------------------------------------ ports

    /// Offsets in the current screen of display line `line`'s bitmap and
    /// attribute rows.
    fn screen_rows(line: usize) -> (usize, usize) {
        (((line & 0xC0) << 5) | ((line & 0x07) << 8) | ((line & 0x38) << 2), 0x1800 + (line >> 3) * 32)
    }

    /// The byte the ULA is fetching at `t`, or 0xFF when it is idle
    /// (border, retrace). Ramsoft's pattern: bitmap, attribute, next bitmap,
    /// next attribute, then four idle T-states.
    ///
    /// `t` is the I/O cycle's last T-state, after its contention. A port
    /// whose high byte is 0x40-0x7F (0x40FF) is contended on every T-state
    /// (C:1 x4), so that T-state can only fall on one of the two the ULA
    /// leaves free (`first_pixel` + 5 or + 6 in each 8): such a read sees the
    /// second attribute byte or 0xFF, never a bitmap byte, and which of the
    /// two depends on the reading loop's phase. This matches Fuse, Chris
    /// Smith's real-48K "ULA test 3 Modified" chart and Sidewize's
    /// documented use (port 0x40FF "returns attribute colours").
    fn floating_bus(&self, t: u32) -> u8 {
        let t = t / self.turbo;
        let tm = &self.timing;
        if t < tm.first_pixel {
            return 0xFF;
        }
        let rel = t - tm.first_pixel;
        let line = (rel / tm.line_len) as usize;
        let x = rel % tm.line_len;
        if line >= 192 || x >= 128 {
            return 0xFF;
        }
        let cell = ((x / 8) * 2) as usize;
        let screen = self.screen();
        let (bitmap, attr) = Self::screen_rows(line);
        match x % 8 {
            2 => screen[bitmap + cell],
            3 => screen[attr + cell],
            4 => screen[bitmap + cell + 1],
            5 => screen[attr + cell + 1],
            _ => 0xFF,
        }
    }

    /// The +2A/+3 gate array's floating bus at `t` (ports 0000xxxxxxxxxx01
    /// with paging unlocked): the last byte it fetched for the display, held
    /// between fetches and through the border and retrace, with bit 0 set
    /// (the Centronics BUSY line, no printer attached). The four fetches of
    /// each 8 T-states show at `first_pixel` + 5..8: 14367-14370, three
    /// T-states later than on the 128K (Mark Woodmass's table in Fuse bug
    /// #360; Hikaru's "+2A/+3 Floating Bus Test" on a real +2A).
    ///
    /// Not modelled: the CPU's own reads and writes of contended memory
    /// (banks 4-7, opcode fetches included) also replace the held byte.
    fn floating_bus_plus3(&self, t: u32) -> u8 {
        let t = t / self.turbo;
        let tm = &self.timing;
        let first = tm.first_pixel + 5;
        // Before the first fetch of the frame, the last one of the previous
        // frame (line 191, column 31) is still held.
        let (line, x) = match t.checked_sub(first) {
            Some(rel) if rel / tm.line_len < 192 => ((rel / tm.line_len) as usize, rel % tm.line_len),
            _ => (191, 128),
        };
        let screen = self.screen();
        let (bitmap, attr) = Self::screen_rows(line);
        let v = if x >= 128 {
            screen[attr + 31]
        } else {
            let cell = ((x / 8) * 2) as usize;
            match x % 8 {
                0 => screen[bitmap + cell],
                1 => screen[attr + cell],
                2 => screen[bitmap + cell + 1],
                _ => screen[attr + cell + 1],
            }
        };
        v | 1
    }

    fn read_port(&mut self, port: u16, t: u32) -> u8 {
        if let Some(u) = self.port_use.as_deref_mut() {
            u.read(port, self.insn_pc, self.rom48_paged);
        }
        if let Some(d) = &mut self.divmmc
            && let Some(v) = d.port_read(port)
        {
            return v;
        }
        let now = self.frame_base + t as u64;
        if let Some(b) = &mut self.beta
            && let Some(v) = b.port_read(port, now)
        {
            return v;
        }
        let mut value = 0xFF;
        let mut decoded = false;
        let now = self.frame_base + t as u64;
        if zx_peripherals::Interface1::decodes(port)
            && let Some(i) = self.if1.as_mut()
        {
            let r = i.read(port, now);
            self.t += r.wait;
            value &= r.value;
            decoded = true;
        }
        if let Some(p) = self.printer.as_mut()
            && p.decodes(port)
        {
            value &= p.read(now);
            decoded = true;
        }
        if let Some(bits) = self.gun_bits(Some(port), t) {
            value = bits.apply(value);
            decoded = true;
        }

        if port & 1 == 0 {
            decoded = true;
            self.catch_up_tape(t);
            self.ear_read = Some(t);
            self.ear_reads += 1;
            self.input_probe.rows |= !(port >> 8) as u8;
            self.input_probe.keyboard_reads = self.input_probe.keyboard_reads.saturating_add(1);
            let mut keys = 0x1F;
            for row in 0..8 {
                if port & (0x100 << row) == 0 {
                    keys &= !(self.keys[row] | self.joy_keys[row]);
                }
            }
            let ear_in = self.ear_level();
            value &= 0xA0 | keys | if ear_in { 0x40 } else { 0 };
        }

        let low = port as u8;
        if port & 0x00E0 == 0 {
            decoded = true;
            value &= self.kempston;
            self.input_probe.kempston = true;
        }
        if low == 0x7F {
            decoded = true;
            value &= self.fuller;
            self.input_probe.fuller = true;
        }
        if self.mouse_enabled && low == 0xDF {
            match port >> 8 {
                0xFA => {
                    decoded = true;
                    value &= self.mouse_buttons;
                }
                0xFB => {
                    decoded = true;
                    value &= self.mouse_x;
                }
                0xFF => {
                    decoded = true;
                    value &= self.mouse_y;
                }
                _ => {}
            }
        }
        if self.ulaplus_available && port == 0xFF3B {
            decoded = true;
            value &= match self.ulaplus.register & 0xC0 {
                0x00 => self.ulaplus.palette[(self.ulaplus.register & 0x3F) as usize],
                0x40 => self.ulaplus.enabled as u8,
                _ => 0xFF,
            };
        }

        match self.model {
            Model::Spectrum16k | Model::Spectrum48k | Model::TimexTc2048 => {
                if self.model == Model::TimexTc2048 && port & 0xFF == 0xFF {
                    // The SCLD's screen mode register reads back; no floating bus.
                    return value & self.scld;
                }
                if self.ay_on_48k && port & 0xC002 == 0xC000 {
                    decoded = true;
                    value &= self.ay_read_at(t);
                }
            }
            Model::SpectrumPlus2A | Model::SpectrumPlus3 => {
                if port & 0xC002 == 0xC000 {
                    decoded = true;
                    value &= self.ay_read_at(t);
                }
                let now = self.frame_base + t as u64;
                if let Some(fdc) = self.fdc.as_mut() {
                    if port & 0xF002 == 0x2000 {
                        decoded = true;
                        value &= fdc.read_status(now);
                    } else if port & 0xF002 == 0x3000 {
                        decoded = true;
                        value &= fdc.read_data(now);
                    }
                }
                if !decoded && port & 0xF003 == 0x0001 && !self.paging_locked() {
                    // The gate array's floating bus is only visible on these ports.
                    value &= self.floating_bus_plus3(t);
                }
                return value;
            }
            Model::Pentagon128 => {
                if port & 0xC002 == 0xC000 {
                    value &= self.ay_read_at(t);
                }
                return value;
            }
            Model::Spectrum128k | Model::SpectrumPlus2 => {
                if port & 0xC002 == 0xC000 {
                    decoded = true;
                    value &= self.ay_read_at(t);
                }
                if port & 0x8002 == 0 {
                    // Reading the paging port also writes the floating bus
                    // value into it (a known 128K/+2 quirk).
                    let v = self.floating_bus(t);
                    value &= v;
                    if !decoded {
                        self.write_7ffd(v, t);
                    }
                    return value;
                }
            }
        }
        if !decoded {
            value &= self.floating_bus(t);
        }
        value
    }

    fn write_7ffd(&mut self, value: u8, t: u32) {
        if self.paging_locked() {
            return;
        }
        if (value ^ self.p7ffd) & 0x08 != 0 {
            self.catch_up_video(t);
            self.flips = self.flips.wrapping_add(1);
            if let Some(p) = self.perf.as_deref_mut() {
                let a = (value >> 3) as u16 & 1;
                p.push(crate::perf::PerfEvent { t, kind: crate::perf::PerfKind::Flip, a, b: value as u16, sp: 0 });
            }
        } else if value != self.p7ffd
            && let Some(p) = self.perf.as_deref_mut()
        {
            p.push(crate::perf::PerfEvent { t, kind: crate::perf::PerfKind::Paging, a: 0, b: value as u16, sp: 0 });
        }
        self.p7ffd = value;
        self.update_paging();
    }

    fn write_port(&mut self, port: u16, value: u8, t: u32) {
        if let Some(u) = self.port_use.as_deref_mut() {
            u.write(port, value, self.insn_pc, self.rom48_paged);
        }
        if let Some(d) = &mut self.divmmc
            && d.port_write(port, value)
        {
            return;
        }
        let now = self.frame_base + t as u64;
        if let Some(b) = &mut self.beta
            && b.port_write(port, value, now)
        {
            return;
        }
        if zx_peripherals::Interface1::decodes(port)
            && let Some(i) = self.if1.as_mut()
        {
            let wait = i.write(port, value, now);
            self.t += wait;
        }
        if let Some(p) = self.printer.as_mut()
            && p.decodes(port)
        {
            p.write(value, now);
        }
        if port & 1 == 0 {
            if let Some(p) = self.perf.as_deref_mut() {
                use crate::perf::{PerfEvent, PerfKind};
                if value & 7 != self.border {
                    p.push(PerfEvent { t, kind: PerfKind::Border, a: (value & 7) as u16, b: 0, sp: 0 });
                }
                if (value ^ self.port_fe) & 0x18 != 0 {
                    p.push(PerfEvent { t, kind: PerfKind::Beeper, a: value as u16, b: 0, sp: 0 });
                }
            }
            if value & 7 != self.border {
                self.catch_up_video(t);
                self.border = value & 7;
            }
            if (value ^ self.port_fe) & 0x18 != 0 {
                self.catch_up_tape(t);
                self.port_fe = value;
                self.update_speaker(t);
            }
            self.port_fe = value;
        }

        match self.model {
            Model::Spectrum16k | Model::Spectrum48k => {}
            Model::TimexTc2048 => {
                if port & 0xFF == 0xFF && value != self.scld {
                    self.catch_up_video(t);
                    self.scld = value;
                }
            }
            Model::SpectrumPlus2A | Model::SpectrumPlus3 => {
                if port & 0xC002 == 0x4000 {
                    self.write_7ffd(value, t);
                } else if port & 0xF002 == 0x1000 && !self.paging_locked() {
                    let now = self.frame_base + t as u64;
                    if let Some(fdc) = self.fdc.as_mut()
                        && (value ^ self.p1ffd) & 0x08 != 0
                    {
                        fdc.set_motor(value & 0x08 != 0, now);
                    }
                    self.p1ffd = value;
                    self.update_paging();
                } else if port & 0xF002 == 0x3000 {
                    let now = self.frame_base + t as u64;
                    if let Some(fdc) = self.fdc.as_mut() {
                        fdc.write_data(value, now);
                    }
                }
            }
            _ => {
                if port & 0x8002 == 0 {
                    self.write_7ffd(value, t);
                }
            }
        }

        if self.model.has_ay() || self.ay_on_48k {
            if port & 0xC002 == 0xC000 {
                if self.ay2.is_some() && value >= 0xFE {
                    // TurboSound chip select.
                    self.ay_current = (value == 0xFE) as u8;
                } else {
                    self.current_ay().select(value);
                }
            } else if port & 0xC002 == 0x8000 {
                if let Some(p) = self.perf.as_deref_mut() {
                    let chip = if self.ay2.is_some() && self.ay_current == 1 { 16 } else { 0 };
                    let reg = match (&self.ay2, self.ay_current) {
                        (Some(ay2), 1) => ay2.selected(),
                        _ => self.ay.selected(),
                    };
                    p.push(crate::perf::PerfEvent {
                        t,
                        kind: crate::perf::PerfKind::Ay,
                        a: reg as u16 + chip,
                        b: value as u16,
                        sp: 0,
                    });
                }
                let at = self.audio_t(t);
                let (left, right) = (&mut self.left, &mut self.right);
                match (&mut self.ay2, self.ay_current) {
                    (Some(ay2), 1) => ay2.write(at, value, left, right),
                    _ => self.ay.write(at, value, left, right),
                }
            }
        }
        let low = port as u8;
        if (self.specdrum && low == 0xDF) || (self.covox && low == 0xFB && self.printer.is_none()) {
            let level = ((value as i32 - 128) * 60) as f32 * self.beeper_volume.max(0.05) / 0.8;
            let level = level as i32;
            if level != self.dac_level {
                let at = self.audio_t(t);
                self.left.add_delta(at, level - self.dac_level);
                self.right.add_delta(at, level - self.dac_level);
                self.dac_level = level;
            }
        }

        if self.ulaplus_available {
            if port == 0xBF3B {
                self.ulaplus.register = value;
            } else if port == 0xFF3B {
                self.catch_up_video(t);
                self.video.invalidate();
                match self.ulaplus.register & 0xC0 {
                    0x00 => self.ulaplus.palette[(self.ulaplus.register & 0x3F) as usize] = value,
                    0x40 => self.ulaplus.enabled = value & 1 != 0,
                    _ => {}
                }
            }
        }
    }

    fn current_ay(&mut self) -> &mut Ay {
        match (&mut self.ay2, self.ay_current) {
            (Some(ay2), 1) => ay2,
            _ => &mut self.ay,
        }
    }

    fn ay_read(&self) -> u8 {
        match (&self.ay2, self.ay_current) {
            (Some(ay2), 1) => ay2.read(),
            _ => self.ay.read(),
        }
    }

    /// AY read including the AUX socket (light gun on AY port A, R14).
    fn ay_read_at(&mut self, t: u32) -> u8 {
        let v = self.ay_read();
        if self.ay.selected() == 14
            && self.gun.is_some()
            && let Some(bits) = self.gun_bits(None, t)
        {
            return bits.apply(v);
        }
        v
    }

    /// Joystick state into the matrix / ports.
    pub fn set_joystick(&mut self, kind: JoystickKind, bits: u8) {
        use crate::{JOY_DOWN, JOY_FIRE, JOY_LEFT, JOY_RIGHT, JOY_UP};
        // (row, bit) for left, right, down, up, fire.
        let keys: [(usize, u8); 5] = match kind {
            JoystickKind::Kempston => {
                // Bit 5: a second fire button (some joysticks and games).
                self.kempston = bits & 0x3F;
                return;
            }
            JoystickKind::Fuller => {
                let mut v = 0xFF;
                if bits & JOY_UP != 0 {
                    v &= !0x01;
                }
                if bits & JOY_DOWN != 0 {
                    v &= !0x02;
                }
                if bits & JOY_LEFT != 0 {
                    v &= !0x04;
                }
                if bits & JOY_RIGHT != 0 {
                    v &= !0x08;
                }
                if bits & JOY_FIRE != 0 {
                    v &= !0x80;
                }
                self.fuller = v;
                return;
            }
            // Sinclair 1 (IF2 left port): keys 6,7,8,9,0 = half-row 4 bits 4,3,2,1,0.
            JoystickKind::Sinclair1 => [(4, 4), (4, 3), (4, 2), (4, 1), (4, 0)],
            // Sinclair 2 (IF2 right port): keys 1-5 = half-row 3 bits 0-4.
            JoystickKind::Sinclair2 => [(3, 0), (3, 1), (3, 2), (3, 3), (3, 4)],
            // Cursor: 5 left, 8 right, 6 down, 7 up, 0 fire.
            JoystickKind::Cursor => [(3, 4), (4, 2), (4, 4), (4, 3), (4, 0)],
        };
        // Recompute this interface's contribution from scratch.
        let slot = match kind {
            JoystickKind::Sinclair1 => 0,
            JoystickKind::Sinclair2 => 1,
            _ => 2,
        };
        self.joy_parts[slot] = [0; 8];
        let dirs = [JOY_LEFT, JOY_RIGHT, JOY_DOWN, JOY_UP, JOY_FIRE];
        for (i, &(row, bit)) in keys.iter().enumerate() {
            if bits & dirs[i] != 0 {
                self.joy_parts[slot][row] |= 1 << bit;
            }
        }
        for row in 0..8 {
            self.joy_keys[row] = self.joy_parts[0][row] | self.joy_parts[1][row] | self.joy_parts[2][row];
        }
    }

    // ------------------------------------------------------------ memory cycles

    /// The rest of an M1 cycle when `hooks` is set (after the M1 count): the
    /// DivMMC, Interface 1 and Beta 128 look at every opcode fetch, and
    /// watchpoints / access tracking at every access.
    #[inline(never)]
    fn fetch_hooked(&mut self, addr: u16, slot: usize) -> u8 {
        if addr < 0x4000
            && let Some(d) = &mut self.divmmc
            && let Some(op) = d.m1(addr)
        {
            // DivMMC memory: never contended.
            self.t += 4;
            return op;
        }
        if let Some(i) = self.if1.as_mut() {
            let from_if1 = i.m1(addr);
            let paged = i.paged();
            let byte = from_if1.then(|| i.rom_read(addr));
            if paged != self.if1_mapped {
                self.if1_mapped = paged;
                self.update_paging();
            }
            if let Some(op) = byte {
                self.t += 4;
                return op;
            }
        }
        if self.beta.is_some() {
            let rom48 = self.rom48_selected();
            if let Some(b) = self.beta.as_mut() {
                let was = b.active();
                if b.m1(addr, rom48) != was {
                    self.update_paging();
                }
            }
        }
        self.contend(slot);
        self.t += 4;
        if self.perf.is_some() {
            self.perf_contended(crate::perf::AccessKind::Fetch, addr, slot);
        }
        let v = self.mem[self.base[slot] + (addr as usize & 0x3FFF)];
        if self.watches.any {
            self.watches.mem(crate::WatchKind::Read, addr, v);
        }
        if let Some(a) = &mut self.access {
            a[addr as usize] |= 4;
        }
        v
    }

    /// The rest of a memory read when `hooks` is set (after its timing).
    #[inline(never)]
    fn read_hooked(&mut self, addr: u16, slot: usize) -> u8 {
        if self.perf.is_some() {
            self.perf_contended(crate::perf::AccessKind::Read, addr, slot);
        }
        if addr < 0x4000
            && let Some(d) = &self.divmmc
            && d.mapped()
        {
            return d.read(addr);
        }
        let v = self.mem[self.base[slot] + (addr as usize & 0x3FFF)];
        if self.watches.any {
            self.watches.mem(crate::WatchKind::Read, addr, v);
        }
        if let Some(a) = &mut self.access {
            a[addr as usize] |= 1;
        }
        v
    }

    /// The rest of a memory write when `hooks` is set (after its timing).
    #[inline(never)]
    fn write_hooked(&mut self, addr: u16, value: u8, slot: usize) {
        if self.perf.is_some() {
            self.perf_contended(crate::perf::AccessKind::Write, addr, slot);
            // Only a write that changes the byte can show part old, part
            // new; rewriting the same value (a buffer copy of an unchanged
            // background) races nothing.
            if self.writable[slot]
                && self.slot_bank[slot] == self.screen_bank
                && addr & 0x3FFF < 0x1B00
                && self.mem[self.base[slot] + (addr as usize & 0x3FFF)] != value
            {
                self.perf_screen_write(addr & 0x3FFF);
            }
        }
        if addr < 0x4000
            && let Some(d) = &mut self.divmmc
            && d.mapped()
        {
            d.write(addr, value);
            return;
        }
        if self.watches.any {
            self.watches.mem(crate::WatchKind::Write, addr, value);
        }
        if let Some(a) = &mut self.access {
            a[addr as usize] |= 2;
        }
        if self.write_watch.is_some() {
            self.watch_write(addr, value, true);
        }
        self.write_mem(addr, value, slot);
    }

    /// A CPU slot can map the displayed bank at a second address. Compare
    /// physical banks so writes through either address catch up the beam.
    #[inline(always)]
    fn write_mem(&mut self, addr: u16, value: u8, slot: usize) {
        if self.writable[slot] {
            let off = addr as usize & 0x3FFF;
            if self.slot_bank[slot] == self.screen_bank && off < self.screen_span() {
                self.catch_up_video(self.t);
            }
            self.mem[self.base[slot] + off] = value;
        }
    }
}

impl z80::Bus for Bus {
    #[inline(always)]
    fn fetch(&mut self, addr: u16, _ir: u16) -> u8 {
        let slot = (addr >> 14) as usize;
        self.m1 += 1;
        if self.hooks {
            return self.fetch_hooked(addr, slot);
        }
        self.contend(slot);
        self.t += 4;
        self.mem[self.base[slot] + (addr as usize & 0x3FFF)]
    }

    #[inline(always)]
    fn read(&mut self, addr: u16) -> u8 {
        let slot = (addr >> 14) as usize;
        self.contend(slot);
        self.t += 3;
        if self.hooks {
            return self.read_hooked(addr, slot);
        }
        self.mem[self.base[slot] + (addr as usize & 0x3FFF)]
    }

    #[inline(always)]
    fn write(&mut self, addr: u16, value: u8) {
        let slot = (addr >> 14) as usize;
        self.contend(slot);
        self.t += 3;
        if self.hooks {
            self.write_hooked(addr, value, slot);
            return;
        }
        self.write_mem(addr, value, slot);
    }

    #[inline(always)]
    fn internal(&mut self, addr: u16, n: u32) {
        if self.contend_io && self.contended[(addr >> 14) as usize] {
            for _ in 0..n {
                self.contend_cycle();
            }
            if self.hooks {
                self.perf_mark = self.contention_t;
            }
        } else {
            self.t += n;
        }
    }

    fn input(&mut self, port: u16) -> u8 {
        self.io_contention(port);
        let t = self.t - 1;
        let mut value = self.read_port(port, t);
        if let Some((values, pos)) = &mut self.rzx_play {
            match values.get(*pos) {
                Some(&v) => {
                    value = v;
                    *pos += 1;
                }
                None => self.rzx_overrun = true,
            }
        }
        if let Some(rec) = &mut self.rzx_rec {
            rec.push(value);
        }
        if self.watches.any {
            self.watches.port(crate::WatchKind::In, port, value);
        }
        value
    }

    fn output(&mut self, port: u16, value: u8) {
        self.io_contention(port);
        let t = self.t - 1;
        if self.watches.any {
            self.watches.port(crate::WatchKind::Out, port, value);
        }
        self.write_port(port, value, t);
    }

    fn int_ack(&mut self) -> u8 {
        self.m1 += 1;
        self.int_acks = self.int_acks.wrapping_add(1);
        self.t += 7;
        0xFF
    }

    #[inline(always)]
    fn int_line(&mut self) -> bool {
        self.t < self.timing.int_len && self.scld & 0x40 == 0
    }
}

/// The bus as seen by a fast engine (turbo / warp modes): no contention,
/// times in CPU T-states since the start of the frame.
impl z80::fast::FastBus for Bus {
    #[inline]
    fn read(&mut self, addr: u16) -> u8 {
        self.mem[self.base[(addr >> 14) as usize] + (addr as usize & 0x3FFF)]
    }

    #[inline]
    fn write(&mut self, addr: u16, value: u8) {
        let slot = (addr >> 14) as usize;
        if self.writable[slot] {
            self.mem[self.base[slot] + (addr as usize & 0x3FFF)] = value;
        }
    }

    fn memory_map(&mut self) -> z80::fast::MemoryMap {
        let p = self.mem.as_mut_ptr();
        let mut map = z80::fast::MemoryMap {
            read: [std::ptr::null(); 4],
            write: [std::ptr::null_mut(); 4],
            id: [0; 4],
        };
        for slot in 0..4 {
            let base = self.base[slot];
            map.read[slot] = p.wrapping_add(base) as *const u8;
            map.write[slot] = p.wrapping_add(if self.writable[slot] { base } else { SINK_PAGE * PAGE });
            map.id[slot] = (base / PAGE) as u16;
        }
        map
    }

    fn input(&mut self, port: u16, t: u64) -> u8 {
        self.t = t as u32;
        self.read_port(port, t as u32)
    }

    fn output(&mut self, port: u16, value: u8, t: u64) -> bool {
        self.t = t as u32;
        let before = self.base;
        let writable = self.writable;
        self.write_port(port, value, t as u32);
        before != self.base || writable != self.writable
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use z80::Bus as _;

    fn bus(model: Model) -> Bus {
        Bus::new(model, &crate::roms::for_model(model))
    }

    #[test]
    fn contention_48k() {
        let mut b = bus(Model::Spectrum48k);
        // 6,5,4,3,2,1,0,0 from 14335.
        for (start, delay) in [(14335u32, 6u32), (14336, 5), (14340, 1), (14341, 0), (14342, 0), (14343, 6)] {
            b.t = start;
            b.read(0x4000);
            assert_eq!(b.t, start + delay + 3, "read at {start}");
        }
        // Next line, and not past the paper.
        b.t = 14335 + 224;
        b.read(0x7FFF);
        assert_eq!(b.t, 14335 + 224 + 9);
        b.t = 14335 + 128;
        b.read(0x4000);
        assert_eq!(b.t, 14335 + 128 + 3);
        // Uncontended memory and ROM.
        b.t = 14335;
        b.read(0x8000);
        assert_eq!(b.t, 14338);
        b.t = 14335;
        b.fetch(0x0000, 0);
        assert_eq!(b.t, 14339);
        // Internal cycles are contended per T-state.
        b.t = 14335;
        b.internal(0x4000, 2); // 14335 +6 +1 = 14342, +0 +1 = 14343
        assert_eq!(b.t, 14343);
    }

    #[test]
    fn io_contention_48k() {
        let mut b = bus(Model::Spectrum48k);
        // Even port, uncontended high byte: N:1 C:3.
        b.t = 14335;
        b.output(0x00FE, 7);
        assert_eq!(b.t, 14335 + 1 + 5 + 3);
        // Even port, contended high byte: C:1 C:3.
        b.t = 14335;
        b.output(0x40FE, 7);
        assert_eq!(b.t, 14335 + 6 + 1 + 0 + 3);
        // Odd port, contended high byte: C:1 x4.
        b.t = 14335;
        b.input(0x40FF);
        // 14335 +6+1 = 14342, +0+1 = 14343, +6+1 = 14350, +0+1 = 14351
        assert_eq!(b.t, 14351);
        // Odd port, uncontended: N:4.
        b.t = 14335;
        b.input(0x00FF);
        assert_eq!(b.t, 14339);
    }

    #[test]
    fn gate_array_contention_plus3() {
        let mut b = bus(Model::SpectrumPlus3);
        // 1,0,7,6,5,4,3,2 from 14361.
        for (start, delay) in [(14361u32, 1u32), (14362, 0), (14363, 7), (14368, 2), (14369, 1)] {
            b.t = start;
            b.read(0x4000);
            assert_eq!(b.t, start + delay + 3, "read at {start}");
        }
        // No-MREQ and I/O cycles are not contended.
        b.t = 14363;
        b.internal(0x4000, 3);
        assert_eq!(b.t, 14366);
        b.t = 14363;
        b.output(0x40FE, 0);
        assert_eq!(b.t, 14367);
    }

    #[test]
    fn paging_128k() {
        let mut b = bus(Model::Spectrum128k);
        b.output(0x7FFD, 0x17); // bank 7, ROM 1
        assert_eq!(b.slot_bank(3), Some(7));
        assert_eq!(b.rom_page(), 1);
        assert!(b.basic_rom_paged());
        assert!(b.contended[3]);
        b.output(0x7FFD, 0x02);
        assert!(!b.contended[3]);
        b.output(0x7FFD, 0x28 | 0x03); // shadow screen, lock
        assert_eq!(b.screen_bank, 7);
        assert!(b.paging_locked());
        b.output(0x7FFD, 0x00);
        assert_eq!(b.slot_bank(3), Some(3), "locked");
        b.poke(0xC000, 0x55);
        assert_eq!(b.bank(3)[0], 0x55);
    }

    #[test]
    fn paging_plus3_special() {
        let mut b = bus(Model::SpectrumPlus3);
        b.output(0x1FFD, 0x04); // ROM high bit
        b.output(0x7FFD, 0x10);
        assert_eq!(b.rom_page(), 3);
        assert!(b.basic_rom_paged());
        b.output(0x1FFD, 0x07); // special mode 3: 4,7,6,3
        assert_eq!((0..4).map(|s| b.slot_bank(s)).collect::<Vec<_>>(), vec![Some(4), Some(7), Some(6), Some(3)]);
        b.poke(0x0000, 0xAA);
        assert_eq!(b.bank(4)[0], 0xAA);
    }

    #[test]
    fn memory_16k() {
        let mut b = bus(Model::Spectrum16k);
        b.poke(0x8000, 1);
        assert_eq!(b.peek(0x8000), 0xFF);
        b.poke(0x4000, 1);
        assert_eq!(b.peek(0x4000), 1);
    }

    #[test]
    fn floating_bus_48k() {
        let mut b = bus(Model::Spectrum48k);
        b.bank_mut(5)[0] = 0x11; // bitmap cell 0
        b.bank_mut(5)[1] = 0x22; // bitmap cell 1
        b.bank_mut(5)[0x1800] = 0x33; // attr cell 0
        b.bank_mut(5)[0x1801] = 0x44;
        let fp = 14336;
        assert_eq!(b.floating_bus(fp + 1), 0xFF);
        assert_eq!(b.floating_bus(fp + 2), 0x11);
        assert_eq!(b.floating_bus(fp + 3), 0x33);
        assert_eq!(b.floating_bus(fp + 4), 0x22);
        assert_eq!(b.floating_bus(fp + 5), 0x44);
        assert_eq!(b.floating_bus(fp + 6), 0xFF);
        assert_eq!(b.floating_bus(fp + 200), 0xFF);
        assert_eq!(b.floating_bus(100), 0xFF);
    }

    /// Bitmap byte 0x10 + column and attribute 0x80 + column on the first
    /// display line, in the screen bank shown at power-on.
    fn marked_screen(b: &mut Bus) {
        let screen = b.bank_mut(5);
        for c in 0..32 {
            screen[c] = 0x10 + c as u8;
            screen[0x1800 + c] = 0x80 + c as u8;
        }
    }

    /// (model, port, IN cycle start, value read, end of the I/O cycle) for
    /// the first display line. The read sees the bus on the cycle's last
    /// T-state, after its contention; 0x40FF is contended on every T-state.
    #[test]
    fn floating_bus_through_contended_and_uncontended_ports() {
        for (model, fp) in [(Model::Spectrum48k, 14336u32), (Model::Spectrum128k, 14362)] {
            let mut b = bus(model);
            marked_screen(&mut b);
            let cases = [
                // Uncontended: Ramsoft's table, read on the 4th T-state.
                (0x00FF, fp - 1, 0x10, fp + 3),
                (0x00FF, fp, 0x80, fp + 4),
                (0x00FF, fp + 1, 0x11, fp + 5),
                (0x00FF, fp + 2, 0x81, fp + 6),
                (0x00FF, fp + 3, 0xFF, fp + 7),
                // 0x40FF: the last T-state lands on fp+5 (second attribute)
                // or fp+6 (idle) of an 8 T-state group.
                (0x40FF, fp - 4, 0x81, fp + 6),  // N N N, then C held to fp+5
                (0x40FF, fp - 3, 0xFF, fp + 7),  // ends on fp+6
                (0x40FF, fp - 1, 0xFF, fp + 15), // 6 wait states, then 6 more
                (0x40FF, fp + 5, 0xFF, fp + 15),
                (0x40FF, fp + 6, 0x85, fp + 22), // the only phase that sees data
                (0x40FF, fp + 7, 0xFF, fp + 23),
            ];
            for (port, start, value, end) in cases {
                b.t = start;
                let v = b.input(port);
                assert_eq!((v, b.t), (value, end), "{model:?} IN {port:04X} at {start}");
            }
        }
    }

    /// Late timings move the ULA one T-state on the 16K/48K/TC2048 and
    /// 128K/+2; the +2A/+3 (one gate array timing) and the Pentagon (no
    /// contention) ignore the option, which an old configuration may
    /// still have on.
    #[test]
    fn late_timings_only_on_ula_machines() {
        for model in [
            Model::Spectrum16k,
            Model::Spectrum48k,
            Model::TimexTc2048,
            Model::Spectrum128k,
            Model::SpectrumPlus2,
            Model::SpectrumPlus2A,
            Model::SpectrumPlus3,
            Model::Pentagon128,
        ] {
            let base = Timing::for_model(model);
            let mut b = bus(model);
            b.set_late_timings(true);
            let moves = matches!(base.kind, ContentionKind::Ula);
            assert_eq!(moves, !matches!(model, Model::SpectrumPlus2A | Model::SpectrumPlus3 | Model::Pentagon128));
            let d = moves as u32;
            assert_eq!(b.timing.first_pixel, base.first_pixel + d, "{model:?}");
            assert_eq!(b.timing.contention_start, base.contention_start + d, "{model:?}");
            // Contention follows: on the +2A/+3 still 1,0,7,6,... from 14361.
            if base.kind != ContentionKind::None {
                b.t = base.contention_start;
                b.read(0x4000);
                let early_delay = if base.kind == ContentionKind::Ula { 6 } else { 1 };
                let late_delay = if base.kind == ContentionKind::Ula { 0 } else { 1 };
                assert_eq!(b.t, base.contention_start + 3 + if moves { late_delay } else { early_delay }, "{model:?}");
            }
            b.set_late_timings(false);
            assert_eq!(b.timing.first_pixel, base.first_pixel, "{model:?}");
        }
    }

    #[test]
    fn floating_bus_plus3() {
        for model in [Model::SpectrumPlus2A, Model::SpectrumPlus3] {
            let mut b = bus(model);
            marked_screen(&mut b);
            b.bank_mut(5)[0x1820] = 0x42; // line 8, column 0 attribute
            b.bank_mut(5)[0x1AFF] = 0x56; // line 191, column 31 attribute
            let first = 14367;
            let cases = [
                (first - 1, 0x57), // top border: the last fetch of the frame
                (first, 0x11),
                (first + 1, 0x81),
                (first + 2, 0x11),
                (first + 3, 0x81),
                (first + 4, 0x81), // held through the idle T-states
                (first + 7, 0x81),
                (first + 8, 0x13),
                (first + 127, 0x9F),
                (first + 128, 0x9F), // right border
                (first + 227, 0x9F),
                (first + 8 * 228 + 1, 0x43),
                (first + 191 * 228 + 128, 0x57), // bottom border
            ];
            for (t, v) in cases {
                assert_eq!(b.read_port(0x0FFD, t), v, "{model:?} at {t}");
            }
            // Through the I/O cycle (not contended): read on its 4th T-state.
            b.t = first - 3;
            assert_eq!(b.input(0x00FD), 0x11);
            // Only ports 0000xxxxxxxxxx01, and only while paging is unlocked.
            for port in [0x00FF, 0x1FFD, 0x40FF, 0xFFFF] {
                assert_eq!(b.read_port(port, first), 0xFF, "{model:?} port {port:04X}");
            }
            b.output(0x7FFD, 0x20);
            assert_eq!(b.read_port(0x0FFD, first), 0xFF, "{model:?} locked");
        }
    }

    #[test]
    fn keyboard_and_joysticks() {
        let mut b = bus(Model::Spectrum48k);
        b.keys[0] = 0x01; // CAPS SHIFT
        assert_eq!(b.read_port(0xFEFE, 0) & 0x1F, 0x1E);
        assert_eq!(b.read_port(0x7FFE, 0) & 0x1F, 0x1F);
        b.set_joystick(JoystickKind::Sinclair1, crate::JOY_FIRE);
        assert_eq!(b.read_port(0xEFFE, 0) & 0x1F, 0x1E, "fire = key 0");
        b.set_joystick(JoystickKind::Kempston, crate::JOY_UP | crate::JOY_FIRE);
        assert_eq!(b.read_port(0x001F, 0), 0x18);
    }
}
