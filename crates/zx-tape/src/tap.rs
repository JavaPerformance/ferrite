//! `.tap`: a sequence of (u16 length, flag + data + checksum) blocks, played
//! with ROM timings and a 1 s pause after each block.

use crate::block::{Block, DataBlock};
use crate::describe::{info, rom_block_description};
use crate::{ArchiveInfo, Tape, TapeError, TapeFormat};

/// Pause after every TAP block.
pub(crate) const TAP_PAUSE_MS: u16 = 1000;

/// `lenient`: accept a truncated last block (its available bytes).
pub(crate) fn parse(data: &[u8], lenient: bool) -> Result<Tape, TapeError> {
    let mut blocks = Vec::new();
    let mut infos = Vec::new();
    let mut pos = 0;
    while pos < data.len() {
        if data.len() - pos < 2 {
            if lenient {
                break;
            }
            return Err(TapeError::new(format!("TAP: stray byte at offset {pos}")));
        }
        let len = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        pos += 2;
        let end = if data.len() - pos < len {
            if !lenient {
                return Err(TapeError::new(format!(
                    "TAP: block at offset {} needs {} bytes, only {} left",
                    pos - 2,
                    len,
                    data.len() - pos
                )));
            }
            data.len()
        } else {
            pos + len
        };
        let bytes = data[pos..end].to_vec();
        pos = end;
        infos.push(info("Standard", rom_block_description(&bytes), true));
        blocks.push(Block::Data(DataBlock::standard(bytes, TAP_PAUSE_MS)));
    }
    Ok(Tape::new(
        TapeFormat::Tap,
        blocks,
        infos,
        ArchiveInfo::default(),
        Vec::new(),
    ))
}
