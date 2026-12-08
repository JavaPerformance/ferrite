//! Resources for the Game Kit's `bk_load` (games/kit/bank.asm): data placed
//! in 128K RAM banks or in main RAM, and the table the Kit reads them by.
//!
//! ```
//! use zx_pack::banks::{layout, Place, Resource};
//! let res = [
//!     Resource::new("title", &[0u8; 6912], true, Place::Main),
//!     Resource::new("level1", &[1u8; 3000], true, Place::AnyBank),
//!     Resource::new("music", &[2u8; 9000], false, Place::Bank(4)),
//! ];
//! let l = layout(&res, &[1, 3, 4, 6], "res_").unwrap();
//! // l.asm: assembler source with RES_COUNT, RES_TITLE..., BK_RES and the
//! // main-RAM data; l.banks: each bank's image from $C000 (bank blocks for
//! // the manifest: `[[block]] file = "bank1.bin" bank = 1`).
//! assert_eq!(l.banks.iter().map(|(b, _)| *b).collect::<Vec<_>>(), [1, 3, 4, 6]);
//! ```
//!
//! # Placement
//!
//! * `pack: true` stores the data ZX0-compressed ([`zx0::compress`],
//!   forward, version 2, as the Kit's `bk_dzx0` reads it); data that does
//!   not shrink is stored as it is (flag bit 0 clear).
//! * Bank resources are packed one after another from $C000 in their bank,
//!   16384 bytes a bank: first every `Place::Bank(n)` resource (in resource
//!   order), then every `Place::AnyBank` one in the first of `banks` (in the
//!   order given) with room. An error names the resource that does not fit.
//!   `Bank(n)` must be one of `banks`. Banks 2 and 5 are refused (always
//!   paged at $8000 / $4000 on the 128K); bank 0 is the RAM at $C000.
//! * Main-RAM resources go into the assembler source, wherever the including
//!   file puts it.
//! * [`ResourceLayout::banks`] has every bank of `banks`, in that order, with
//!   the bytes used (possibly none: an empty bank block is left out of the
//!   tape by the manifest build).
//!
//! # The table (`asm`, crates/z80-asm syntax)
//!
//! ```text
//! RES_COUNT equ 3                 ; <PREFIX>COUNT: number of resources
//! RES_TITLE equ 0                 ; <PREFIX><NAME>: index of each resource
//! RES_LEVEL1 equ 1                ;   (name upper-cased; other than letters,
//! RES_MUSIC equ 2                 ;   digits and _ become _)
//! BK_RES:                         ; 6 bytes per resource, in resource order
//!         db $FF                  ; bank (0-7; $FF = main RAM)
//!         dw res_title            ; source address (main RAM: its label)
//!         dw 85                   ; stored length (the packed length if packed)
//!         db 1                    ; flags: bit 0 = ZX0-packed
//!         db 1
//!         dw $C000
//!         ...
//! res_title:                      ; main-RAM data: <prefix><name>, the prefix
//!         db $00,$00,...          ; as given and the name in lower case,
//!                                 ; 16 bytes a line
//! ```
//!
//! The prefix must start with a letter or `_` and hold only letters, digits
//! and `_`; every generated name (the `equ`s, `BK_RES`, the labels) must be
//! distinct.

use std::collections::HashSet;

use crate::zx0;

/// Bytes in a bank.
pub const BANK_SIZE: usize = 16384;
/// Where a bank is paged in.
pub const BANK_ADDR: u16 = 0xC000;
/// The table's bank byte for a main-RAM resource.
pub const MAIN_RAM: u8 = 0xFF;
/// Flag bit 0: the stored bytes are ZX0 (forward, v2).
pub const FLAG_ZX0: u8 = 0x01;
/// Bytes per table entry.
pub const ENTRY_BYTES: usize = 6;
/// The table's label.
pub const TABLE_LABEL: &str = "BK_RES";

/// Where a resource goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Main RAM: its bytes are in the generated source.
    Main,
    /// This RAM bank (must be one of the banks given to [`layout`]).
    Bank(u8),
    /// The first of the given banks with room.
    AnyBank,
}

/// One resource.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    pub name: String,
    pub data: Vec<u8>,
    /// Store it ZX0-compressed ([`zx0::compress`], forward), if it shrinks.
    pub pack: bool,
    pub place: Place,
}

impl Resource {
    pub fn new(name: &str, data: &[u8], pack: bool, place: Place) -> Resource {
        Resource { name: name.to_string(), data: data.to_vec(), pack, place }
    }
}

/// Where a resource's stored bytes are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddrOrLabel {
    /// In a bank, at this address while the bank is paged in ($C000-$FFFF).
    Addr(u16),
    /// In main RAM, at this label of the generated source.
    Label(String),
}

/// One resource as placed (one table entry).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// Its index's name in the source (`<PREFIX><NAME>`).
    pub symbol: String,
    /// The bank, `None` for main RAM.
    pub bank: Option<u8>,
    pub addr_or_label: AddrOrLabel,
    /// Bytes stored (the packed length when packed).
    pub stored: usize,
    /// Bytes unpacked.
    pub raw: usize,
    pub packed: bool,
}

/// The result of [`layout`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceLayout {
    /// One per resource, in resource order (= table order).
    pub entries: Vec<Entry>,
    /// Each bank given, in that order: its image from $C000 (the bytes
    /// used; empty if nothing went there).
    pub banks: Vec<(u8, Vec<u8>)>,
    /// Assembler source: the index `equ`s, the table at `BK_RES` and the
    /// main-RAM resources' bytes.
    pub asm: String,
}

impl ResourceLayout {
    /// The image of `bank`, if it is one of the banks given.
    pub fn bank(&self, bank: u8) -> Option<&[u8]> {
        self.banks.iter().find(|(b, _)| *b == bank).map(|(_, d)| &d[..])
    }

    /// The table's bytes as they assemble, given the addresses of the
    /// main-RAM labels (`None` if one is missing).
    pub fn table_bytes(&self, label: impl Fn(&str) -> Option<u16>) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(self.entries.len() * ENTRY_BYTES);
        for e in &self.entries {
            let addr = match &e.addr_or_label {
                AddrOrLabel::Addr(a) => *a,
                AddrOrLabel::Label(l) => label(l)?,
            };
            out.push(e.bank.unwrap_or(MAIN_RAM));
            out.extend_from_slice(&addr.to_le_bytes());
            out.extend_from_slice(&(e.stored as u16).to_le_bytes());
            out.push(if e.packed { FLAG_ZX0 } else { 0 });
        }
        Some(out)
    }
}

/// Letters, digits and `_`; anything else becomes `_`.
fn ident(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect()
}

/// Place `res` in main RAM and in `banks` (the banks it may fill, in the
/// order to fill them, e.g. `[1, 3, 4, 6]`) and write the table's source
/// with labels starting with `prefix` (e.g. `"res_"`). See the module
/// documentation.
pub fn layout(res: &[Resource], banks: &[u8], prefix: &str) -> Result<ResourceLayout, String> {
    let ok_prefix = prefix.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && prefix.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok_prefix {
        return Err(format!("label prefix '{prefix}': it must start with a letter or _ and hold only letters, digits and _"));
    }
    for (i, &b) in banks.iter().enumerate() {
        if let Some(why) = crate::bankload::bad_bank(b) {
            return Err(why);
        }
        if banks[..i].contains(&b) {
            return Err(format!("bank {b} is given twice"));
        }
    }

    // Names.
    let upper = prefix.to_ascii_uppercase();
    let count = format!("{upper}COUNT");
    let mut names: HashSet<String> = [count.clone(), TABLE_LABEL.to_string()].into_iter().collect();
    let mut symbols = Vec::with_capacity(res.len());
    for r in res {
        if r.name.is_empty() {
            return Err("a resource has no name".into());
        }
        let id = ident(&r.name);
        let symbol = format!("{upper}{}", id.to_ascii_uppercase());
        let label = format!("{prefix}{}", id.to_ascii_lowercase());
        for s in [Some(&symbol), (r.place == Place::Main).then_some(&label)].into_iter().flatten() {
            if !names.insert(s.clone()) {
                return Err(format!("resource '{}': the name {s} is already used (by another resource, {count} or {TABLE_LABEL})", r.name));
            }
        }
        symbols.push((symbol, label));
    }

    // Stored bytes.
    let stored: Vec<(Vec<u8>, bool)> = res
        .iter()
        .map(|r| {
            if r.pack {
                let z = zx0::compress(&r.data);
                if z.len() < r.data.len() {
                    return (z, true);
                }
            }
            (r.data.clone(), false)
        })
        .collect();

    // Banks: the fixed ones first, then first fit.
    let mut images: Vec<(u8, Vec<u8>)> = banks.iter().map(|&b| (b, Vec::new())).collect();
    let mut at: Vec<Option<(u8, u16)>> = vec![None; res.len()];
    let fits = |img: &Vec<u8>, n: usize| img.len() + n <= BANK_SIZE;
    for (i, r) in res.iter().enumerate() {
        let Place::Bank(b) = r.place else { continue };
        let n = stored[i].0.len();
        let Some(img) = images.iter_mut().find(|(x, _)| *x == b) else {
            return Err(format!("resource '{}' wants bank {b}, which is not one of the banks given {banks:?}", r.name));
        };
        if !fits(&img.1, n) {
            return Err(format!(
                "resource '{}' ({n} bytes stored) does not fit in bank {b}: {} of {BANK_SIZE} bytes are used",
                r.name,
                img.1.len()
            ));
        }
        at[i] = Some((b, BANK_ADDR + img.1.len() as u16));
        img.1.extend_from_slice(&stored[i].0);
    }
    for (i, r) in res.iter().enumerate() {
        if r.place != Place::AnyBank {
            continue;
        }
        let n = stored[i].0.len();
        let Some(img) = images.iter_mut().find(|(_, img)| fits(img, n)) else {
            let free: Vec<String> = images.iter().map(|(b, img)| format!("bank {b}: {}", BANK_SIZE - img.len())).collect();
            return Err(if banks.is_empty() {
                format!("resource '{}' wants a bank, but no banks were given", r.name)
            } else {
                format!("resource '{}' ({n} bytes stored) does not fit in any bank (bytes free: {})", r.name, free.join(", "))
            });
        };
        at[i] = Some((img.0, BANK_ADDR + img.1.len() as u16));
        img.1.extend_from_slice(&stored[i].0);
    }

    let entries: Vec<Entry> = res
        .iter()
        .enumerate()
        .map(|(i, r)| Entry {
            name: r.name.clone(),
            symbol: symbols[i].0.clone(),
            bank: at[i].map(|(b, _)| b),
            addr_or_label: match at[i] {
                Some((_, a)) => AddrOrLabel::Addr(a),
                None => AddrOrLabel::Label(symbols[i].1.clone()),
            },
            stored: stored[i].0.len(),
            raw: r.data.len(),
            packed: stored[i].1,
        })
        .collect();

    // The source.
    let mut s = format!(
        "; Resource table for the Kit's bk_load, generated by zx-pack (zx_pack::banks):\n\
         ; {} resource(s). Each entry is {ENTRY_BYTES} bytes: bank ($FF = main RAM), source\n\
         ; address, stored length, flags (bit 0: ZX0-packed).\n\
         {count} equ {}\n",
        res.len(),
        res.len()
    );
    let what = |e: &Entry| {
        let place = match (&e.bank, &e.addr_or_label) {
            (Some(b), AddrOrLabel::Addr(a)) => format!("bank {b} ${a:04X}"),
            _ => "main RAM".to_string(),
        };
        let packing = if e.packed { format!(", zx0 of {}", e.raw) } else { String::new() };
        format!("{place}, {} bytes{packing}", e.stored)
    };
    for (i, e) in entries.iter().enumerate() {
        s += &format!("{:<31} ; {}: {}\n", format!("{} equ {i}", e.symbol), e.name, what(e));
    }
    s += &format!("{TABLE_LABEL}:\n");
    for e in &entries {
        let src = match &e.addr_or_label {
            AddrOrLabel::Addr(a) => format!("${a:04X}"),
            AddrOrLabel::Label(l) => l.clone(),
        };
        s += &format!(
            "        db ${:02X}                  ; {}\n        dw {src}\n        dw {}\n        db {}\n",
            e.bank.unwrap_or(MAIN_RAM),
            e.symbol,
            e.stored,
            if e.packed { FLAG_ZX0 } else { 0 }
        );
    }
    for (i, e) in entries.iter().enumerate() {
        let AddrOrLabel::Label(l) = &e.addr_or_label else { continue };
        s += &format!("{:<31} ; {}\n", format!("{l}:"), what(e));
        for line in stored[i].0.chunks(16) {
            let bytes: Vec<String> = line.iter().map(|b| format!("${b:02X}")).collect();
            s += &format!("        db {}\n", bytes.join(","));
        }
    }
    Ok(ResourceLayout { entries, banks: images, asm: s })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(n: usize, seed: u8) -> Vec<u8> {
        (0..n).map(|i| (i as u8).wrapping_mul(seed) ^ (i >> 5) as u8).collect()
    }

    /// Bytes that do not compress (xorshift).
    fn noise(n: usize, seed: u32) -> Vec<u8> {
        let mut s = seed | 1;
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s >> 7) as u8
            })
            .collect()
    }

    fn peek(asm: &z80_asm::Assembly, addr: u16, n: usize) -> Vec<u8> {
        let (start, bytes) = asm.chunks.iter().find(|(a, b)| *a <= addr && (addr as usize) < *a as usize + b.len()).expect("address assembled");
        let o = (addr - start) as usize;
        bytes[o..o + n].to_vec()
    }

    #[test]
    fn places_main_and_bank_resources() {
        let res = [
            Resource::new("title", &noise(300, 1), false, Place::Main),
            Resource::new("level 1", &noise(1000, 2), false, Place::Bank(3)),
            Resource::new("tiles", &noise(500, 3), false, Place::AnyBank),
            Resource::new("Map", &noise(40, 4), false, Place::Main),
        ];
        let l = layout(&res, &[1, 3], "res_").unwrap();
        assert_eq!(l.banks.iter().map(|(b, d)| (*b, d.len())).collect::<Vec<_>>(), [(1, 500), (3, 1000)]);
        let e = &l.entries;
        assert_eq!((e[0].bank, &e[0].addr_or_label), (None, &AddrOrLabel::Label("res_title".into())));
        assert_eq!((e[1].bank, &e[1].addr_or_label, e[1].symbol.as_str()), (Some(3), &AddrOrLabel::Addr(0xC000), "RES_LEVEL_1"));
        assert_eq!((e[2].bank, &e[2].addr_or_label), (Some(1), &AddrOrLabel::Addr(0xC000)));
        assert_eq!((e[3].symbol.as_str(), &e[3].addr_or_label), ("RES_MAP", &AddrOrLabel::Label("res_map".into())));
        assert!(e.iter().all(|e| !e.packed && e.stored == e.raw));
        assert_eq!(l.bank(3).unwrap(), &res[1].data[..]);
        assert_eq!(l.bank(1).unwrap(), &res[2].data[..]);
        assert!(l.bank(4).is_none());
        assert!(l.asm.contains("RES_COUNT equ 4\n"), "{}", l.asm);
    }

    #[test]
    fn any_bank_fills_in_order_after_fixed_ones() {
        let res = [
            Resource::new("a", &noise(10000, 1), false, Place::AnyBank),
            Resource::new("b", &noise(10000, 2), false, Place::AnyBank),
            Resource::new("c", &noise(5000, 3), false, Place::AnyBank),
            Resource::new("d", &noise(2000, 4), false, Place::Bank(3)),
            Resource::new("e", &noise(16384, 5), false, Place::AnyBank),
        ];
        let l = layout(&res, &[1, 3, 4, 6], "r_").unwrap();
        let at: Vec<(Option<u8>, AddrOrLabel)> = l.entries.iter().map(|e| (e.bank, e.addr_or_label.clone())).collect();
        use AddrOrLabel::Addr;
        assert_eq!(
            at,
            [
                (Some(1), Addr(0xC000)),
                (Some(3), Addr(0xC000 + 2000)),
                (Some(1), Addr(0xC000 + 10000)),
                (Some(3), Addr(0xC000)),
                (Some(4), Addr(0xC000)),
            ]
        );
        assert_eq!(l.banks.iter().map(|(b, d)| (*b, d.len())).collect::<Vec<_>>(), [(1, 15000), (3, 12000), (4, 16384), (6, 0)]);
        // Each bank image holds its resources' bytes at their offsets.
        for (e, r) in l.entries.iter().zip(&res) {
            let (Some(b), Addr(a)) = (e.bank, &e.addr_or_label) else { unreachable!() };
            let o = (*a - BANK_ADDR) as usize;
            assert_eq!(&l.bank(b).unwrap()[o..o + r.data.len()], &r.data[..], "{}", r.name);
        }
    }

    #[test]
    fn overflow_names_the_resource() {
        let res = [Resource::new("big", &noise(9000, 1), false, Place::Bank(1)), Resource::new("huge", &noise(8000, 2), false, Place::Bank(1))];
        let e = layout(&res, &[1, 3], "res_").unwrap_err();
        assert!(e.contains("'huge'") && e.contains("bank 1"), "{e}");
        let res = [Resource::new("a", &noise(9000, 1), false, Place::AnyBank), Resource::new("toolong", &noise(9000, 2), false, Place::AnyBank)];
        let e = layout(&res, &[6], "res_").unwrap_err();
        assert!(e.contains("'toolong'"), "{e}");
        let e = layout(&[Resource::new("x", &noise(16385, 1), false, Place::AnyBank)], &[1, 3, 4, 6], "res_").unwrap_err();
        assert!(e.contains("'x'"), "{e}");
        let e = layout(&[Resource::new("y", &[1], false, Place::Bank(7))], &[1, 3], "res_").unwrap_err();
        assert!(e.contains("'y'") && e.contains("bank 7"), "{e}");
        let e = layout(&[Resource::new("z", &[1], false, Place::AnyBank)], &[], "res_").unwrap_err();
        assert!(e.contains("'z'"), "{e}");
        // Exactly full is fine.
        assert!(layout(&[Resource::new("full", &noise(16384, 1), false, Place::Bank(1))], &[1], "res_").is_ok());
    }

    #[test]
    fn packed_lengths() {
        let screen = pattern(6912, 0);
        let text = b"The quick brown fox jumps over the lazy dog. ".repeat(40);
        let rnd = noise(700, 9);
        let res = [
            Resource::new("screen", &screen, true, Place::Main),
            Resource::new("text", &text, true, Place::Bank(4)),
            Resource::new("noise", &rnd, true, Place::Bank(4)),
            Resource::new("plain", &text, false, Place::Main),
        ];
        let l = layout(&res, &[4], "res_").unwrap();
        let e = &l.entries;
        assert!(e[0].packed && e[0].stored == zx0::compress(&screen).len() && e[0].raw == 6912);
        assert!(e[1].packed && e[1].stored == zx0::compress(&text).len() && e[1].stored < text.len() / 4);
        assert!(!e[2].packed && e[2].stored == 700, "noise does not shrink: stored as it is");
        assert!(!e[3].packed && e[3].stored == text.len());
        let bank = l.bank(4).unwrap();
        assert_eq!(bank.len(), e[1].stored + 700);
        assert_eq!(zx0::decompress(&bank[..e[1].stored]).unwrap(), text);
        assert_eq!(&bank[e[1].stored..], &rnd[..]);
    }

    #[test]
    fn asm_assembles_and_the_table_is_right() {
        let res = [
            Resource::new("title", &pattern(6912, 0), true, Place::Main),
            Resource::new("level1", &noise(3000, 2), false, Place::AnyBank),
            Resource::new("music-2", &pattern(900, 7), true, Place::Bank(6)),
            Resource::new("tiny", &[0xAB, 0xCD, 0xEF], false, Place::Main),
            Resource::new("empty", &[], true, Place::Main),
        ];
        let l = layout(&res, &[1, 6], "res_").unwrap();
        let src = format!(" org $8000\n        ld hl,BK_RES+RES_TINY*6\n        ld a,RES_COUNT\n{}\nend_here: ret\n", l.asm);
        let asm = z80_asm::assemble(&src).unwrap_or_else(|e| panic!("{e:?}\n{src}"));
        let sym = |n: &str| asm.symbol(n).unwrap_or_else(|| panic!("no {n}\n{src}"));
        assert_eq!(sym("RES_COUNT"), 5);
        let idx = ["RES_TITLE", "RES_LEVEL1", "RES_MUSIC_2", "RES_TINY", "RES_EMPTY"].map(sym);
        assert_eq!(idx, [0, 1, 2, 3, 4]);
        // The table's bytes, as assembled.
        let table = l.table_bytes(|lab| asm.symbol(lab)).unwrap();
        assert_eq!(table.len(), 5 * ENTRY_BYTES);
        assert_eq!(peek(&asm, sym("BK_RES"), table.len()), table);
        let title = sym("res_title");
        assert_eq!(&table[0..6], &[0xFF, title as u8, (title >> 8) as u8, l.entries[0].stored as u8, (l.entries[0].stored >> 8) as u8, 1]);
        assert_eq!(&table[6..12], &[1, 0x00, 0xC0, (3000 & 255) as u8, (3000 >> 8) as u8, 0]);
        let music = l.entries[2].stored;
        assert_eq!(&table[12..18], &[6, 0x00, 0xC0, music as u8, (music >> 8) as u8, 1]);
        let tiny = sym("res_tiny");
        assert_eq!(&table[18..24], &[0xFF, tiny as u8, (tiny >> 8) as u8, 3, 0, 0]);
        assert_eq!(&table[24..30], &[0xFF, sym("res_empty") as u8, (sym("res_empty") >> 8) as u8, 0, 0, 0]);
        // Main-RAM data under its labels.
        assert_eq!(zx0::decompress(&peek(&asm, title, l.entries[0].stored)).unwrap(), pattern(6912, 0));
        assert_eq!(peek(&asm, tiny, 3), [0xAB, 0xCD, 0xEF]);
        assert_eq!(sym("res_empty"), sym("end_here"));
        // The code using the symbols.
        assert_eq!(peek(&asm, 0x8000, 5), [0x21, (sym("BK_RES") + 18) as u8, ((sym("BK_RES") + 18) >> 8) as u8, 0x3E, 5]);
        // Bank images.
        assert_eq!(l.bank(1).unwrap(), &noise(3000, 2)[..]);
        assert_eq!(zx0::decompress(l.bank(6).unwrap()).unwrap(), pattern(900, 7));
    }

    #[test]
    fn bad_input() {
        let one = [Resource::new("a", &[1], false, Place::Main)];
        for p in ["", "1x", "re s", "rés"] {
            assert!(layout(&one, &[1], p).is_err(), "prefix '{p}'");
        }
        assert!(layout(&one, &[1], "_r").is_ok());
        assert!(layout(&one, &[2], "r_").unwrap_err().contains("bank 2"));
        assert!(layout(&one, &[5], "r_").is_err());
        assert!(layout(&one, &[8], "r_").is_err());
        assert!(layout(&one, &[1, 1], "r_").unwrap_err().contains("twice"));
        let dup = [Resource::new("a b", &[1], false, Place::Main), Resource::new("a-b", &[2], false, Place::Main)];
        assert!(layout(&dup, &[], "r_").unwrap_err().contains("'a-b'"));
        let clash = [Resource::new("count", &[1], false, Place::Main)];
        assert!(layout(&clash, &[], "r_").unwrap_err().contains("R_COUNT"));
        assert!(layout(&[Resource::new("", &[1], false, Place::Main)], &[], "r_").is_err());
        // Upper-case prefix: the label and the index of a digit-only name clash.
        assert!(layout(&[Resource::new("1", &[1], false, Place::Main)], &[], "R_").is_err());
        assert!(layout(&[Resource::new("1", &[1], false, Place::Bank(1))], &[1], "R_").is_ok());
    }
}
