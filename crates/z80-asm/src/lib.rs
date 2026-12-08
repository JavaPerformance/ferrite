//! Z80 assembler for the built-in editor: Pasmo/sjasmplus-style syntax,
//! every documented and undocumented instruction, output straight into
//! memory or as a .tap with a BASIC loader.
//!
//! ```
//! let asm = z80_asm::assemble("  org $8000\nstart: ld a,2\n  out ($fe),a\n  ret\n  end start").unwrap();
//! assert_eq!(asm.chunks, vec![(0x8000, vec![0x3E, 0x02, 0xD3, 0xFE, 0xC9])]);
//! assert_eq!(asm.entry, Some(0x8000));
//! ```
//!
//! See README.md for the syntax reference.

#![forbid(unsafe_code)]

mod asm;
mod encode;
mod expr;
mod lex;
mod parse;
mod tap;
/// Lines as the assembler reads them, for tools (the language service).
pub mod tooling;

use std::fmt;

/// The result of a successful assembly.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Assembly {
    /// Contiguous runs of output, in address order.
    pub chunks: Vec<(u16, Vec<u8>)>,
    /// Entry point from `END addr` or `ENT`.
    pub entry: Option<u16>,
    /// All labels and EQU symbols (local labels as `global.local`), sorted
    /// by name.
    pub symbols: Vec<(String, u16)>,
    /// One entry per source line.
    pub listing: Vec<ListingLine>,
    /// Output of `BANK n` sections: (bank, address, bytes) runs, by bank
    /// then address (addresses $C000-$FFFF, where the bank is paged in).
    /// Empty without `BANK`.
    pub banks: Vec<(u8, u16, Vec<u8>)>,
}

/// One source line of the listing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListingLine {
    /// 1-based line number.
    pub line: usize,
    /// Address of the line's first byte (or the current address when the
    /// line produced no bytes).
    pub address: u16,
    /// The bytes this line produced.
    pub bytes: Vec<u8>,
    /// The source text.
    pub source: String,
    /// The 128K RAM bank the line's bytes went into (`BANK n`); `None`:
    /// main memory.
    pub bank: Option<u8>,
}

/// An assembly error. Line and column are 1-based; the column counts
/// characters (a tab is one column).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsmError {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl fmt::Display for AsmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for AsmError {}

/// Assemble `source`. On failure returns every error (sorted by line and
/// column), not just the first. `INCBIN` fails without a file loader: use
/// [`assemble_with`].
pub fn assemble(source: &str) -> Result<Assembly, Vec<AsmError>> {
    assemble_with(source, &|_| None)
}

/// Assemble `source`, loading `INCBIN` files through `include` (called
/// once per file name; `None` reports "cannot read file").
pub fn assemble_with(source: &str, include: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Assembly, Vec<AsmError>> {
    asm::assemble(source, include)
}

impl Assembly {
    /// A .tap file: a BASIC loader (`CLEAR` below the code,
    /// `LOAD ""CODE` per block, `RANDOMIZE USR entry`, auto-running at
    /// line 10) followed by one CODE block per chunk. `name` (up to 10
    /// characters) is used for every header. Without an `END`/`ENT` entry
    /// point the address of the first assembled byte is called.
    pub fn to_tap(&self, name: &str) -> Vec<u8> {
        tap::to_tap(self, name)
    }

    /// The assembled byte at `addr`, if any.
    pub fn bytes_at(&self, addr: u16) -> Option<u8> {
        self.chunks.iter().find_map(|(start, data)| {
            let off = addr.wrapping_sub(*start) as usize;
            (addr >= *start && off < data.len()).then(|| data[off])
        })
    }

    /// The value of a symbol (`global.local` for local labels).
    pub fn symbol(&self, name: &str) -> Option<u16> {
        self.symbols.binary_search_by(|(n, _)| n.as_str().cmp(name)).ok().map(|i| self.symbols[i].1)
    }
}
