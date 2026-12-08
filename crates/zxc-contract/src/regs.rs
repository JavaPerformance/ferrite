//! Register sets (one bit per register byte) and flag conditions.

use std::fmt;
use std::ops::{BitAnd, BitOr, Sub};

/// Register bytes, in bit order.
const NAMES: [&str; 20] =
    ["A", "F", "B", "C", "D", "E", "H", "L", "IXH", "IXL", "IYH", "IYL", "A'", "F'", "B'", "C'", "D'", "E'", "H'", "L'"];

/// Pairs, as (name, high byte bit, low byte bit), in printing order.
const PAIRS: [(&str, u8, u8); 10] = [
    ("AF", 0, 1),
    ("BC", 2, 3),
    ("DE", 4, 5),
    ("HL", 6, 7),
    ("IX", 8, 9),
    ("IY", 10, 11),
    ("AF'", 12, 13),
    ("BC'", 14, 15),
    ("DE'", 16, 17),
    ("HL'", 18, 19),
];

/// A set of register bytes (A, F, B ... L, IXH ... IYL and the shadow
/// set). `I`, `R` and `SP` are not part of contracts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RegSet(pub u32);

/// The byte names of a register or pair (`"HL"` -> `["H", "L"]`).
pub fn reg_bytes(name: &str) -> Vec<&'static str> {
    let s = RegSet::parse_item(name).unwrap_or_default();
    NAMES.iter().enumerate().filter(|(i, _)| s.0 >> i & 1 != 0).map(|(_, n)| *n).collect()
}

impl RegSet {
    pub const EMPTY: RegSet = RegSet(0);
    pub const ALL: RegSet = RegSet((1 << 20) - 1);
    pub const MAIN: RegSet = RegSet(0xFF);
    pub const ALT: RegSet = RegSet(0xFF << 12);

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn byte(name: &str) -> Option<RegSet> {
        let u = name.to_ascii_uppercase();
        NAMES.iter().position(|n| *n == u).map(|i| RegSet(1 << i))
    }

    /// One register, pair or group: `A`, `HL`, `AF'`, `IXH`, `alt`, `all`.
    pub fn parse_item(s: &str) -> Option<RegSet> {
        let u = s.trim().to_ascii_uppercase();
        match u.as_str() {
            "ALT" => return Some(RegSet::ALT),
            "ALL" => return Some(RegSet::ALL),
            "IX" => return Some(RegSet(3 << 8)),
            "IY" => return Some(RegSet(3 << 10)),
            _ => {}
        }
        if let Some(&(_, h, l)) = PAIRS.iter().find(|(n, ..)| *n == u) {
            return Some(RegSet(1 << h | 1 << l));
        }
        RegSet::byte(&u)
    }

    /// A space-separated list.
    pub fn parse(s: &str) -> Option<RegSet> {
        s.split_whitespace().try_fold(RegSet::EMPTY, |acc, w| Some(acc | RegSet::parse_item(w)?))
    }

    pub fn contains_item(self, name: &str) -> bool {
        RegSet::parse_item(name).is_some_and(|r| r.0 & self.0 == r.0)
    }

    pub fn intersects(self, o: RegSet) -> bool {
        self.0 & o.0 != 0
    }

    /// Byte names, in bit order.
    pub fn bytes(self) -> Vec<&'static str> {
        NAMES.iter().enumerate().filter(|(i, _)| self.0 >> i & 1 != 0).map(|(_, n)| *n).collect()
    }
}

impl BitOr for RegSet {
    type Output = RegSet;
    fn bitor(self, o: RegSet) -> RegSet {
        RegSet(self.0 | o.0)
    }
}
impl BitAnd for RegSet {
    type Output = RegSet;
    fn bitand(self, o: RegSet) -> RegSet {
        RegSet(self.0 & o.0)
    }
}
impl Sub for RegSet {
    type Output = RegSet;
    fn sub(self, o: RegSet) -> RegSet {
        RegSet(self.0 & !o.0)
    }
}

/// Pairs where both bytes are in the set, single bytes otherwise.
impl fmt::Display for RegSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        for &(n, h, l) in &PAIRS {
            let (hb, lb) = (self.0 >> h & 1 != 0, self.0 >> l & 1 != 0);
            if hb && lb {
                parts.push(n.to_string());
            } else if hb {
                parts.push(NAMES[h as usize].to_string());
            } else if lb {
                parts.push(NAMES[l as usize].to_string());
            }
        }
        f.write_str(&parts.join(" "))
    }
}

/// A flag condition (bool results in flags).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cond {
    Nz,
    Z,
    Nc,
    C,
    Po,
    Pe,
    P,
    M,
}

#[allow(non_upper_case_globals)]
impl Cond {
    pub const NZ: Cond = Cond::Nz;
    pub const NC: Cond = Cond::Nc;
    pub const PO: Cond = Cond::Po;
    pub const PE: Cond = Cond::Pe;

    pub fn parse(s: &str) -> Option<Cond> {
        Some(match s.to_ascii_uppercase().as_str() {
            "NZ" => Cond::Nz,
            "Z" => Cond::Z,
            "NC" => Cond::Nc,
            "C" => Cond::C,
            "PO" => Cond::Po,
            "PE" => Cond::Pe,
            "P" => Cond::P,
            "M" => Cond::M,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Cond::Nz => "NZ",
            Cond::Z => "Z",
            Cond::Nc => "NC",
            Cond::C => "C",
            Cond::Po => "PO",
            Cond::Pe => "PE",
            Cond::P => "P",
            Cond::M => "M",
        }
    }

    pub fn inverse(self) -> Cond {
        match self {
            Cond::Nz => Cond::Z,
            Cond::Z => Cond::Nz,
            Cond::Nc => Cond::C,
            Cond::C => Cond::Nc,
            Cond::Po => Cond::Pe,
            Cond::Pe => Cond::Po,
            Cond::P => Cond::M,
            Cond::M => Cond::P,
        }
    }

    /// Does F satisfy the condition?
    pub fn holds(self, f: u8) -> bool {
        let bit = |b: u8| f >> b & 1 != 0;
        match self {
            Cond::Nz => !bit(6),
            Cond::Z => bit(6),
            Cond::Nc => !bit(0),
            Cond::C => bit(0),
            Cond::Po => !bit(2),
            Cond::Pe => bit(2),
            Cond::P => !bit(7),
            Cond::M => bit(7),
        }
    }
}
