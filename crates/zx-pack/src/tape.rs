//! TAP and TZX images: a BASIC loader, an optional loading screen, code
//! blocks (optionally ZX0-compressed) and an optional turbo loader.
//!
//! # Layout
//!
//! * Compressed blocks are decompressed in place: the compressed bytes are
//!   loaded so they end `delta` bytes after the block (forward), or, if
//!   that runs past 64K or into another block, start `delta` bytes before
//!   it (backwards stream). Data that does not shrink is stored.
//! * When anything is compressed, or the tape is turbo, a small *boot*
//!   block is loaded first: the turbo loader and/or the decompressors, and
//!   straight-line code that loads the turbo blocks, decompresses the
//!   compressed ones, restores the border, enables interrupts and jumps to
//!   the entry point. It is placed in free RAM, preferably uncontended and
//!   high (below the UDGs), unless an address is given.
//! * The BASIC program (auto-run at line 10): `CLEAR` below the lowest
//!   block, `BORDER`/`PAPER`/`INK`/`CLS`, `LOAD ""SCREEN$`, then
//!   `POKE 23739,111` so that "Bytes: name" is not printed over the screen
//!   (restored with `POKE 23739,244` before the jump), `LOAD ""CODE` for the
//!   boot block and each standard-speed block, and `RANDOMIZE USR` the boot
//!   block or the entry point.
//! * 128K bank blocks ([`TapeBuilder::code_bank`]) follow the main blocks as
//!   headerless data blocks; the boot code (always present with them, and
//!   then below $C000) pages each bank in and loads its block, or reads it
//!   past on a 48K. See `bankload.rs`.

use crate::BuildError;
use crate::bankload::{self, BankBlock};
use crate::basic::{self, Program, Stmt};
use crate::routines;
use crate::turbo::{self, Turbo};
use crate::zx0;

/// Lowest address for code blocks outside the screen: room for the BASIC
/// loader, its variables and the machine stack below `CLEAR`.
pub const MIN_CODE: u16 = 0x5E00;
const SCREEN: u32 = 0x4000;
const SCREEN_END: u32 = 0x5B00;
/// The 48K's user-defined graphics (kept free when placing the boot code).
const UDG: u32 = 0xFF58;
/// Sinclair BASIC system variables used by the loader.
const BORDCR: u16 = 23624;
const CHANS_S_OUT: u16 = 23739;
/// `POKE 23739,111` points channel S at a RET in ROM; 244 restores it.
const S_OFF: u16 = 111;
const S_ON: u16 = 244;
/// P-RAMT's high byte: $7F on a 16K Spectrum, $FF on a 48K.
const P_RAMT_HI: u16 = 23733;
const NEEDS_48K: &[u8] = b"This program needs 48K";

/// The machine a game is made for (TZX hardware block).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Target {
    #[default]
    Spectrum48k,
    Spectrum128k,
}

/// A machine a game runs on: the manifest's `models` and `best`, written to
/// the TZX hardware block. The names are `zx::Model`'s ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Machine {
    Spectrum16k,
    Spectrum48k,
    Spectrum128k,
    SpectrumPlus2,
    SpectrumPlus2A,
    SpectrumPlus3,
    Pentagon128,
    TimexTc2048,
}

/// TZX hardware type 0 (computers): the IDs written here.
const TZX_16K: u8 = 0;
const TZX_48K: u8 = 1;
/// TZX hardware info: runs (may not use its special features), uses its
/// special features, does not run.
const HW_RUNS: u8 = 0;
const HW_USES: u8 = 1;
const HW_DOES_NOT_RUN: u8 = 3;

impl Machine {
    pub const ALL: [Machine; 8] = [
        Machine::Spectrum16k,
        Machine::Spectrum48k,
        Machine::Spectrum128k,
        Machine::SpectrumPlus2,
        Machine::SpectrumPlus2A,
        Machine::SpectrumPlus3,
        Machine::Pentagon128,
        Machine::TimexTc2048,
    ];

    /// The 128K-family machines in the order a frontend prefers them: the
    /// plain 128K first.
    pub const FAMILY_128: [Machine; 5] =
        [Machine::Spectrum128k, Machine::SpectrumPlus2, Machine::SpectrumPlus2A, Machine::SpectrumPlus3, Machine::Pentagon128];

    /// The manifest's name (`zx::Model::id`).
    pub fn id(self) -> &'static str {
        match self {
            Machine::Spectrum16k => "16k",
            Machine::Spectrum48k => "48k",
            Machine::Spectrum128k => "128k",
            Machine::SpectrumPlus2 => "plus2",
            Machine::SpectrumPlus2A => "plus2a",
            Machine::SpectrumPlus3 => "plus3",
            Machine::Pentagon128 => "pentagon",
            Machine::TimexTc2048 => "tc2048",
        }
    }

    /// A name (any case): the ids, and "16", "48", "128", "+2", "+2a",
    /// "+3", "pentagon128".
    pub fn from_id(s: &str) -> Option<Machine> {
        let s = s.trim().to_ascii_lowercase();
        let alias = match s.as_str() {
            "16" => "16k",
            "48" => "48k",
            "128" => "128k",
            "+2" => "plus2",
            "+2a" => "plus2a",
            "+3" => "plus3",
            "pentagon128" | "pentagon 128" => "pentagon",
            other => other,
        };
        Machine::ALL.into_iter().find(|m| m.id() == alias)
    }

    /// The TZX hardware ID (type 0, computers). The +2A and the +3 share one.
    pub fn tzx_id(self) -> u8 {
        match self {
            Machine::Spectrum16k => TZX_16K,
            Machine::Spectrum48k => TZX_48K,
            Machine::Spectrum128k => 3,
            Machine::SpectrumPlus2 => 4,
            Machine::SpectrumPlus2A | Machine::SpectrumPlus3 => 5,
            Machine::TimexTc2048 => 6,
            Machine::Pentagon128 => 8,
        }
    }

    /// The 16K and the 48K.
    pub fn is_48k_family(self) -> bool {
        matches!(self, Machine::Spectrum16k | Machine::Spectrum48k)
    }

    /// The 128K, +2, +2A, +3 and Pentagon.
    pub fn is_128k_family(self) -> bool {
        Machine::FAMILY_128.contains(&self)
    }
}

/// What the BASIC loader does. See the module documentation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoaderOptions {
    /// `CLEAR` address (default: just below the lowest block or the boot
    /// code, if that is at least `MIN_CODE`).
    pub clear: Option<u16>,
    pub border: Option<u8>,
    pub paper: Option<u8>,
    pub ink: Option<u8>,
    /// Where the program starts (`RANDOMIZE USR`); without it the loader
    /// returns to BASIC after loading.
    pub entry: Option<u16>,
    /// Address of the boot code (default: chosen automatically).
    pub boot_addr: Option<u16>,
    /// Let the ROM print "Bytes: name" over the loading screen.
    pub show_messages: bool,
    /// First line: on a 16K Spectrum (`PEEK 23733 < 128`: P-RAMT below
    /// $8000) print "This program needs 48K" and stop instead of loading.
    pub needs_48k: bool,
}

/// TZX archive information.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TapeInfo {
    pub title: Option<String>,
    pub author: Option<String>,
    pub year: Option<String>,
    pub publisher: Option<String>,
    pub comment: Option<String>,
}

#[derive(Clone, Debug)]
struct CodeBlock {
    name: String,
    addr: u16,
    data: Vec<u8>,
    compress: bool,
}

/// How a block is stored on the tape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packing {
    Stored,
    /// ZX0, decompressed forward in place.
    Zx0,
    /// ZX0 backwards stream, decompressed downwards in place.
    Zx0Backwards,
}

/// One code block as laid out on the tape.
#[derive(Clone, Debug)]
pub struct BlockLayout {
    pub name: String,
    /// Where the block's bytes end up.
    pub addr: u16,
    pub len: usize,
    pub packing: Packing,
    /// Where the stored (possibly compressed) bytes are loaded.
    pub load_addr: u16,
    pub stored: Vec<u8>,
    pub delta: usize,
    /// T-states the Z80 decompressor takes (0 when stored).
    pub decompress_tstates: u64,
    /// Why a block asked to be compressed was stored.
    pub note: Option<String>,
}

impl BlockLayout {
    /// The address range used while loading and decompressing.
    fn extent(&self) -> (u32, u32) {
        let (a, l) = (self.addr as u32, self.load_addr as u32);
        (a.min(l), (a + self.len as u32).max(l + self.stored.len() as u32))
    }
}

/// The boot block.
#[derive(Clone, Debug)]
pub struct Boot {
    pub addr: u16,
    pub code: Vec<u8>,
    /// Its labels (`boot`, `tload`, `dzx0`, ...).
    pub symbols: Vec<(String, u16)>,
}

/// Everything decided about a tape before it is written.
#[derive(Clone, Debug)]
pub struct Layout {
    /// The tokenised BASIC program (empty without a loader).
    pub basic: Vec<u8>,
    pub clear: Option<u16>,
    pub boot: Option<Boot>,
    pub blocks: Vec<BlockLayout>,
    pub turbo: Option<Turbo>,
    /// 128K bank blocks, in tape order after `blocks` (loaded by the boot
    /// code, stored as they are).
    pub banks: Vec<BankBlock>,
}

/// One block of the output tape.
#[derive(Clone, Debug, PartialEq, Eq)]
enum TapeBlock {
    /// Flag, data, checksum at ROM speed; pause after it in ms.
    Rom(Vec<u8>, u16),
    /// Turbo data block (flag $FF, data, checksum).
    Turbo(Vec<u8>, u16),
    Text(String),
}

/// Builds `.tap` and `.tzx` images. See the module documentation.
#[derive(Clone, Debug)]
pub struct TapeBuilder {
    name: String,
    loader: Option<LoaderOptions>,
    screen: Option<Vec<u8>>,
    blocks: Vec<CodeBlock>,
    info: TapeInfo,
    target: Option<Target>,
    /// `machines`: the machines it runs on and the one it is best on.
    machines: Option<(Vec<Machine>, Option<Machine>)>,
    /// 128K bank blocks (`code_bank`).
    banks: Vec<BankBlock>,
    /// `devices`: the hardware block's entries besides the computers.
    devices: Vec<(u8, u8, u8)>,
}

/// A 10-character tape name: printable ASCII, padded with spaces.
fn tape_name(name: &str) -> [u8; 10] {
    let mut out = [b' '; 10];
    for (d, c) in out.iter_mut().zip(name.chars()) {
        *d = if (' '..='~').contains(&c) { c as u8 } else { b'?' };
    }
    out
}

fn rom_block(flag: u8, data: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(data.len() + 2);
    b.push(flag);
    b.extend_from_slice(data);
    b.push(data.iter().fold(flag, |a, x| a ^ x));
    b
}

fn header(kind: u8, name: &str, len: u16, p1: u16, p2: u16) -> Vec<u8> {
    let mut h = vec![kind];
    h.extend_from_slice(&tape_name(name));
    for v in [len, p1, p2] {
        h.extend_from_slice(&v.to_le_bytes());
    }
    rom_block(0x00, &h)
}

/// Free gaps of `region` not covered by `used` (sorted, non-overlapping).
fn gaps(region: (u32, u32), used: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut at = region.0;
    for &(s, e) in used {
        if e <= at || s >= region.1 {
            continue;
        }
        if s > at {
            out.push((at, s.min(region.1)));
        }
        at = at.max(e);
    }
    if at < region.1 {
        out.push((at, region.1));
    }
    out
}

fn overlaps(a: (u32, u32), b: (u32, u32)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

/// Border restore from BORDCR.
const BORDER_FROM_BORDCR: &str = "        ld a,(BORDCR)\n        rrca\n        rrca\n        rrca\n        and 7\n        out ($FE),a\n";

impl TapeBuilder {
    /// A tape whose BASIC program is called `program_name` (10 characters
    /// at most are used).
    pub fn new(program_name: &str) -> Self {
        TapeBuilder {
            name: program_name.to_string(),
            loader: None,
            screen: None,
            blocks: Vec::new(),
            info: TapeInfo::default(),
            target: None,
            machines: None,
            banks: Vec::new(),
            devices: Vec::new(),
        }
    }

    /// Add the BASIC loader (without it the tape holds only the blocks,
    /// each with a header).
    pub fn basic_loader(&mut self, opts: LoaderOptions) {
        self.loader = Some(opts);
    }

    /// A 6912-byte loading screen (`LOAD ""SCREEN$`). Longer data is cut,
    /// shorter data padded with zeros.
    pub fn loading_screen(&mut self, scr: &[u8]) {
        let mut s = scr[..scr.len().min(6912)].to_vec();
        s.resize(6912, 0);
        self.screen = Some(s);
    }

    /// A code block loaded at `addr` as it is.
    pub fn code(&mut self, name: &str, addr: u16, data: &[u8]) {
        self.blocks.push(CodeBlock { name: name.to_string(), addr, data: data.to_vec(), compress: false });
    }

    /// A code block stored ZX0-compressed and decompressed in place by the
    /// boot code (stored as it is if it does not shrink).
    pub fn code_compressed(&mut self, name: &str, addr: u16, data: &[u8]) {
        self.blocks.push(CodeBlock { name: name.to_string(), addr, data: data.to_vec(), compress: true });
    }

    /// A block for 128K RAM bank `bank` (0-7, not 2 or 5) at `addr`
    /// ($C000-$FFFF while the bank is paged in), stored as it is. It goes on
    /// the tape after the main blocks, headerless; the boot code loads it
    /// into the bank on a 128K-family machine and reads it past on a 48K.
    /// The layout fails on an empty block, a bad bank or address, or an
    /// overlap.
    pub fn code_bank(&mut self, name: &str, bank: u8, addr: u16, data: &[u8]) {
        self.banks.push(BankBlock { name: name.to_string(), bank, addr, data: data.to_vec() });
    }

    /// TZX archive information (title, author, year, ...).
    pub fn info(&mut self, info: TapeInfo) {
        self.info = info;
    }

    /// The machine the game is for (a TZX hardware-type block).
    pub fn target(&mut self, target: Target) {
        self.target = Some(target);
    }

    /// The machines the game runs on and the one it is best on: the TZX
    /// hardware block lists each as "runs", `best` as "uses its special
    /// features" (it runs there too), and, where that is certain, the 48K
    /// as "does not run" (nothing of the 16K/48K listed and the target is
    /// the 128K: the program needs 128K) and the 16K (a 48K listed but not
    /// the 16K, and the program needs more than 16K: the loader's
    /// `needs_48k`, or anything loaded or the boot code above 32767).
    /// Replaces what [`TapeBuilder::target`] alone writes.
    pub fn machines(&mut self, runs: &[Machine], best: Option<Machine>) {
        self.machines = Some((runs.to_vec(), best));
    }

    /// More TZX hardware block entries (type, ID, info), after the
    /// computers: the devices the game uses (the manifest's `[hardware]`,
    /// `Hardware::tzx_entries`).
    pub fn devices(&mut self, entries: &[(u8, u8, u8)]) {
        self.devices = entries.to_vec();
    }

    /// The TZX hardware block's entries (type, ID, info) for `layout`: the
    /// computers, then the devices.
    fn hardware_entries(&self, layout: &Layout) -> Vec<(u8, u8, u8)> {
        let mut v = self.computer_entries(layout);
        v.extend(self.devices.iter().copied());
        v
    }

    /// The hardware block's computers (type 0).
    fn computer_entries(&self, layout: &Layout) -> Vec<(u8, u8, u8)> {
        let Some((runs, best)) = &self.machines else {
            // Hardware type 0 (computers): 1 = 48K, 3 = 128K. Info 0 runs,
            // 1 uses its features, 3 does not run.
            return match self.target {
                None => Vec::new(),
                Some(Target::Spectrum48k) => vec![(0, 1, 0), (0, 3, 0)],
                Some(Target::Spectrum128k) => vec![(0, 3, 1), (0, 1, 3)],
            };
        };
        let mut info = std::collections::BTreeMap::new();
        for m in runs.iter().chain(best) {
            info.entry(m.tzx_id()).or_insert(HW_RUNS);
        }
        if let Some(b) = best {
            info.insert(b.tzx_id(), HW_USES);
        }
        let listed = |f: fn(Machine) -> bool| runs.iter().chain(best).any(|&m| f(m));
        if !listed(Machine::is_48k_family) && self.target == Some(Target::Spectrum128k) {
            info.insert(TZX_48K, HW_DOES_NOT_RUN);
        }
        let above_16k = layout
            .blocks
            .iter()
            .map(|b| b.extent().1)
            .chain(layout.boot.iter().map(|b| b.addr as u32 + b.code.len() as u32))
            .chain(layout.clear.map(|c| c as u32 + 1))
            .any(|end| end > 0x8000);
        let needs_48k = self.loader.as_ref().is_some_and(|l| l.needs_48k) || above_16k;
        if needs_48k && !info.contains_key(&TZX_16K) && info.get(&TZX_48K).is_some_and(|&i| i != HW_DOES_NOT_RUN) {
            info.insert(TZX_16K, HW_DOES_NOT_RUN);
        }
        info.into_iter().map(|(id, i)| (0, id, i)).collect()
    }

    /// The `.tap` image (ROM-speed blocks only).
    ///
    /// # Panics
    /// If the blocks cannot be laid out (see [`TapeBuilder::try_to_tap`]).
    pub fn to_tap(&self) -> Vec<u8> {
        self.try_to_tap().unwrap_or_else(|e| panic!("{e}"))
    }

    /// The `.tzx` image, with turbo blocks and the turbo loader if `turbo`
    /// is given.
    ///
    /// # Panics
    /// If the blocks cannot be laid out (see [`TapeBuilder::try_to_tzx`]).
    pub fn to_tzx(&self, turbo: Option<Turbo>) -> Vec<u8> {
        self.try_to_tzx(turbo).unwrap_or_else(|e| panic!("{e}"))
    }

    pub fn try_to_tap(&self) -> Result<Vec<u8>, BuildError> {
        let layout = self.layout(None)?;
        let mut out = Vec::new();
        for b in self.tape_blocks(&layout) {
            if let TapeBlock::Rom(data, _) = b {
                out.extend_from_slice(&(data.len() as u16).to_le_bytes());
                out.extend(data);
            }
        }
        Ok(out)
    }

    pub fn try_to_tzx(&self, turbo: Option<Turbo>) -> Result<Vec<u8>, BuildError> {
        let layout = self.layout(turbo)?;
        let mut out = b"ZXTape!\x1A\x01\x14".to_vec();
        self.write_archive_info(&mut out);
        let entries = self.hardware_entries(&layout);
        if !entries.is_empty() {
            out.push(0x33);
            out.push(entries.len() as u8);
            for (a, b, c) in entries {
                out.extend_from_slice(&[a, b, c]);
            }
        }
        for b in self.tape_blocks(&layout) {
            match b {
                TapeBlock::Rom(data, pause) => {
                    out.push(0x10);
                    out.extend_from_slice(&pause.to_le_bytes());
                    out.extend_from_slice(&(data.len() as u16).to_le_bytes());
                    out.extend(data);
                }
                TapeBlock::Turbo(data, pause) => {
                    let t = layout.turbo.expect("turbo block without timings");
                    out.push(0x11);
                    for v in [t.pilot, t.sync1, t.sync2, t.zero, t.one, t.pilot_pulses] {
                        out.extend_from_slice(&v.to_le_bytes());
                    }
                    out.push(8);
                    out.extend_from_slice(&pause.to_le_bytes());
                    out.extend_from_slice(&(data.len() as u32).to_le_bytes()[..3]);
                    out.extend(data);
                }
                TapeBlock::Text(s) => {
                    let bytes: Vec<u8> = s.bytes().take(255).collect();
                    out.push(0x30);
                    out.push(bytes.len() as u8);
                    out.extend(bytes);
                }
            }
        }
        Ok(out)
    }

    fn write_archive_info(&self, out: &mut Vec<u8>) {
        let i = &self.info;
        let fields: Vec<(u8, &String)> = [(0x00, &i.title), (0x01, &i.publisher), (0x02, &i.author), (0x03, &i.year), (0xFF, &i.comment)]
            .into_iter()
            .filter_map(|(id, v)| v.as_ref().map(|v| (id, v)))
            .collect();
        if fields.is_empty() {
            return;
        }
        let mut body = vec![fields.len() as u8];
        for (id, v) in fields {
            let text: Vec<u8> =
                v.chars().map(|c| if c == '\n' { b'\r' } else if c.is_ascii() { c as u8 } else { b'?' }).take(255).collect();
            body.push(id);
            body.push(text.len() as u8);
            body.extend(text);
        }
        out.push(0x32);
        out.extend_from_slice(&(body.len() as u16).to_le_bytes());
        out.extend(body);
    }

    /// Tape playing time in seconds of the `.tap` (`turbo` = None) or the
    /// `.tzx` with `turbo`.
    pub fn tape_seconds(&self, turbo: Option<Turbo>) -> Result<f64, BuildError> {
        let layout = self.layout(turbo)?;
        let rom_bits = |d: &[u8]| -> u64 { d.iter().map(|b| 8 * 2 * 855 + b.count_ones() as u64 * 2 * 855).sum() };
        let mut t = 0u64;
        for b in self.tape_blocks(&layout) {
            t += match b {
                TapeBlock::Rom(d, pause) => {
                    let pilot = if d[0] < 128 { 8063 } else { 3223 };
                    pilot * 2168 + 667 + 735 + rom_bits(&d) + pause as u64 * 3500
                }
                TapeBlock::Turbo(d, pause) => {
                    let tb = layout.turbo.unwrap();
                    let bits: u64 =
                        d.iter().map(|b| (8 - b.count_ones() as u64) * 2 * tb.zero as u64 + b.count_ones() as u64 * 2 * tb.one as u64).sum();
                    tb.pilot_pulses as u64 * tb.pilot as u64 + tb.sync1 as u64 + tb.sync2 as u64 + bits + pause as u64 * 3500
                }
                TapeBlock::Text(_) => 0,
            };
        }
        Ok(t as f64 / 3_500_000.0)
    }

    fn tape_blocks(&self, layout: &Layout) -> Vec<TapeBlock> {
        let mut v = Vec::new();
        let rom = |v: &mut Vec<TapeBlock>, head: Vec<u8>, data: Vec<u8>, pause: u16| {
            v.push(TapeBlock::Rom(head, 1000));
            v.push(TapeBlock::Rom(data, pause));
        };
        if self.loader.is_some() {
            let n = layout.basic.len() as u16;
            rom(&mut v, header(0, &self.name, n, 10, n), rom_block(0xFF, &layout.basic), 1000);
        }
        if let Some(scr) = &self.screen {
            rom(&mut v, header(3, "screen", 6912, 0x4000, 32768), rom_block(0xFF, scr), 1000);
        }
        if let Some(b) = &layout.boot {
            let pause = if layout.turbo.is_some() { 100 } else { 1000 };
            rom(&mut v, header(3, "loader", b.code.len() as u16, b.addr, 32768), rom_block(0xFF, &b.code), pause);
        }
        match &layout.turbo {
            Some(t) => {
                v.push(TapeBlock::Text(format!("Ferrite zx-pack turbo loader, {:.1}x ROM speed", t.factor())));
                let n = layout.blocks.len() + layout.banks.len();
                for (i, b) in layout.blocks.iter().enumerate() {
                    let pause = if i + 1 == n { 1000 } else { t.pause_ms };
                    v.push(TapeBlock::Turbo(rom_block(0xFF, &b.stored), pause));
                }
                // Bank blocks: after the main ones, for the boot code.
                for (i, b) in layout.banks.iter().enumerate() {
                    let pause = if layout.blocks.len() + i + 1 == n { 1000 } else { t.pause_ms };
                    v.push(TapeBlock::Turbo(rom_block(0xFF, &b.data), pause));
                }
            }
            None => {
                for b in &layout.blocks {
                    rom(&mut v, header(3, &b.name, b.stored.len() as u16, b.load_addr, 32768), rom_block(0xFF, &b.stored), 1000);
                }
                // Bank blocks: headerless, loaded by the boot code.
                for b in &layout.banks {
                    v.push(TapeBlock::Rom(rom_block(0xFF, &b.data), 1000));
                }
            }
        }
        v
    }

    /// Decide where everything goes (for `turbo` or a ROM-speed tape).
    pub fn layout(&self, turbo: Option<Turbo>) -> Result<Layout, BuildError> {
        let lerr = |m: String| Err(BuildError::Layout(m));
        let consts = match &turbo {
            Some(t) => Some(t.constants().map_err(|e| BuildError::Layout(format!("turbo: {e}")))?),
            None => None,
        };
        // Check the blocks.
        let mut finals: Vec<(u32, u32, &str)> = Vec::new();
        for b in &self.blocks {
            let (s, e) = (b.addr as u32, b.addr as u32 + b.data.len() as u32);
            if b.data.is_empty() {
                return lerr(format!("block '{}' is empty", b.name));
            }
            if e > 0x10000 {
                return lerr(format!("block '{}' ({:04X}, {} bytes) runs past 64K", b.name, s, b.data.len()));
            }
            if !(e <= SCREEN_END && s >= SCREEN) && s < MIN_CODE as u32 {
                return lerr(format!(
                    "block '{}' at {s:04X} is below {MIN_CODE:04X} (room for the BASIC loader) and not inside the screen",
                    b.name
                ));
            }
            for &(fs, fe, other) in &finals {
                if overlaps((s, e), (fs, fe)) {
                    return lerr(format!("blocks '{other}' and '{}' overlap", b.name));
                }
            }
            finals.push((s, e, &b.name));
        }

        // Pack, keeping every block's load/decompression extent clear of
        // the other blocks.
        let mut blocks: Vec<BlockLayout> = Vec::new();
        for (i, b) in self.blocks.iter().enumerate() {
            let stored = BlockLayout {
                name: b.name.clone(),
                addr: b.addr,
                len: b.data.len(),
                packing: Packing::Stored,
                load_addr: b.addr,
                stored: b.data.clone(),
                delta: 0,
                decompress_tstates: 0,
                note: None,
            };
            if !b.compress {
                blocks.push(stored);
                continue;
            }
            let clear_of_others = |ext: (u32, u32)| {
                finals.iter().enumerate().all(|(j, &(s, e, _))| j == i || !overlaps(ext, (s, e)))
                    && blocks.iter().all(|o| !overlaps(ext, o.extent()))
            };
            let in_screen = b.addr as u32 + b.data.len() as u32 <= SCREEN_END;
            let low_limit = if in_screen { SCREEN } else { MIN_CODE as u32 };
            let (n, addr) = (b.data.len() as u32, b.addr as u32);
            let mut chosen = None;
            let mut why = "does not shrink";
            let fwd = zx0::compress_with(&b.data, &zx0::Options::default());
            if fwd.data.len() < b.data.len() {
                let end = addr + n + fwd.delta as u32;
                let load = end - fwd.data.len() as u32;
                let l = BlockLayout { packing: Packing::Zx0, load_addr: load as u16, stored: fwd.data, delta: fwd.delta, ..stored.clone() };
                if end <= 0x10000 && clear_of_others(l.extent()) {
                    chosen = Some(l);
                } else {
                    why = "no room for in-place decompression";
                    let back = zx0::compress_with(&b.data, &zx0::Options::backwards());
                    if back.data.len() < b.data.len() && addr >= low_limit + back.delta as u32 {
                        let load = addr - back.delta as u32;
                        let l = BlockLayout {
                            packing: Packing::Zx0Backwards,
                            load_addr: load as u16,
                            stored: back.data,
                            delta: back.delta,
                            ..stored.clone()
                        };
                        if clear_of_others(l.extent()) {
                            chosen = Some(l);
                        }
                    }
                }
            }
            match chosen {
                Some(mut l) => {
                    l.decompress_tstates =
                        routines::dzx0_tstates(&l.stored, l.packing == Packing::Zx0Backwards).map(|c| c.tstates).unwrap_or(0);
                    blocks.push(l);
                }
                None => blocks.push(BlockLayout { note: Some(format!("stored: {why}")), ..stored }),
            }
        }

        // Bank blocks: checked here; the boot code loads them, so they
        // always need it, below $C000 (they are paged in above).
        bankload::check(&self.banks, &blocks, |b| b.extent()).map_err(BuildError::Layout)?;
        let boot_top = if self.banks.is_empty() { 0x10000 } else { bankload::BANK_BASE };

        let packed = blocks.iter().any(|b| b.packing != Packing::Stored);
        let needs_boot = packed || (turbo.is_some() && !blocks.is_empty()) || !self.banks.is_empty();
        if needs_boot && self.loader.is_none() {
            return lerr("compressed blocks, bank blocks and turbo loading need the BASIC loader".into());
        }
        let opts = self.loader.clone().unwrap_or_default();
        let border = opts.border.unwrap_or(7) & 7;

        let boot = if needs_boot {
            let src = boot_source(&blocks, consts.as_ref(), opts.entry, border, &self.banks);
            let size = assemble_boot(&src, 0x8000)?.code.len() as u32;
            let mut used: Vec<(u32, u32)> = blocks.iter().map(|b| b.extent()).collect();
            used.sort();
            // The turbo loader counts T-states: it must not run from
            // contended memory ($4000-$7FFF), where the ULA slows it down
            // during the picture.
            let lowest = if turbo.is_some() { 0x8000 } else { MIN_CODE as u32 };
            let addr = match opts.boot_addr {
                Some(a) => {
                    let ext = (a as u32, a as u32 + size);
                    if ext.1 > 0x10000 || used.iter().any(|&u| overlaps(u, ext)) || (a as u32) < MIN_CODE as u32 {
                        return lerr(format!("boot code at {a:04X} ({size} bytes) overlaps a block or the system area"));
                    }
                    if (a as u32) < lowest {
                        return lerr(format!("the turbo loader must be in uncontended memory ($8000 or above), not at {a:04X}"));
                    }
                    if ext.1 > boot_top {
                        return lerr(format!("with bank blocks the boot code ({size} bytes) must end at or below $C000, not start at {a:04X}"));
                    }
                    a
                }
                None => {
                    let mut found = None;
                    let regions = [(0x8000, UDG), (MIN_CODE as u32, 0x8000), (UDG, 0x10000)];
                    // With bank blocks: below $C000 only.
                    let regions = regions.map(|(s, e): (u32, u32)| (s, e.min(boot_top)));
                    for region in regions.into_iter().filter(|r| r.0 >= lowest && r.0 < r.1) {
                        if let Some(&(_, e)) = gaps(region, &used).iter().rev().find(|(s, e)| e - s >= size) {
                            found = Some((e - size) as u16);
                            break;
                        }
                    }
                    match found {
                        Some(a) => a,
                        None => {
                            let place = if turbo.is_some() { " in uncontended memory" } else { "" };
                            return lerr(format!("no free memory{place} for the {size}-byte boot code"));
                        }
                    }
                }
            };
            Some(assemble_boot(&src, addr)?)
        } else {
            None
        };

        // CLEAR below everything loaded above the screen.
        let lowest = blocks
            .iter()
            .map(|b| b.extent().0)
            .chain(boot.iter().map(|b| b.addr as u32))
            .filter(|&a| a >= MIN_CODE as u32)
            .min();
        let clear = opts.clear.or(lowest.map(|a| (a - 1) as u16));

        let basic = if self.loader.is_some() { self.basic_program(&opts, clear, &blocks, boot.as_ref(), turbo.is_some()) } else { Vec::new() };
        Ok(Layout { basic, clear, boot, blocks, turbo, banks: self.banks.clone() })
    }

    fn basic_program(&self, opts: &LoaderOptions, clear: Option<u16>, blocks: &[BlockLayout], boot: Option<&Boot>, turbo: bool) -> Vec<u8> {
        let mut p = Program::new();
        let s = Stmt::default;
        if opts.needs_48k {
            let mut cond = s().tok(basic::IF).tok(basic::PEEK).num(P_RAMT_HI).ch(b'<').num(128);
            cond = cond.tok(basic::THEN).tok(basic::PRINT).ch(b'"');
            for &c in NEEDS_48K {
                cond = cond.ch(c);
            }
            p.line(vec![cond.ch(b'"'), s().tok(basic::STOP)]);
        }
        if let Some(c) = clear {
            p.line(vec![s().tok(basic::CLEAR).num(c)]);
        }
        let mut colours = Vec::new();
        if let Some(b) = opts.border {
            colours.push(s().tok(basic::BORDER).num(b as u16 & 7));
        }
        if let Some(c) = opts.paper {
            colours.push(s().tok(basic::PAPER).num(c as u16 & 7));
        }
        if let Some(c) = opts.ink {
            colours.push(s().tok(basic::INK).num(c as u16 & 7));
        }
        if opts.paper.is_some() || opts.ink.is_some() {
            colours.push(s().tok(basic::CLS));
        }
        if !colours.is_empty() {
            p.line(colours);
        }
        let quiet = self.screen.is_some() && !opts.show_messages;
        if self.screen.is_some() {
            let mut l = vec![s().tok(basic::LOAD).empty_string().tok(basic::SCREEN)];
            if quiet {
                l.push(s().tok(basic::POKE).num(CHANS_S_OUT).ch(b',').num(S_OFF));
            }
            p.line(l);
        }
        let load = || s().tok(basic::LOAD).empty_string().tok(basic::CODE);
        if boot.is_some() {
            p.line(vec![load()]);
        }
        if !turbo {
            for _ in blocks {
                p.line(vec![load()]);
            }
        }
        let mut last = Vec::new();
        if quiet {
            last.push(s().tok(basic::POKE).num(CHANS_S_OUT).ch(b',').num(S_ON));
        }
        if let Some(target) = boot.map(|b| b.addr).or(opts.entry) {
            last.push(s().tok(basic::RANDOMIZE).tok(basic::USR).num(target));
        }
        if !last.is_empty() {
            p.line(last);
        }
        p.into_bytes()
    }
}

/// Source of the boot code.
fn boot_source(blocks: &[BlockLayout], turbo: Option<&turbo::Constants>, entry: Option<u16>, border: u8, banks: &[BankBlock]) -> String {
    let mut s = format!("BORDCR equ {BORDCR}\nboot:   di\n");
    if turbo.is_some() {
        for b in blocks {
            s += &format!(
                "        ld ix,{}\n        ld de,{}\n        call tload\n        jp nc,tfail\n",
                b.load_addr,
                b.stored.len()
            );
        }
        // Bank blocks (none: nothing): after the main blocks' turbo loads.
        s += &bankload::loads_source(banks);
        s += BORDER_FROM_BORDCR;
    } else {
        s += &bankload::loads_source(banks);
    }
    for b in blocks {
        match b.packing {
            Packing::Stored => {}
            Packing::Zx0 => s += &format!("        ld hl,{}\n        ld de,{}\n        call dzx0\n", b.load_addr, b.addr),
            Packing::Zx0Backwards => {
                s += &format!(
                    "        ld hl,{}\n        ld de,{}\n        call dzx0_back\n",
                    b.load_addr as u32 + b.stored.len() as u32 - 1,
                    b.addr as u32 + b.len as u32 - 1
                )
            }
        }
    }
    s += "        ei\n";
    s += &match entry {
        Some(e) => format!("        jp {e}\n"),
        None => "        ret\n".to_string(),
    };
    if let Some(c) = turbo {
        // R Tape loading error.
        s += "tfail:\n";
        s += BORDER_FROM_BORDCR;
        s += "        ei\n        rst 8\n        db $1A\n";
        s += &c.equs(border);
        s += turbo::TURBO_LOADER;
    }
    s += &bankload::routines_source(banks, turbo.is_some());
    if blocks.iter().any(|b| b.packing == Packing::Zx0) {
        s += routines::DZX0;
    }
    if blocks.iter().any(|b| b.packing == Packing::Zx0Backwards) {
        s += routines::DZX0_BACK;
    }
    s
}

fn assemble_boot(src: &str, addr: u16) -> Result<Boot, BuildError> {
    let asm = z80_asm::assemble(&format!(" org {addr}\n{src}"))
        .map_err(|e| BuildError::Layout(format!("boot code: {}", e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; "))))?;
    let code = asm.chunks.first().map(|(_, b)| b.clone()).unwrap_or_default();
    Ok(Boot { addr, code, symbols: asm.symbols })
}
