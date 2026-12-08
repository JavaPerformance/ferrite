//! CSW ("Compressed Square Wave") v1 and v2, and the RLE / Z-RLE pulse
//! streams they share with TZX block 0x18.

use crate::block::{Block, RleBlock};
use crate::describe::{info, seconds};
use crate::reader::{le16, le32};
use crate::{ArchiveInfo, Tape, TapeError, TapeFormat};

pub(crate) const SIGNATURE: &[u8] = b"Compressed Square Wave\x1a";

/// Upper bound for decompressed Z-RLE data (guards against zip bombs).
const MAX_INFLATED: usize = 256 << 20;

/// Decode CSW pulse data. `compression`: 1 = RLE, 2 = Z-RLE (zlib).
pub(crate) fn decode_pulses(
    data: &[u8],
    compression: u8,
    what: &str,
) -> Result<Vec<u32>, TapeError> {
    let inflated;
    let rle: &[u8] = match compression {
        1 => data,
        2 => {
            inflated = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, MAX_INFLATED)
                .map_err(|e| {
                    TapeError::new(format!(
                        "{what}: Z-RLE data does not inflate ({:?})",
                        e.status
                    ))
                })?;
            &inflated
        }
        c => {
            return Err(TapeError::new(format!(
                "{what}: unknown compression type {c}"
            )));
        }
    };
    let mut pulses = Vec::with_capacity(rle.len());
    let mut i = 0;
    while i < rle.len() {
        let b = rle[i];
        i += 1;
        if b != 0 {
            pulses.push(b as u32);
        } else if rle.len() - i >= 4 {
            pulses.push(le32(&rle[i..]));
            i += 4;
        } else {
            // A truncated long pulse at the very end: ignore it.
            break;
        }
    }
    Ok(pulses)
}

pub(crate) fn parse(data: &[u8]) -> Result<Tape, TapeError> {
    let err = |m: &str| TapeError::new(format!("CSW: {m}"));
    if data.len() < 0x20 {
        return Err(err("file too short"));
    }
    let major = data[0x17];
    let minor = data[0x18];
    let (rate, compression, flags, body) = match major {
        1 => (
            le16(&data[0x19..]) as u32,
            data[0x1B],
            data[0x1C],
            &data[0x20..],
        ),
        2 => {
            if data.len() < 0x34 {
                return Err(err("v2 header truncated"));
            }
            let ext = data[0x23] as usize;
            if data.len() < 0x34 + ext {
                return Err(err("v2 header extension truncated"));
            }
            (
                le32(&data[0x19..]),
                data[0x21],
                data[0x22],
                &data[0x34 + ext..],
            )
        }
        v => return Err(err(&format!("unsupported version {v}.{minor}"))),
    };
    if rate == 0 {
        return Err(err("sample rate is 0"));
    }
    if major == 1 && compression != 1 {
        return Err(err(&format!("v1 file with compression type {compression}")));
    }
    let pulses = decode_pulses(body, compression, "CSW")?;
    let total: u64 = pulses.iter().map(|&p| p as u64).sum();
    let description = format!(
        "v{major}.{minor}, {} Hz, {} pulses, {}",
        rate,
        pulses.len(),
        seconds(total, rate)
    );
    let block = Block::Rle(RleBlock {
        rate,
        pause_ms: 0,
        initial: Some(flags & 1 != 0),
        pulses,
    });
    Ok(Tape::new(
        TapeFormat::Csw,
        vec![block],
        vec![info("CSW recording", description, false)],
        ArchiveInfo::default(),
        Vec::new(),
    ))
}
