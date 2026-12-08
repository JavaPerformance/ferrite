//! Real firmware: boots esxDOS on a minimal 48K Spectrum built on the
//! workspace's Z80 core, with a FAT16 card made from the esxDOS
//! distribution. Ignored by default (the firmware is not ours to
//! distribute):
//!
//! ```sh
//! cargo test -p zx-divmmc --test esxdos -- --ignored --nocapture
//! ```
//!
//! The firmware is looked for in `$ESXDOS_DIR` or
//! `/root/thingy/third_party/esxdos/0.8.9` (the unzipped esxdos089.zip from
//! esxdos.org: ESXMMC.BIN, SYS/, BIN/). The 48K ROM is the workspace's
//! `roms/48.rom`. Screens are written as PNG files to `$ESXDOS_SHOTS` or the
//! system temporary directory.

mod common;

use common::{Fat, FatReader, format, host_files};
use std::path::{Path, PathBuf};
use z80::Z80;
use zx_divmmc::{AutomapRule, CardKind, DivMmc, SdCard};

const FRAME: u32 = 69_888;

fn esxdos_dir() -> Option<PathBuf> {
    let dir = std::env::var_os("ESXDOS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/root/thingy/third_party/esxdos/0.8.9"));
    dir.join("ESXMMC.BIN").exists().then_some(dir)
}

fn rom48() -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../roms/48.rom"))
        .expect("roms/48.rom")
}

fn shots_dir() -> PathBuf {
    std::env::var_os("ESXDOS_SHOTS")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

/// A 48K Spectrum without contention (not needed here) and a DivMMC.
struct Spectrum {
    mem: Vec<u8>,
    div: DivMmc,
    t: u32,
    keys: [u8; 8],
    border: u8,
    divmmc_fetches: u64,
}

impl z80::Bus for Spectrum {
    fn fetch(&mut self, addr: u16, _ir: u16) -> u8 {
        self.t += 4;
        if addr < 0x4000
            && let Some(op) = self.div.m1(addr)
        {
            self.divmmc_fetches += 1;
            return op;
        }
        self.mem[addr as usize]
    }

    fn read(&mut self, addr: u16) -> u8 {
        self.t += 3;
        if addr < 0x4000 && self.div.mapped() {
            self.div.read(addr)
        } else {
            self.mem[addr as usize]
        }
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.t += 3;
        if addr < 0x4000 {
            if self.div.mapped() {
                self.div.write(addr, value);
            }
        } else {
            self.mem[addr as usize] = value;
        }
    }

    fn internal(&mut self, _addr: u16, n: u32) {
        self.t += n;
    }

    fn input(&mut self, port: u16) -> u8 {
        self.t += 4;
        if let Some(v) = self.div.port_read(port) {
            return v;
        }
        if port & 1 == 0 {
            let mut v = 0x1F;
            for row in 0..8 {
                if port & (0x100 << row) == 0 {
                    v &= !self.keys[row];
                }
            }
            v | 0xE0
        } else {
            0xFF
        }
    }

    fn output(&mut self, port: u16, value: u8) {
        self.t += 4;
        if !self.div.port_write(port, value) && port & 1 == 0 {
            self.border = value & 7;
        }
    }

    fn int_ack(&mut self) -> u8 {
        self.t += 7;
        0xFF
    }

    fn int_line(&mut self) -> bool {
        self.t < 32
    }
}

struct Machine {
    cpu: Z80,
    bus: Spectrum,
    frames: u32,
}

impl Machine {
    fn new(firmware: Vec<u8>, card: SdCard) -> Machine {
        let mut mem = vec![0u8; 0x10000];
        mem[..0x4000].copy_from_slice(&rom48());
        let mut div = DivMmc::new(firmware, 128);
        div.insert_card(0, card);
        Machine {
            cpu: Z80::new(),
            bus: Spectrum {
                mem,
                div,
                t: 0,
                keys: [0; 8],
                border: 7,
                divmmc_fetches: 0,
            },
            frames: 0,
        }
    }

    fn frame(&mut self) {
        while self.bus.t < FRAME {
            self.cpu.step(&mut self.bus);
        }
        self.bus.t -= FRAME;
        self.frames += 1;
    }

    fn run(&mut self, frames: u32) {
        for _ in 0..frames {
            self.frame();
        }
    }

    /// Run until `text` is on the screen (true) or `frames` have passed.
    fn run_until(&mut self, text: &str, frames: u32) -> bool {
        for _ in 0..frames {
            self.frame();
            if self.frames.is_multiple_of(5) && self.screen_text().contains(text) {
                return true;
            }
        }
        false
    }

    /// Type through the ROM's keyboard buffer: LAST_K and FLAGS bit 5, one
    /// key each time the editor has taken the previous one.
    fn type_codes(&mut self, codes: &[u8]) {
        for &code in codes {
            let mut n = 0;
            while self.bus.mem[0x5C3B] & 0x20 != 0 {
                self.frame();
                n += 1;
                assert!(n < 500, "the editor does not take keys");
            }
            self.bus.mem[0x5C08] = code;
            self.bus.mem[0x5C3B] |= 0x20;
            self.run(2);
        }
    }

    fn type_line(&mut self, text: &str) {
        let mut codes: Vec<u8> = text.bytes().collect();
        codes.push(0x0D);
        self.type_codes(&codes);
    }

    /// Hold the keys at (half-row, bit) for `frames`, then release them.
    fn press(&mut self, keys: &[(usize, u8)], frames: u32) {
        for &(row, bit) in keys {
            self.bus.keys[row] |= 1 << bit;
        }
        self.run(frames);
        self.bus.keys = [0; 8];
        self.run(frames);
    }

    fn cell(&self, col: usize, row: usize) -> [u8; 8] {
        let mut c = [0u8; 8];
        for (line, b) in c.iter_mut().enumerate() {
            let addr = 0x4000 + ((row & 0x18) << 8) + ((row & 7) << 5) + (line << 8) + col;
            *b = self.bus.mem[addr];
        }
        c
    }

    /// The screen as text, read with the ROM's character set (normal or
    /// inverse); '?' for cells that are not ROM characters.
    fn screen_text(&self) -> String {
        let rom = &self.bus.mem[..0x4000];
        let mut s = String::new();
        for row in 0..24 {
            for col in 0..32 {
                let cell = self.cell(col, row);
                let inv = cell.map(|b| !b);
                let mut ch = '?';
                for code in 0x20..0x80usize {
                    let glyph = &rom[0x3D00 + (code - 0x20) * 8..][..8];
                    if glyph == cell || glyph == inv {
                        ch = if code == 0x7F {
                            '©'
                        } else {
                            code as u8 as char
                        };
                        break;
                    }
                }
                s.push(ch);
            }
            s.push('\n');
        }
        s
    }

    fn screenshot(&self, name: &str) -> PathBuf {
        let palette = |i: u8, bright: bool| -> [u8; 3] {
            let v = if bright { 0xFF } else { 0xD7 };
            [
                if i & 2 != 0 { v } else { 0 },
                if i & 4 != 0 { v } else { 0 },
                if i & 1 != 0 { v } else { 0 },
            ]
        };
        let (w, h, b) = (320usize, 240usize, 32usize);
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let c = if (b..b + 256).contains(&x) && (24..24 + 192).contains(&y) {
                    let (sx, sy) = (x - b, y - 24);
                    let addr =
                        0x4000 + ((sy & 0xC0) << 5) + ((sy & 7) << 8) + ((sy & 0x38) << 2) + sx / 8;
                    let attr = self.bus.mem[0x5800 + (sy / 8) * 32 + sx / 8];
                    let bit = self.bus.mem[addr] & (0x80 >> (sx % 8)) != 0;
                    palette(
                        if bit { attr & 7 } else { (attr >> 3) & 7 },
                        attr & 0x40 != 0,
                    )
                } else {
                    palette(self.bus.border, false)
                };
                rgb[(y * w + x) * 3..][..3].copy_from_slice(&c);
            }
        }
        let path = shots_dir().join(format!("esxdos-{name}.png"));
        std::fs::write(&path, png(w as u32, h as u32, &rgb)).unwrap();
        path
    }
}

// ---- a minimal PNG writer (stored deflate) -----------------------------------

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn png(w: u32, h: u32, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::new();
    for row in rgb.chunks(w as usize * 3) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, blk) in blocks.iter().enumerate() {
        z.push((i == blocks.len() - 1) as u8);
        z.extend_from_slice(&(blk.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(blk.len() as u16)).to_le_bytes());
        z.extend_from_slice(blk);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&(b << 16 | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut c = kind.to_vec();
        c.extend_from_slice(data);
        out.extend_from_slice(&c);
        out.extend_from_slice(&crc32(&c).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

// ---- the card --------------------------------------------------------------

/// A TAP with `10 PRINT "<text>"`, auto-running from line 10.
fn basic_tap(name: &str, text: &str) -> Vec<u8> {
    let mut body = vec![0xF5, b'"'];
    body.extend_from_slice(text.as_bytes());
    body.extend_from_slice(&[b'"', 0x0D]);
    let mut prog = vec![0x00, 0x0A];
    prog.extend_from_slice(&(body.len() as u16).to_le_bytes());
    prog.extend_from_slice(&body);
    let mut header = vec![0x00, 0x00];
    let mut n = [b' '; 10];
    n[..name.len()].copy_from_slice(name.as_bytes());
    header.extend_from_slice(&n);
    header.extend_from_slice(&(prog.len() as u16).to_le_bytes());
    header.extend_from_slice(&10u16.to_le_bytes());
    header.extend_from_slice(&(prog.len() as u16).to_le_bytes());
    let mut data = vec![0xFF];
    data.extend_from_slice(&prog);
    let mut tap = Vec::new();
    for mut blk in [header, data] {
        let sum = blk.iter().fold(0u8, |a, &b| a ^ b);
        blk.push(sum);
        tap.extend_from_slice(&(blk.len() as u16).to_le_bytes());
        tap.extend_from_slice(&blk);
    }
    tap
}

fn card_image(dir: &Path) -> Vec<u8> {
    let mut files = Vec::new();
    for sub in ["SYS", "BIN"] {
        files.extend(host_files(&dir.join(sub), sub));
    }
    files.push((
        "TMP/README.TXT".to_string(),
        b"esxDOS temporary files\r\n".to_vec(),
    ));
    files.push((
        "FERRITE.TAP".to_string(),
        basic_tap("ferrite", "FERRITE OK"),
    ));
    files.push((
        "GAMES/HELLO.TAP".to_string(),
        basic_tap("hello", "HELLO FROM THE NMI"),
    ));
    format(65536, Fat::Fat16, &files)
}

fn boot(kind: CardKind, rule: AutomapRule) -> Option<Machine> {
    let Some(dir) = esxdos_dir() else {
        println!("SKIPPED: esxDOS not found (set ESXDOS_DIR to the unzipped esxdos089.zip)");
        return None;
    };
    let firmware = std::fs::read(dir.join("ESXMMC.BIN")).unwrap();
    let mut m = Machine::new(firmware, SdCard::with_kind(card_image(&dir), kind));
    m.bus.div.set_automap_rule(rule);
    Some(m)
}

fn show(m: &Machine, name: &str) -> String {
    let text = m.screen_text();
    let path = m.screenshot(name);
    println!(
        "--- {name} (frame {}, {}) ---\n{text}",
        m.frames,
        path.display()
    );
    text
}

#[test]
#[ignore]
fn esxdos_boots_lists_and_loads_a_tap() {
    for kind in [CardKind::Sdsc, CardKind::Sdhc] {
        let Some(mut m) = boot(kind, AutomapRule::Original) else {
            return;
        };
        // The esxDOS boot screen (its own font: saved as a picture only).
        for f in [25, 50, 100, 150, 200, 250] {
            m.run(f - m.frames);
            m.screenshot(&format!("{kind:?}-boot-{f:03}"));
        }
        let ok = m.run_until("1982 Sinclair Research Ltd", 1500);
        show(&m, &format!("{kind:?}-boot"));
        assert!(ok, "{kind:?}: esxDOS did not boot to BASIC");
        assert!(m.bus.divmmc_fetches > 10_000, "the firmware ran");
        assert!(
            m.bus.div.ram()[..0x2000].iter().any(|&b| b != 0),
            "esxDOS uses its RAM"
        );

        m.type_line(".ls");
        m.run(100);
        let text = show(&m, &format!("{kind:?}-ls"));
        for name in ["SYS", "BIN", "ferrite.tap"] {
            assert!(
                text.to_lowercase().contains(&name.to_lowercase()),
                "{kind:?}: .ls does not show {name}"
            );
        }

        m.type_line(".tapein ferrite.tap");
        m.run(50);
        m.type_codes(&[0xEF, b'"', b'"', 0x0D]); // LOAD ""
        let ok = m.run_until("FERRITE OK", 500);
        show(&m, &format!("{kind:?}-load"));
        assert!(
            ok,
            "{kind:?}: the TAP did not load through the esxDOS tape trap"
        );
        let reads_only = !m.bus.div.card(0).unwrap().modified();

        // Writes through esxDOS's own driver and FAT code, checked on the
        // image from outside.
        m.type_line(".mkdir newdir");
        m.run(100);
        m.type_line(".cp ferrite.tap newdir/copy.tap");
        m.run(200);
        m.type_line(".ls newdir");
        m.run(100);
        let text = show(&m, &format!("{kind:?}-write"));
        assert!(
            text.to_lowercase().contains("copy.tap"),
            "{kind:?}: .ls newdir"
        );
        let card = m.bus.div.card(0).unwrap();
        assert!(card.modified());
        println!(
            "{kind:?}: card untouched until the first write command: {reads_only}; dirty blocks: {}",
            card.dirty_blocks().count()
        );
        let img = card.image();
        let mut fs = FatReader::open(|lba| img[lba as usize * 512..][..512].to_vec());
        assert_eq!(
            fs.read_file("NEWDIR/COPY.TAP"),
            Some(basic_tap("ferrite", "FERRITE OK")),
            "{kind:?}"
        );
        assert_eq!(
            fs.read_file("FERRITE.TAP"),
            Some(basic_tap("ferrite", "FERRITE OK"))
        );
    }
}

#[test]
#[ignore]
fn esxdos_nmi_browser() {
    let Some(mut m) = boot(CardKind::Sdhc, AutomapRule::Original) else {
        return;
    };
    assert!(m.run_until("1982 Sinclair Research Ltd", 1500), "boot");
    // The NMI button.
    assert!(m.bus.div.nmi());
    m.cpu.nmi();
    m.run(100);
    let text = show(&m, "nmi");
    assert!(
        m.bus.div.mapped(),
        "the NMI handler runs from DivMMC memory"
    );
    assert!(
        text.contains("FERRITE") && text.contains("GAMES"),
        "the browser lists the card"
    );
    // Cursor down (6) to FERRITE.TAP, ENTER: load and run.
    let line = text.lines().position(|l| l.starts_with("FERRITE")).unwrap();
    for _ in 1..line {
        m.press(&[DOWN], 8);
    }
    m.press(&[ENTER], 8);
    let ok = m.run_until("FERRITE OK", 300);
    show(&m, "nmi-load");
    assert!(ok, "the NMI browser did not load the TAP");
    assert!(!m.bus.div.mapped());

    // Again: into GAMES, then HELLO.TAP.
    assert!(m.bus.div.nmi());
    m.cpu.nmi();
    m.run(100);
    let text = show(&m, "nmi-2");
    let cursor_line = 1; // the browser starts on the first entry again
    let line = text.lines().position(|l| l.starts_with("GAMES")).unwrap();
    for _ in cursor_line..line {
        m.press(&[DOWN], 8);
    }
    m.press(&[ENTER], 8);
    m.run(30);
    let text = show(&m, "nmi-games");
    assert!(text.contains("HELLO"), "GAMES directory");
    let line = text.lines().position(|l| l.starts_with("HELLO")).unwrap();
    for _ in cursor_line..line {
        m.press(&[DOWN], 8);
    }
    m.press(&[ENTER], 8);
    let ok = m.run_until("HELLO FROM THE NMI", 300);
    show(&m, "nmi-load-2");
    assert!(ok, "the NMI browser did not load GAMES/HELLO.TAP");
}

/// Keyboard matrix positions (half-row, bit).
const DOWN: (usize, u8) = (4, 4); // 6
const ENTER: (usize, u8) = (6, 0);

#[test]
#[ignore]
fn esxdos_boots_with_the_basic_rom_only_rule() {
    let Some(mut m) = boot(CardKind::Sdsc, AutomapRule::BasicRomOnly) else {
        return;
    };
    assert!(m.run_until("1982 Sinclair Research Ltd", 1500), "boot");
    m.type_line(".ls");
    m.run(100);
    let text = show(&m, "basicrom-ls");
    assert!(text.contains("SYS") || text.contains("sys"));
}
