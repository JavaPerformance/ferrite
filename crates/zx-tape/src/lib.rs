//! ZX Spectrum tape images played back as a stream of EAR pulses.
//!
//! [`Tape::from_bytes`] parses TAP, TZX (v1.20, all block types), CSW (v1,
//! v2 RLE and Z-RLE), PZX and WAV. [`TapePlayer`] turns it into the EAR
//! input level as a function of CPU time, and also exposes the raw bytes of
//! standard ROM-timing blocks so the machine can load them instantly through
//! a ROM trap. [`TapWriter`] builds a `.tap` from blocks the Spectrum SAVEs;
//! [`Tape::to_wav`] renders any tape as audio for a real machine's EAR.
//!
//! All timings in TZX/PZX files are in T-states of a 3.5 MHz Z80. The player
//! scales them to the machine's real CPU clock (3.5469 MHz on the 128K) and
//! converts CSW/WAV sample rates the same way, with exact rational
//! arithmetic so that long tapes do not drift.
//!
//! # Signal model
//!
//! Every format is reduced to a sequence of *segments* (a level held for a
//! duration). The EAR level changes exactly where two consecutive segments
//! have different levels; [`TapePlayer::next_edge`] reports those points and
//! [`TapePlayer::advance`] crosses them, so stepping in 1 T-state increments
//! or in one big jump gives identical results. See the crate README for the
//! TZX level rules (pulse toggling, pauses, direct recordings, 0x2B, 0x19
//! polarity flags).

#![forbid(unsafe_code)]

use std::fmt;

mod block;
mod csw;
mod describe;
mod generator;
mod player;
mod pzx;
mod reader;
mod tap;
mod tzx;
mod wav;

pub use player::{BlockSignal, PlayerPosition, TapePlayer};
pub use wav::WavOptions;

use block::{Block, TrapUnit};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapeError(pub String);

impl fmt::Display for TapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TapeError {}

impl TapeError {
    pub(crate) fn new(msg: impl Into<String>) -> Self {
        TapeError(msg.into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapeFormat {
    Tap,
    Tzx,
    Csw,
    Pzx,
    Wav,
}

/// One line of the tape browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockInfo {
    /// Short kind, e.g. "Standard", "Turbo", "Pure tone", "Pause", "Group".
    pub kind: String,
    /// Human description, e.g. `Program: "HORACE"`, `Bytes: "screen" 6912`,
    /// `Data 6914 bytes`, `Pause 1000 ms`.
    pub description: String,
    /// True for blocks that carry data bytes (they can be trap-loaded if they
    /// also use standard ROM timings).
    pub has_data: bool,
}

/// Archive information of a tape: TZX block 0x32 or the PZX `PZXT` header.
/// Several 0x32 blocks (or repeated tags) are merged; repeated fields are
/// joined with "; ". Line breaks in the file (CR) become `\n`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArchiveInfo {
    /// Full title (TZX text ID 0x00).
    pub title: Option<String>,
    /// Software house / publisher (0x01).
    pub publisher: Option<String>,
    /// Author(s) (0x02).
    pub authors: Option<String>,
    /// Year of publication (0x03).
    pub year: Option<String>,
    /// Language (0x04).
    pub language: Option<String>,
    /// Game/utility type (0x05).
    pub kind: Option<String>,
    /// Price (0x06).
    pub price: Option<String>,
    /// Protection scheme / loader (0x07).
    pub loader: Option<String>,
    /// Origin (0x08).
    pub origin: Option<String>,
    /// Comment(s) (0xFF).
    pub comments: Option<String>,
    /// Anything else, as (label, value): unknown TZX text IDs ("Info 0x09")
    /// and unknown PZX tags (the tag itself).
    pub other: Vec<(String, String)>,
}

impl ArchiveInfo {
    /// True when no field is set.
    pub fn is_empty(&self) -> bool {
        self.fields().is_empty()
    }

    /// The set fields as (label, value) pairs in a display order, e.g.
    /// `("Title", "Horace Goes Skiing")`, `("Publisher", "Melbourne House")`.
    pub fn fields(&self) -> Vec<(&str, &str)> {
        let named = [
            ("Title", &self.title),
            ("Publisher", &self.publisher),
            ("Author(s)", &self.authors),
            ("Year", &self.year),
            ("Language", &self.language),
            ("Type", &self.kind),
            ("Price", &self.price),
            ("Loader", &self.loader),
            ("Origin", &self.origin),
            ("Comments", &self.comments),
        ];
        let mut out: Vec<(&str, &str)> = named
            .iter()
            .filter_map(|(label, v)| v.as_deref().map(|v| (*label, v)))
            .collect();
        out.extend(self.other.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        out
    }

    pub(crate) fn set(&mut self, id: u8, value: String) {
        let slot = match id {
            0x00 => &mut self.title,
            0x01 => &mut self.publisher,
            0x02 => &mut self.authors,
            0x03 => &mut self.year,
            0x04 => &mut self.language,
            0x05 => &mut self.kind,
            0x06 => &mut self.price,
            0x07 => &mut self.loader,
            0x08 => &mut self.origin,
            0xFF => &mut self.comments,
            _ => {
                self.other.push((format!("Info 0x{id:02X}"), value));
                return;
            }
        };
        match slot {
            Some(old) => {
                old.push_str("; ");
                old.push_str(&value);
            }
            None => *slot = Some(value),
        }
    }
}

/// One entry of TZX block 0x33 (hardware type). See the TZX specification
/// for the type/ID tables; `info` is 0 = runs on this hardware, 1 = uses
/// its special features, 2 = runs but does not use them, 3 = does not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardwareInfo {
    pub hw_type: u8,
    pub hw_id: u8,
    pub info: u8,
}

/// A parsed tape image.
#[derive(Clone)]
pub struct Tape {
    pub format: TapeFormat,
    pub(crate) blocks: Vec<Block>,
    pub(crate) info: Vec<BlockInfo>,
    pub(crate) archive: ArchiveInfo,
    pub(crate) hardware: Vec<HardwareInfo>,
    /// Per block: the ROM-loadable unit starting at that block, if any.
    pub(crate) traps: Vec<Option<TrapUnit>>,
    /// What was odd about the file but read anyway (for the log).
    pub(crate) notes: Vec<String>,
}

impl fmt::Debug for Tape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tape")
            .field("format", &self.format)
            .field("blocks", &self.info)
            .field("archive", &self.archive)
            .finish()
    }
}

impl Tape {
    /// Parse a tape image. The format is detected from the content (TZX,
    /// CSW, PZX and RIFF/WAVE signatures); anything else that parses as a
    /// sequence of length-prefixed blocks is TAP. `name_hint` (a file name)
    /// breaks ties.
    pub fn from_bytes(data: &[u8], name_hint: &str) -> Result<Tape, TapeError> {
        let ext = name_hint
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        let hinted_tap = ext == "tap";
        let parsed = if tzx::looks_like(data) {
            tzx::parse(data)
        } else if data.starts_with(csw::SIGNATURE) {
            csw::parse(data)
        } else if data.starts_with(b"PZXT") {
            pzx::parse(data)
        } else if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WAVE" {
            wav::parse(data)
        } else {
            // No signature: a TAP file. Be lenient with a truncated last
            // block only when the name says it is a TAP.
            return tap::parse(data, hinted_tap).map_err(|e| {
                if hinted_tap {
                    e
                } else {
                    TapeError::new(format!("unrecognised tape format ({e})"))
                }
            });
        };
        match parsed {
            Ok(t) => Ok(t),
            // A TAP whose first block happens to look like a signature.
            Err(e) if hinted_tap => tap::parse(data, false).map_err(|_| e),
            Err(e) => Err(e),
        }
    }

    pub fn blocks(&self) -> &[BlockInfo] {
        &self.info
    }

    /// Archive information (TZX 0x32 blocks, PZX `PZXT` header).
    pub fn archive_info(&self) -> &ArchiveInfo {
        &self.archive
    }

    /// Hardware entries of TZX 0x33 blocks (empty for other formats).
    pub fn hardware(&self) -> &[HardwareInfo] {
        &self.hardware
    }

    /// Notes on what was odd about the file but read anyway (a TZX header
    /// with another version), for the log. Empty for a clean file.
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// The data bytes of block `index` (flag, data, checksum for ROM-style
    /// blocks) for blocks that carry bytes: TAP, TZX 0x10/0x11/0x14, the
    /// data stream of TZX 0x19 when it uses one bit per symbol, and PZX
    /// DATA. `None` for other blocks.
    pub fn block_data(&self, index: usize) -> Option<&[u8]> {
        match self.blocks.get(index)? {
            Block::Data(d) => Some(&d.data),
            Block::Gdb(g) if g.nb == 1 => Some(&g.data),
            Block::PzxData(d) => Some(&d.data),
            _ => None,
        }
    }

    /// The tape as audio: a mono PCM RIFF/WAVE file to play into a real
    /// Spectrum's EAR socket (or to load back here). Every format and
    /// block type is rendered as it plays, from a low level, ending low;
    /// see [`WavOptions`] for the rate, sample size, level and silences.
    /// Errors: options out of range, or a tape that plays for more than
    /// three hours (an endless loop).
    pub fn to_wav(&self, options: &WavOptions) -> Result<Vec<u8>, TapeError> {
        wav::render(self, options)
    }

    /// True if block `index` starts a block the ROM loader could read
    /// (what [`TapePlayer::standard_block`] would return at that block).
    pub fn is_rom_loadable(&self, index: usize) -> bool {
        matches!(self.traps.get(index), Some(Some(_)))
    }

    pub(crate) fn new(
        format: TapeFormat,
        blocks: Vec<Block>,
        info: Vec<BlockInfo>,
        archive: ArchiveInfo,
        hardware: Vec<HardwareInfo>,
    ) -> Tape {
        debug_assert_eq!(blocks.len(), info.len());
        let traps = block::find_traps(&blocks);
        Tape {
            format,
            blocks,
            info,
            archive,
            hardware,
            traps,
            notes: Vec::new(),
        }
    }

    /// Bytes of a trap unit (flag, data, checksum).
    pub(crate) fn trap_bytes(&self, unit: TrapUnit) -> &[u8] {
        match &self.blocks[unit.data_block] {
            Block::Data(d) => &d.data,
            Block::PzxData(d) => &d.data,
            _ => &[],
        }
    }
}

/// Builds a `.tap` image from the blocks a program SAVEs.
#[derive(Clone, Debug, Default)]
pub struct TapWriter {
    data: Vec<u8>,
}

impl TapWriter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Append one block: flag byte, data, checksum (as SA-BYTES sends them).
    pub fn add_block(&mut self, block: &[u8]) {
        self.data
            .extend_from_slice(&(block.len() as u16).to_le_bytes());
        self.data.extend_from_slice(block);
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }
}
