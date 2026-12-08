//! S7c: the reassembly proof. The listing goes through the project's
//! assembler (`crates/z80-asm`) and every byte from $4000 to $FFFF is
//! compared with the memory image it was made from.

use serde::{Deserialize, Serialize};

/// One byte that differs: (address, the image's, the assembly's; `None`
/// when the assembly has no byte there).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diff {
    pub addr: u16,
    pub want: u8,
    pub got: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Proof {
    /// Bytes compared ($4000-$FFFF: 49152).
    pub compared: u32,
    pub identical: bool,
    /// The first differences (at most 64) and how many there are.
    pub diffs: Vec<Diff>,
    pub diff_count: u32,
    /// Assembler errors ("line:col: message"), when it did not assemble.
    pub errors: Vec<String>,
    pub lines: usize,
    pub ms: u64,
}

impl Proof {
    /// "byte-identical: 49152 bytes, 12034 lines, assembled in 41 ms".
    pub fn summary(&self) -> String {
        if !self.errors.is_empty() {
            format!("does not assemble: {} errors, the first {}", self.errors.len(), self.errors[0])
        } else if self.identical {
            format!("byte-identical: {} bytes compared, {} lines, assembled in {} ms", self.compared, self.lines, self.ms)
        } else {
            let first = self.diffs.first().map(|d| format!("${:04X}", d.addr)).unwrap_or_default();
            format!("{} bytes differ (the first at {first})", self.diff_count)
        }
    }
}

/// Reassemble `text` and compare with `image` (64K) over $4000-$FFFF.
pub fn verify(text: &str, image: &[u8]) -> Proof {
    let t0 = std::time::Instant::now();
    let lines = text.lines().count();
    let asm = match z80_asm::assemble(text) {
        Ok(a) => a,
        Err(e) => {
            return Proof { errors: e.iter().map(|e| e.to_string()).collect(), lines, ms: t0.elapsed().as_millis() as u64, ..Default::default() };
        }
    };
    let mut got: Vec<Option<u8>> = vec![None; 65536];
    for (start, bytes) in &asm.chunks {
        for (i, b) in bytes.iter().enumerate() {
            let a = *start as usize + i;
            if a < 65536 {
                got[a] = Some(*b);
            }
        }
    }
    let mut p = Proof { compared: 0xC000, lines, ..Default::default() };
    for a in 0x4000..0x10000usize {
        if got[a] != Some(image[a]) {
            p.diff_count += 1;
            if p.diffs.len() < 64 {
                p.diffs.push(Diff { addr: a as u16, want: image[a], got: got[a] });
            }
        }
    }
    // Nothing outside the range either.
    for (a, g) in got.iter().enumerate().take(0x4000) {
        if g.is_some() {
            p.diff_count += 1;
            if p.diffs.len() < 64 {
                p.diffs.push(Diff { addr: a as u16, want: 0, got: *g });
            }
        }
    }
    p.identical = p.diff_count == 0;
    p.ms = t0.elapsed().as_millis() as u64;
    p
}
