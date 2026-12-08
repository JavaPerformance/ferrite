//! 128K bank blocks on the tape: the checks, and the boot code that pages
//! each bank in and loads its block.
//!
//! Bank blocks come after the main blocks on the tape, as headerless data
//! blocks (flag $FF; turbo blocks on a turbo `.tzx`). The BASIC loader does
//! not load them; the boot code does, after its `DI` (and, on a turbo tape,
//! after the turbo loads of the main blocks), before it decompresses
//! anything:
//!
//! 1. It switches to a stack of its own (48 bytes at the end of the boot
//!    code, which is below $C000), so BASIC's stack can be anywhere.
//! 2. Paging test: bank 0 ($7FFD = $10), keep the byte at $C000; bank 1
//!    ($11), write its complement there; bank 0, compare. Unchanged: the
//!    128K family (bank 1 keeps the complement). Changed: a 48K (or a 128K
//!    with paging locked), and the byte is put back.
//! 3. Each block, on a 128K: `OUT ($1FFD),$04` (ROM 3 on a +2A/+3; on a
//!    plain 128K/+2/Pentagon that port decodes as $7FFD, and the next OUT
//!    puts it right), `OUT ($7FFD),$10|bank`, then LD-BYTES ($0556: IX =
//!    address, DE = length, A = $FF, carry set) or the turbo loader `tload`.
//!    On a 48K the block is loaded with IX = $0000: the bytes go to the ROM
//!    and vanish (a bank block is at most 16K, so it never reaches RAM); the
//!    tape is simply read past. A failed load pages bank 0 back and stops
//!    with "R Tape loading error".
//! 4. `OUT ($7FFD),$10` (bank 0, ROM 1; nothing on a 48K), BASIC's stack
//!    back, and `DI` (LD-BYTES returns with interrupts on; IM 1 with ROM 1
//!    or 3 paged in is harmless while loading, but the paging sequence
//!    itself runs with interrupts off).
//!
//! Banks 2 and 5 are refused: on the 128K they are always paged at $8000
//! and $4000 (main RAM). Bank 0 is the RAM at $C000 itself (128K only); it
//! must not overlap a main block there.

use crate::tape::BlockLayout;

/// The lowest address of a bank block, and the end of the boot code (and
/// of its stack) when there are bank blocks.
pub(crate) const BANK_BASE: u32 = 0xC000;

/// A block loaded into a 128K RAM bank by the boot code, stored on the tape
/// as it is (never compressed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BankBlock {
    pub name: String,
    /// RAM bank 0-7 (not 2 or 5).
    pub bank: u8,
    /// Where it goes while the bank is paged at $C000 ($C000-$FFFF).
    pub addr: u16,
    pub data: Vec<u8>,
}

/// Why `bank` cannot hold a bank block (`None`: it can).
pub(crate) fn bad_bank(bank: u8) -> Option<String> {
    match bank {
        2 | 5 => Some(format!(
            "bank {bank} is always paged in at {} on the 128K (main RAM): use a main block there",
            if bank == 2 { "$8000" } else { "$4000" }
        )),
        0..=7 => None,
        _ => Some(format!("there is no bank {bank} (0-7)")),
    }
}

/// Check the bank blocks against each other and against the main blocks
/// (bank 0 is the RAM at $C000).
pub(crate) fn check(banks: &[BankBlock], main: &[BlockLayout], extent: impl Fn(&BlockLayout) -> (u32, u32)) -> Result<(), String> {
    for (i, b) in banks.iter().enumerate() {
        let (s, e) = (b.addr as u32, b.addr as u32 + b.data.len() as u32);
        if let Some(why) = bad_bank(b.bank) {
            return Err(format!("bank block '{}': {why}", b.name));
        }
        if b.data.is_empty() {
            return Err(format!("bank block '{}' is empty", b.name));
        }
        if s < BANK_BASE || e > 0x10000 {
            return Err(format!(
                "bank block '{}' ({s:04X}, {} bytes) must lie in $C000-$FFFF, where the bank is paged in",
                b.name,
                b.data.len()
            ));
        }
        for o in &banks[..i] {
            let (os, oe) = (o.addr as u32, o.addr as u32 + o.data.len() as u32);
            if o.bank == b.bank && s < oe && os < e {
                return Err(format!("bank blocks '{}' and '{}' overlap in bank {}", o.name, b.name, b.bank));
            }
        }
        if b.bank == 0
            && let Some(m) = main.iter().find(|m| {
                let (ms, me) = extent(m);
                s < me && ms < e
            })
        {
            return Err(format!("bank 0 block '{}' overlaps block '{}' (bank 0 is the RAM at $C000)", b.name, m.name));
        }
    }
    Ok(())
}

/// The boot code's bank section: the paging test, a `call bkload` per
/// block, bank 0 back and BASIC's stack back. Empty without bank blocks.
pub(crate) fn loads_source(banks: &[BankBlock]) -> String {
    if banks.is_empty() {
        return String::new();
    }
    let mut s = String::from(
        "; 128K bank blocks: does paging work (128K family) or not (48K)?\n\
         \x20       ld (bk_sp),sp           ; a stack of its own below $C000\n\
         \x20       ld sp,bk_stack\n\
         \x20       ld bc,$7FFD\n\
         \x20       ld a,$10                ; bank 0, ROM 1\n\
         \x20       out (c),a\n\
         \x20       ld hl,$C000\n\
         \x20       ld e,(hl)               ; bank 0's byte\n\
         \x20       inc a                   ; bank 1\n\
         \x20       out (c),a\n\
         \x20       ld a,e\n\
         \x20       cpl\n\
         \x20       ld (hl),a               ; its complement into bank 1\n\
         \x20       ld a,$10\n\
         \x20       out (c),a               ; bank 0 again\n\
         \x20       ld a,(hl)\n\
         \x20       sub e                   ; 0: unchanged, a 128K\n\
         \x20       jr z,bk_found\n\
         \x20       ld (hl),e               ; a 48K: the byte back\n\
         bk_found:\n\
         \x20       ld (bk_48),a            ; 0 on a 128K\n",
    );
    for b in banks {
        s += &format!(
            "        ld a,{}\n        ld ix,{}\n        ld de,{}\n        call bkload\n",
            b.bank,
            b.addr,
            b.data.len()
        );
    }
    s += "        ld bc,$7FFD\n\
          \x20       ld a,$10\n\
          \x20       out (c),a               ; bank 0, ROM 1 (nothing on a 48K)\n\
          \x20       ld sp,(bk_sp)\n\
          \x20       di                      ; LD-BYTES returns with EI\n";
    s
}

/// `bkload` (A = bank, IX = address, DE = length), `bkfail`, the paging
/// flag and the stack. `turbo`: load with `tload` and fail through `tfail`.
/// Empty without bank blocks.
pub(crate) fn routines_source(banks: &[BankBlock], turbo: bool) -> String {
    if banks.is_empty() {
        return String::new();
    }
    let mut s = String::from(
        "; Load the next tape block into bank A at IX (DE bytes) on a 128K;\n\
         ; on a 48K read it past (into the ROM, where the bytes vanish).\n\
         bkload: di\n\
         \x20       ld l,a\n\
         \x20       ld a,(bk_48)\n\
         \x20       or a\n\
         \x20       jr z,bk_page\n\
         \x20       ld ix,0                 ; a 48K: into the ROM\n\
         \x20       jr bk_read\n\
         bk_page:\n\
         \x20       ld bc,$1FFD             ; ROM 3 on a +2A/+3 (a 128K takes\n\
         \x20       ld a,4                  ; it as $7FFD until the next OUT)\n\
         \x20       out (c),a\n\
         \x20       ld b,$7F\n\
         \x20       ld a,l\n\
         \x20       or $10                  ; the bank, ROM 1\n\
         \x20       out (c),a\n\
         bk_read:\n",
    );
    if turbo {
        s += "        call tload\n\
              \x20       ret c\n\
              bkfail: ld bc,$7FFD\n\
              \x20       ld a,$10\n\
              \x20       out (c),a               ; bank 0 back\n\
              \x20       jp tfail\n";
    } else {
        s += "        ld a,$FF                ; flag $FF; carry set: LOAD\n\
              \x20       scf\n\
              \x20       call $0556              ; LD-BYTES (border back, EI)\n\
              \x20       ret c\n\
              bkfail: ld bc,$7FFD\n\
              \x20       ld a,$10\n\
              \x20       out (c),a               ; bank 0 back\n\
              \x20       ei\n\
              \x20       rst 8\n\
              \x20       db $1A                  ; R Tape loading error\n";
    }
    s += "bk_48:  db 0\n\
          bk_sp:  dw 0\n\
          \x20       ds 48                   ; the stack while banks are paged\n\
          bk_stack:\n";
    s
}
