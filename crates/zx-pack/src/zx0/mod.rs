//! ZX0 compression (Einar Saukas' LZ77/LZSS format for 8-bit machines),
//! written from the format description.
//!
//! # The bit stream
//!
//! A compressed stream mixes whole bytes (literals, offset low bytes) with
//! single bits. Bits are read most significant first from "bit bytes"; a
//! new bit byte is taken from the stream, at the current position, when
//! the previous one is used up. There are three kinds of block:
//!
//! ```text
//! literal              0  Elias(length)  byte[1] ... byte[length]
//! copy, last offset    0  Elias(length)
//! copy, new offset     1  Elias(MSB+1)  LSB  Elias(length-1)
//! ```
//!
//! * One bit tells the blocks apart: a literal is never followed by a
//!   literal, and "last offset" may only follow a literal. After a literal,
//!   0 = last offset; after a copy, 0 = literal; 1 is always a new offset.
//!   The first block is a literal and has no leading bit.
//! * Numbers use *interlaced* Elias gamma: for `v = 1 b(k-1) ... b0` the
//!   code is `0 b(k-1) 0 b(k-2) ... 0 b0 1` (each data bit after a
//!   "continue" 0, a final "stop" 1). 1 is the single bit `1`.
//! * Offsets 1..=32640: `MSB = (offset-1) / 128` and the low 7 bits go into
//!   the top of the LSB byte, stored as `127 - (offset-1) % 128`. Bit 0 of
//!   the LSB byte is the first bit of the following `Elias(length-1)`.
//! * The last offset starts as 1. The stream ends with a new-offset block
//!   whose `MSB+1` is 256 (no LSB byte follows).
//! * Version 2 (the default) stores the data bits of `Elias(MSB+1)`
//!   inverted, so a Z80 decoder can build the negative offset directly.
//!   The "classic" version 1 format stores them as they are.
//! * Backwards streams are decompressed from the last byte down: the data
//!   is compressed reversed and the stream is stored reversed. Their Elias
//!   "continue"/"stop" flags are inverted (1 = continue), the `MSB+1` data
//!   bits are not inverted, and the LSB holds `(offset-1) % 128` directly.
//!
//! Empty input compresses to an empty stream (ZX0 cannot express zero
//! bytes); [`decompress`] maps an empty stream back to empty output.

mod optimal;
mod quick;

use std::fmt;

/// Largest offset the format can express.
pub const MAX_OFFSET: usize = 32640;
/// Window of the quick mode.
pub const QUICK_WINDOW: usize = 2176;
/// Longest block the Z80 routines handle (BC is 16 bits).
pub const MAX_LENGTH: usize = 65535;

/// Compression options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Compress backwards (decompressed from the last byte down; see the
    /// module documentation).
    pub backwards: bool,
    /// The "classic" version 1 stream format (forward only; backwards
    /// streams are the same in both versions).
    pub classic: bool,
    /// Fast, non-optimal parsing (greedy, small window): for quick turn
    /// rounds while developing. Same format.
    pub quick: bool,
    /// Largest match offset considered, at most [`MAX_OFFSET`]. Smaller
    /// windows compress faster and a little worse.
    pub window: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options { backwards: false, classic: false, quick: false, window: MAX_OFFSET }
    }
}

impl Options {
    pub fn backwards() -> Self {
        Options { backwards: true, ..Default::default() }
    }

    pub fn quick() -> Self {
        Options { quick: true, ..Default::default() }
    }
}

/// A compressed stream and its in-place margin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compressed {
    pub data: Vec<u8>,
    /// In-place decompression margin. Forward: the compressed data may
    /// overlap the output if its last byte is at least `delta` bytes above
    /// the output's last byte. Backwards: if its first byte is at least
    /// `delta` bytes below the output's first byte.
    pub delta: usize,
}

/// A corrupt stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The stream ended before its end marker.
    Truncated,
    /// A copy reaches back before the start of the output.
    BadOffset { offset: usize, position: usize },
    /// An Elias gamma number is too long.
    BadNumber,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Truncated => write!(f, "ZX0 stream truncated"),
            Error::BadOffset { offset, position } => {
                write!(f, "ZX0 copy from offset {offset} at output position {position}")
            }
            Error::BadNumber => write!(f, "ZX0 stream has an over-long Elias gamma number"),
        }
    }
}

impl std::error::Error for Error {}

/// One block of a parse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Block {
    Literal(usize),
    /// Copy from the last offset.
    Rep(usize),
    /// Copy from a new offset.
    Match { offset: usize, len: usize },
}

/// Bits of the interlaced Elias gamma code of `v` (>= 1).
#[inline]
pub(crate) fn elias_bits(v: usize) -> u32 {
    2 * (usize::BITS - 1 - v.leading_zeros()) + 1
}

/// Bits of a new-offset block apart from `Elias(length-1)`: the flag, the
/// MSB code and the 7 offset bits of the LSB byte.
#[inline]
pub(crate) fn offset_bits(offset: usize) -> u32 {
    1 + elias_bits((offset - 1) / 128 + 1) + 7
}

/// Compress with the default options (optimal, forward, version 2).
pub fn compress(input: &[u8]) -> Vec<u8> {
    compress_with(input, &Options::default()).data
}

/// Compress with `opts`, also returning the in-place margin.
pub fn compress_with(input: &[u8], opts: &Options) -> Compressed {
    if input.is_empty() {
        return Compressed { data: Vec::new(), delta: 0 };
    }
    let window = opts.window.clamp(1, MAX_OFFSET);
    let reversed: Vec<u8>;
    let data = if opts.backwards {
        reversed = input.iter().rev().copied().collect();
        &reversed[..]
    } else {
        input
    };
    let blocks = if opts.quick {
        quick::parse(data, window.min(QUICK_WINDOW))
    } else {
        optimal::parse(data, &optimal::Params::for_window(window))
    };
    let mut stream = emit(data, &blocks, opts.backwards, opts.classic);
    // The margin, measured on the stream in decoding order.
    let delta = decode(&stream, opts.backwards, opts.classic, None).map(|d| d.delta).unwrap_or(0);
    if opts.backwards {
        stream.reverse();
    }
    Compressed { data: stream, delta }
}

/// Decompress a forward version 2 stream.
pub fn decompress(data: &[u8]) -> Result<Vec<u8>, Error> {
    decompress_with(data, &Options::default())
}

/// Decompress a stream made with `opts` (only `backwards` and `classic`
/// matter).
pub fn decompress_with(data: &[u8], opts: &Options) -> Result<Vec<u8>, Error> {
    if data.is_empty() {
        return Ok(Vec::new());
    }
    if opts.backwards {
        let rev: Vec<u8> = data.iter().rev().copied().collect();
        let mut out = decode(&rev, true, opts.classic, None)?.output;
        out.reverse();
        Ok(out)
    } else {
        Ok(decode(data, false, opts.classic, None)?.output)
    }
}

/// The blocks of a compressed stream (in decoding order), for statistics.
pub fn block_stats(data: &[u8], opts: &Options) -> Result<BlockStats, Error> {
    let mut blocks = Vec::new();
    if data.is_empty() {
        return Ok(BlockStats::default());
    }
    if opts.backwards {
        let rev: Vec<u8> = data.iter().rev().copied().collect();
        decode(&rev, true, opts.classic, Some(&mut blocks))?;
    } else {
        decode(data, false, opts.classic, Some(&mut blocks))?;
    }
    let mut s = BlockStats::default();
    for b in blocks {
        match b {
            Block::Literal(n) => {
                s.literals += 1;
                s.literal_bytes += n;
            }
            Block::Rep(n) => {
                s.reps += 1;
                s.rep_bytes += n;
            }
            Block::Match { len, .. } => {
                s.matches += 1;
                s.match_bytes += len;
            }
        }
    }
    Ok(s)
}

/// Block counts of a stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlockStats {
    pub literals: usize,
    pub literal_bytes: usize,
    /// Copies from the last offset.
    pub reps: usize,
    pub rep_bytes: usize,
    /// Copies from a new offset.
    pub matches: usize,
    pub match_bytes: usize,
}

// ---------------------------------------------------------------- writing

struct BitWriter {
    out: Vec<u8>,
    bit_byte: usize,
    mask: u8,
    /// The next bit goes into bit 0 of the last byte written (the LSB).
    backtrack: bool,
}

impl BitWriter {
    fn bit(&mut self, b: bool) {
        if self.backtrack {
            if b {
                *self.out.last_mut().unwrap() |= 1;
            }
            self.backtrack = false;
            return;
        }
        if self.mask == 0 {
            self.mask = 0x80;
            self.bit_byte = self.out.len();
            self.out.push(0);
        }
        if b {
            self.out[self.bit_byte] |= self.mask;
        }
        self.mask >>= 1;
    }

    fn elias(&mut self, v: usize, backwards: bool, invert: bool) {
        let top = usize::BITS - 1 - v.leading_zeros();
        for i in (0..top).rev() {
            self.bit(backwards);
            self.bit(((v >> i) & 1 != 0) != invert);
        }
        self.bit(!backwards);
    }
}

/// The stream for `blocks` over `data`, in decoding order.
pub(crate) fn emit(data: &[u8], blocks: &[Block], backwards: bool, classic: bool) -> Vec<u8> {
    let invert = !classic && !backwards;
    let mut w = BitWriter { out: Vec::with_capacity(data.len() / 2 + 16), bit_byte: 0, mask: 0, backtrack: false };
    let mut pos = 0;
    for (k, b) in blocks.iter().enumerate() {
        match *b {
            Block::Literal(len) => {
                if k > 0 {
                    w.bit(false);
                }
                w.elias(len, backwards, false);
                w.out.extend_from_slice(&data[pos..pos + len]);
                pos += len;
            }
            Block::Rep(len) => {
                w.bit(false);
                w.elias(len, backwards, false);
                pos += len;
            }
            Block::Match { offset, len } => {
                w.bit(true);
                w.elias((offset - 1) / 128 + 1, backwards, invert);
                let low = (offset - 1) % 128;
                w.out.push(if backwards { (low << 1) as u8 } else { ((127 - low) << 1) as u8 });
                w.backtrack = true;
                w.elias(len - 1, backwards, false);
                pos += len;
            }
        }
    }
    debug_assert_eq!(pos, data.len());
    w.bit(true);
    w.elias(256, backwards, invert);
    w.out
}

// ---------------------------------------------------------------- reading

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bits: u8,
    mask: u8,
    last: u8,
    backtrack: bool,
}

impl BitReader<'_> {
    fn byte(&mut self) -> Result<u8, Error> {
        let b = *self.data.get(self.pos).ok_or(Error::Truncated)?;
        self.pos += 1;
        self.last = b;
        Ok(b)
    }

    fn bit(&mut self) -> Result<bool, Error> {
        if self.backtrack {
            self.backtrack = false;
            return Ok(self.last & 1 != 0);
        }
        if self.mask == 0 {
            self.bits = self.byte()?;
            self.mask = 0x80;
        }
        let b = self.bits & self.mask != 0;
        self.mask >>= 1;
        Ok(b)
    }

    fn elias(&mut self, backwards: bool, invert: bool, limit: usize) -> Result<usize, Error> {
        let mut v = 1usize;
        while self.bit()? == backwards {
            v = v << 1 | (self.bit()? != invert) as usize;
            if v > limit {
                return Err(Error::BadNumber);
            }
        }
        Ok(v)
    }
}

pub(crate) struct Decoded {
    pub output: Vec<u8>,
    pub delta: usize,
}

/// Decode a stream given in decoding order (backwards streams already
/// reversed; the output is then reversed too). Optionally records blocks.
pub(crate) fn decode(
    data: &[u8],
    backwards: bool,
    classic: bool,
    mut blocks: Option<&mut Vec<Block>>,
) -> Result<Decoded, Error> {
    let invert = !classic && !backwards;
    let mut r = BitReader { data, pos: 0, bits: 0, mask: 0, last: 0, backtrack: false };
    let mut out: Vec<u8> = Vec::with_capacity(data.len() * 2);
    let mut last_offset = 1usize;
    // Largest (output index + 1 - input bytes consumed) over all writes.
    let mut excess: isize = isize::MIN;
    let mut note = |out_len: usize, consumed: usize| {
        excess = excess.max(out_len as isize - consumed as isize);
    };
    let limit = usize::MAX >> 2;
    #[derive(PartialEq)]
    enum Next {
        Literal,
        Rep,
        New,
    }
    let mut next = Next::Literal;
    loop {
        match next {
            Next::Literal => {
                let len = r.elias(backwards, false, limit)?;
                for _ in 0..len {
                    let b = r.byte()?;
                    out.push(b);
                    note(out.len(), r.pos);
                }
                if let Some(bl) = blocks.as_deref_mut() {
                    bl.push(Block::Literal(len));
                }
                next = if r.bit()? { Next::New } else { Next::Rep };
            }
            Next::Rep | Next::New => {
                let (offset, len) = if next == Next::Rep {
                    (last_offset, r.elias(backwards, false, limit)?)
                } else {
                    let msb = r.elias(backwards, invert, 256)?;
                    if msb == 256 {
                        break;
                    }
                    let lsb = r.byte()? as usize;
                    let offset = if backwards { (msb - 1) * 128 + (lsb >> 1) + 1 } else { msb * 128 - (lsb >> 1) };
                    r.backtrack = true;
                    (offset, r.elias(backwards, false, limit)? + 1)
                };
                if offset > out.len() {
                    return Err(Error::BadOffset { offset, position: out.len() });
                }
                for _ in 0..len {
                    let b = out[out.len() - offset];
                    out.push(b);
                    note(out.len(), r.pos);
                }
                if let Some(bl) = blocks.as_deref_mut() {
                    bl.push(if next == Next::Rep { Block::Rep(len) } else { Block::Match { offset, len } });
                }
                last_offset = offset;
                next = if r.bit()? { Next::New } else { Next::Literal };
            }
        }
    }
    let n = out.len() as isize;
    let c = r.pos as isize;
    let delta = (excess + c - n).max(0) as usize;
    Ok(Decoded { output: out, delta })
}

/// Total cost in bits of a parse (the stream is `ceil(bits / 8)` bytes).
#[cfg(test)]
pub(crate) fn parse_bits(blocks: &[Block]) -> u64 {
    let mut bits = 0u64;
    for (k, b) in blocks.iter().enumerate() {
        bits += match *b {
            Block::Literal(n) => (k > 0) as u64 + elias_bits(n) as u64 + 8 * n as u64,
            Block::Rep(n) => 1 + elias_bits(n) as u64,
            Block::Match { offset, len } => offset_bits(offset) as u64 + elias_bits(len - 1) as u64,
        };
    }
    bits + 1 + elias_bits(256) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elias_codes() {
        // 1 = "1", 2 = "0 0 1", 3 = "0 1 1", 4 = "0 0 0 0 1".
        let mut w = BitWriter { out: vec![], bit_byte: 0, mask: 0, backtrack: false };
        for v in [1, 2, 3, 4] {
            w.elias(v, false, false);
        }
        // 1 001 011 00001 + padding
        assert_eq!(w.out, vec![0b1001_0110, 0b0001_0000]);
        assert_eq!(elias_bits(1), 1);
        assert_eq!(elias_bits(3), 3);
        assert_eq!(elias_bits(256), 17);
    }

    #[test]
    fn tiny_stream_by_hand() {
        // "AAAA": literal 1 'A', then copy from the last offset (1), 3 bytes.
        let blocks = [Block::Literal(1), Block::Rep(3)];
        let s = emit(b"AAAA", &blocks, false, false);
        // bits: Elias(1)=1 | 0 | Elias(3)=011 | end: 1, Elias(256) inverted:
        // eight "0 1" pairs then 1.
        assert_eq!(decode(&s, false, false, None).unwrap().output, b"AAAA");
        assert_eq!(s.len() as u64, parse_bits(&blocks).div_ceil(8));
    }
}
