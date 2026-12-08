//! Z80 disassembler: every documented and undocumented opcode.
//!
//! Conventions: upper case, `$` hex (`$12`, `$1234`), signed index
//! displacements (`(IX+$05)`, `(IX-$03)`), relative jumps shown as their
//! absolute target (`JR NZ,$8012`). Undocumented forms use their customary
//! names: `IXH`/`IXL`/`IYH`/`IYL`, `SLL`, `RLC (IX+$05),B` (DD CB register
//! copies), `IN F,(C)`, `OUT (C),0`. `NOP*` is an undocumented no-operation:
//! an ED opcode with no defined function (2 bytes, 8 T-states), or a DD/FD
//! prefix that is followed by another DD/FD or by ED and therefore acts as a
//! 4 T-state NOP (1 byte; the next instruction starts at the next byte). A
//! DD/FD prefix in front of an opcode that does not involve HL is shown as
//! the plain instruction, with the prefix counted in the length.

const R8: [&str; 8] = ["B", "C", "D", "E", "H", "L", "(HL)", "A"];
const RP: [&str; 4] = ["BC", "DE", "HL", "SP"];
const RP2: [&str; 4] = ["BC", "DE", "HL", "AF"];
const CC: [&str; 8] = ["NZ", "Z", "NC", "C", "PO", "PE", "P", "M"];
const ALU: [&str; 8] = ["ADD A,", "ADC A,", "SUB ", "SBC A,", "AND ", "XOR ", "OR ", "CP "];
const ROT: [&str; 8] = ["RLC", "RRC", "RL", "RR", "SLA", "SRA", "SLL", "SRL"];
const BLOCK: [[&str; 4]; 4] = [
    ["LDI", "CPI", "INI", "OUTI"],
    ["LDD", "CPD", "IND", "OUTD"],
    ["LDIR", "CPIR", "INIR", "OTIR"],
    ["LDDR", "CPDR", "INDR", "OTDR"],
];

/// Which register a DD/FD prefix substitutes for HL.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Idx {
    Hl,
    Ix,
    Iy,
}

impl Idx {
    fn name(self) -> &'static str {
        match self {
            Idx::Hl => "HL",
            Idx::Ix => "IX",
            Idx::Iy => "IY",
        }
    }
}

struct Dis<F: Fn(u16) -> u8> {
    peek: F,
    addr: u16,
    len: u16,
}

fn disp(base: &str, d: u8) -> String {
    let d = d as i8;
    if d < 0 {
        format!("({}-${:02X})", base, d.unsigned_abs())
    } else {
        format!("({}+${:02X})", base, d)
    }
}

impl<F: Fn(u16) -> u8> Dis<F> {
    fn next(&mut self) -> u8 {
        let v = (self.peek)(self.addr.wrapping_add(self.len));
        self.len += 1;
        v
    }

    fn n(&mut self) -> String {
        format!("${:02X}", self.next())
    }

    fn nn(&mut self) -> String {
        let l = self.next() as u16;
        let h = self.next() as u16;
        format!("${:04X}", h << 8 | l)
    }

    /// Relative jump target (after the displacement has been read).
    fn rel(&mut self) -> String {
        let e = self.next() as i8 as u16;
        format!("${:04X}", self.addr.wrapping_add(self.len).wrapping_add(e))
    }

    /// 8-bit operand `r`. With an index prefix, H/L become IXH/IXL unless the
    /// other operand is the memory operand, and `(HL)` becomes `(IX+d)`
    /// (reading d).
    fn r(&mut self, r: u8, x: Idx, other_is_mem: bool) -> String {
        match (r, x) {
            (6, Idx::Hl) => "(HL)".to_string(),
            (6, _) => {
                let d = self.next();
                disp(x.name(), d)
            }
            (4 | 5, Idx::Ix | Idx::Iy) if !other_is_mem => {
                format!("{}{}", x.name(), if r == 4 { "H" } else { "L" })
            }
            _ => R8[r as usize].to_string(),
        }
    }

    fn rp(&self, p: u8, x: Idx) -> &'static str {
        if p == 2 { x.name() } else { RP[p as usize] }
    }

    fn rp2(&self, p: u8, x: Idx) -> &'static str {
        if p == 2 { x.name() } else { RP2[p as usize] }
    }

    fn top(&mut self) -> String {
        let op = self.next();
        match op {
            0xCB => self.cb(),
            0xED => self.ed(),
            0xDD | 0xFD => {
                let x = if op == 0xDD { Idx::Ix } else { Idx::Iy };
                let op2 = (self.peek)(self.addr.wrapping_add(1));
                match op2 {
                    0xDD | 0xFD | 0xED => "NOP*".to_string(),
                    0xCB => {
                        self.len += 1;
                        self.xycb(x)
                    }
                    _ => {
                        self.len += 1;
                        self.main(op2, x)
                    }
                }
            }
            _ => self.main(op, Idx::Hl),
        }
    }

    fn main(&mut self, op: u8, x: Idx) -> String {
        let y = (op >> 3) & 7;
        let z = op & 7;
        let p = y >> 1;
        let q = y & 1;
        let hl = x.name();
        match op >> 6 {
            0 => match z {
                0 => match y {
                    0 => "NOP".into(),
                    1 => "EX AF,AF'".into(),
                    2 => format!("DJNZ {}", self.rel()),
                    3 => format!("JR {}", self.rel()),
                    _ => format!("JR {},{}", CC[(y - 4) as usize], self.rel()),
                },
                1 if q == 0 => format!("LD {},{}", self.rp(p, x), self.nn()),
                1 => format!("ADD {},{}", hl, self.rp(p, x)),
                2 => match (q, p) {
                    (0, 0) => "LD (BC),A".into(),
                    (0, 1) => "LD (DE),A".into(),
                    (0, 2) => format!("LD ({}),{}", self.nn(), hl),
                    (0, _) => format!("LD ({}),A", self.nn()),
                    (_, 0) => "LD A,(BC)".into(),
                    (_, 1) => "LD A,(DE)".into(),
                    (_, 2) => format!("LD {},({})", hl, self.nn()),
                    _ => format!("LD A,({})", self.nn()),
                },
                3 => format!("{} {}", if q == 0 { "INC" } else { "DEC" }, self.rp(p, x)),
                4 => format!("INC {}", self.r(y, x, false)),
                5 => format!("DEC {}", self.r(y, x, false)),
                6 => {
                    let dst = self.r(y, x, false);
                    format!("LD {},{}", dst, self.n())
                }
                _ => ["RLCA", "RRCA", "RLA", "RRA", "DAA", "CPL", "SCF", "CCF"][y as usize].into(),
            },
            1 => {
                if op == 0x76 {
                    "HALT".into()
                } else {
                    let dst = self.r(y, x, z == 6);
                    let src = self.r(z, x, y == 6);
                    format!("LD {},{}", dst, src)
                }
            }
            2 => format!("{}{}", ALU[y as usize], self.r(z, x, false)),
            _ => match z {
                0 => format!("RET {}", CC[y as usize]),
                1 => match (q, p) {
                    (0, _) => format!("POP {}", self.rp2(p, x)),
                    (_, 0) => "RET".into(),
                    (_, 1) => "EXX".into(),
                    (_, 2) => format!("JP ({})", hl),
                    _ => format!("LD SP,{}", hl),
                },
                2 => format!("JP {},{}", CC[y as usize], self.nn()),
                3 => match y {
                    0 => format!("JP {}", self.nn()),
                    1 => unreachable!("CB handled by the caller"),
                    2 => format!("OUT ({}),A", self.n()),
                    3 => format!("IN A,({})", self.n()),
                    4 => format!("EX (SP),{}", hl),
                    5 => "EX DE,HL".into(),
                    6 => "DI".into(),
                    _ => "EI".into(),
                },
                4 => format!("CALL {},{}", CC[y as usize], self.nn()),
                5 => match (q, p) {
                    (0, _) => format!("PUSH {}", self.rp2(p, x)),
                    (_, 0) => format!("CALL {}", self.nn()),
                    _ => unreachable!("prefixes handled by the caller"),
                },
                6 => format!("{}{}", ALU[y as usize], self.n()),
                _ => format!("RST ${:02X}", y * 8),
            },
        }
    }

    fn cb(&mut self) -> String {
        let op = self.next();
        let y = (op >> 3) & 7;
        let r = R8[(op & 7) as usize];
        match op >> 6 {
            0 => format!("{} {}", ROT[y as usize], r),
            1 => format!("BIT {},{}", y, r),
            2 => format!("RES {},{}", y, r),
            _ => format!("SET {},{}", y, r),
        }
    }

    /// DD CB d op / FD CB d op
    fn xycb(&mut self, x: Idx) -> String {
        let d = self.next();
        let op = self.next();
        let y = (op >> 3) & 7;
        let z = op & 7;
        let m = disp(x.name(), d);
        let copy = if z == 6 { String::new() } else { format!(",{}", R8[z as usize]) };
        match op >> 6 {
            0 => format!("{} {}{}", ROT[y as usize], m, copy),
            1 => format!("BIT {},{}", y, m),
            2 => format!("RES {},{}{}", y, m, copy),
            _ => format!("SET {},{}{}", y, m, copy),
        }
    }

    fn ed(&mut self) -> String {
        let op = self.next();
        let y = (op >> 3) & 7;
        let z = op & 7;
        let p = y >> 1;
        let q = y & 1;
        match op >> 6 {
            1 => match z {
                0 if y == 6 => "IN F,(C)".into(),
                0 => format!("IN {},(C)", R8[y as usize]),
                1 if y == 6 => "OUT (C),0".into(),
                1 => format!("OUT (C),{}", R8[y as usize]),
                2 => format!("{} HL,{}", if q == 0 { "SBC" } else { "ADC" }, RP[p as usize]),
                3 if q == 0 => format!("LD ({}),{}", self.nn(), RP[p as usize]),
                3 => format!("LD {},({})", RP[p as usize], self.nn()),
                4 => "NEG".into(),
                5 => if y == 1 { "RETI" } else { "RETN" }.into(),
                6 => format!("IM {}", [0, 0, 1, 2, 0, 0, 1, 2][y as usize]),
                _ => ["LD I,A", "LD R,A", "LD A,I", "LD A,R", "RRD", "RLD", "NOP*", "NOP*"][y as usize]
                    .into(),
            },
            2 if z <= 3 && y >= 4 => BLOCK[(y - 4) as usize][z as usize].into(),
            _ => "NOP*".into(),
        }
    }
}

/// Disassemble the instruction at `addr`, reading bytes through `peek`.
/// Returns the text (e.g. `"LD A,(IX+$05)"`, upper case, `$` hex) and the
/// instruction length in bytes (1-4).
pub fn disassemble(peek: impl Fn(u16) -> u8, addr: u16) -> (String, u16) {
    let mut d = Dis { peek, addr, len: 0 };
    let text = d.top();
    (text, d.len)
}

#[cfg(test)]
mod tests {
    use super::disassemble;

    fn dis_at(addr: u16, bytes: &[u8]) -> (String, u16) {
        let mut mem = [0u8; 0x10000];
        for (i, b) in bytes.iter().enumerate() {
            mem[(addr as usize + i) & 0xFFFF] = *b;
        }
        disassemble(|a| mem[a as usize], addr)
    }

    fn dis(bytes: &[u8]) -> String {
        let (s, len) = dis_at(0x8000, bytes);
        assert_eq!(len as usize, bytes.len(), "length of {s}");
        s
    }

    #[test]
    fn unprefixed() {
        assert_eq!(dis(&[0x00]), "NOP");
        assert_eq!(dis(&[0x01, 0x34, 0x12]), "LD BC,$1234");
        assert_eq!(dis(&[0x02]), "LD (BC),A");
        assert_eq!(dis(&[0x08]), "EX AF,AF'");
        assert_eq!(dis(&[0x09]), "ADD HL,BC");
        assert_eq!(dis(&[0x0A]), "LD A,(BC)");
        assert_eq!(dis(&[0x10, 0xFE]), "DJNZ $8000");
        assert_eq!(dis(&[0x18, 0x10]), "JR $8012");
        assert_eq!(dis(&[0x20, 0x10]), "JR NZ,$8012");
        assert_eq!(dis(&[0x38, 0x80]), "JR C,$7F82");
        assert_eq!(dis(&[0x22, 0x00, 0x5C]), "LD ($5C00),HL");
        assert_eq!(dis(&[0x2A, 0x00, 0x5C]), "LD HL,($5C00)");
        assert_eq!(dis(&[0x32, 0x00, 0x5C]), "LD ($5C00),A");
        assert_eq!(dis(&[0x3A, 0x00, 0x5C]), "LD A,($5C00)");
        assert_eq!(dis(&[0x33]), "INC SP");
        assert_eq!(dis(&[0x35]), "DEC (HL)");
        assert_eq!(dis(&[0x36, 0x12]), "LD (HL),$12");
        assert_eq!(dis(&[0x3E, 0xFF]), "LD A,$FF");
        assert_eq!(dis(&[0x27]), "DAA");
        assert_eq!(dis(&[0x37]), "SCF");
        assert_eq!(dis(&[0x3F]), "CCF");
        assert_eq!(dis(&[0x41]), "LD B,C");
        assert_eq!(dis(&[0x66]), "LD H,(HL)");
        assert_eq!(dis(&[0x70]), "LD (HL),B");
        assert_eq!(dis(&[0x76]), "HALT");
        assert_eq!(dis(&[0x86]), "ADD A,(HL)");
        assert_eq!(dis(&[0x8F]), "ADC A,A");
        assert_eq!(dis(&[0x90]), "SUB B");
        assert_eq!(dis(&[0x9A]), "SBC A,D");
        assert_eq!(dis(&[0xA3]), "AND E");
        assert_eq!(dis(&[0xAF]), "XOR A");
        assert_eq!(dis(&[0xB4]), "OR H");
        assert_eq!(dis(&[0xBE]), "CP (HL)");
        assert_eq!(dis(&[0xC0]), "RET NZ");
        assert_eq!(dis(&[0xC1]), "POP BC");
        assert_eq!(dis(&[0xC2, 0x34, 0x12]), "JP NZ,$1234");
        assert_eq!(dis(&[0xC3, 0x34, 0x12]), "JP $1234");
        assert_eq!(dis(&[0xC4, 0x34, 0x12]), "CALL NZ,$1234");
        assert_eq!(dis(&[0xC6, 0x01]), "ADD A,$01");
        assert_eq!(dis(&[0xC7]), "RST $00");
        assert_eq!(dis(&[0xC9]), "RET");
        assert_eq!(dis(&[0xCD, 0x34, 0x12]), "CALL $1234");
        assert_eq!(dis(&[0xD3, 0xFE]), "OUT ($FE),A");
        assert_eq!(dis(&[0xD6, 0x02]), "SUB $02");
        assert_eq!(dis(&[0xD9]), "EXX");
        assert_eq!(dis(&[0xDB, 0xFE]), "IN A,($FE)");
        assert_eq!(dis(&[0xDE, 0x03]), "SBC A,$03");
        assert_eq!(dis(&[0xE3]), "EX (SP),HL");
        assert_eq!(dis(&[0xE9]), "JP (HL)");
        assert_eq!(dis(&[0xEA, 0x00, 0x00]), "JP PE,$0000");
        assert_eq!(dis(&[0xEB]), "EX DE,HL");
        assert_eq!(dis(&[0xF1]), "POP AF");
        assert_eq!(dis(&[0xF3]), "DI");
        assert_eq!(dis(&[0xF5]), "PUSH AF");
        assert_eq!(dis(&[0xF9]), "LD SP,HL");
        assert_eq!(dis(&[0xFB]), "EI");
        assert_eq!(dis(&[0xFC, 0x00, 0x80]), "CALL M,$8000");
        assert_eq!(dis(&[0xFE, 0x20]), "CP $20");
        assert_eq!(dis(&[0xFF]), "RST $38");
    }

    #[test]
    fn relative_wraps() {
        assert_eq!(dis_at(0xFFFE, &[0x18, 0x00]), ("JR $0000".to_string(), 2));
        assert_eq!(dis_at(0x0000, &[0x18, 0xFC]), ("JR $FFFE".to_string(), 2));
        assert_eq!(dis_at(0x1000, &[0xDD, 0x18, 0x02]), ("JR $1005".to_string(), 3));
    }

    #[test]
    fn cb() {
        assert_eq!(dis(&[0xCB, 0x00]), "RLC B");
        assert_eq!(dis(&[0xCB, 0x0E]), "RRC (HL)");
        assert_eq!(dis(&[0xCB, 0x17]), "RL A");
        assert_eq!(dis(&[0xCB, 0x30]), "SLL B");
        assert_eq!(dis(&[0xCB, 0x3F]), "SRL A");
        assert_eq!(dis(&[0xCB, 0x46]), "BIT 0,(HL)");
        assert_eq!(dis(&[0xCB, 0x7C]), "BIT 7,H");
        assert_eq!(dis(&[0xCB, 0x87]), "RES 0,A");
        assert_eq!(dis(&[0xCB, 0xFE]), "SET 7,(HL)");
    }

    #[test]
    fn index() {
        assert_eq!(dis(&[0xDD, 0x21, 0x34, 0x12]), "LD IX,$1234");
        assert_eq!(dis(&[0xFD, 0x22, 0x34, 0x12]), "LD ($1234),IY");
        assert_eq!(dis(&[0xDD, 0x2A, 0x34, 0x12]), "LD IX,($1234)");
        assert_eq!(dis(&[0xDD, 0x29]), "ADD IX,IX");
        assert_eq!(dis(&[0xFD, 0x19]), "ADD IY,DE");
        assert_eq!(dis(&[0xDD, 0x23]), "INC IX");
        assert_eq!(dis(&[0xDD, 0x26, 0x12]), "LD IXH,$12");
        assert_eq!(dis(&[0xFD, 0x2E, 0x34]), "LD IYL,$34");
        assert_eq!(dis(&[0xDD, 0x24]), "INC IXH");
        assert_eq!(dis(&[0xFD, 0x2D]), "DEC IYL");
        assert_eq!(dis(&[0xDD, 0x34, 0x05]), "INC (IX+$05)");
        assert_eq!(dis(&[0xFD, 0x35, 0xFD]), "DEC (IY-$03)");
        assert_eq!(dis(&[0xDD, 0x36, 0x80, 0x12]), "LD (IX-$80),$12");
        assert_eq!(dis(&[0xDD, 0x36, 0x7F, 0x12]), "LD (IX+$7F),$12");
        assert_eq!(dis(&[0xDD, 0x44]), "LD B,IXH");
        assert_eq!(dis(&[0xDD, 0x65]), "LD IXH,IXL");
        assert_eq!(dis(&[0xFD, 0x6F]), "LD IYL,A");
        assert_eq!(dis(&[0xDD, 0x66, 0x05]), "LD H,(IX+$05)");
        assert_eq!(dis(&[0xDD, 0x75, 0x00]), "LD (IX+$00),L");
        assert_eq!(dis(&[0xDD, 0x7E, 0x05]), "LD A,(IX+$05)");
        assert_eq!(dis(&[0xDD, 0x84]), "ADD A,IXH");
        assert_eq!(dis(&[0xFD, 0xBD]), "CP IYL");
        assert_eq!(dis(&[0xDD, 0x96, 0x01]), "SUB (IX+$01)");
        assert_eq!(dis(&[0xDD, 0xE1]), "POP IX");
        assert_eq!(dis(&[0xFD, 0xE5]), "PUSH IY");
        assert_eq!(dis(&[0xDD, 0xE3]), "EX (SP),IX");
        assert_eq!(dis(&[0xDD, 0xE9]), "JP (IX)");
        assert_eq!(dis(&[0xFD, 0xF9]), "LD SP,IY");
        // the prefix does not change these
        assert_eq!(dis(&[0xDD, 0xEB]), "EX DE,HL");
        assert_eq!(dis(&[0xDD, 0x00]), "NOP");
        assert_eq!(dis(&[0xDD, 0x01, 0x34, 0x12]), "LD BC,$1234");
        assert_eq!(dis(&[0xDD, 0x76]), "HALT");
    }

    #[test]
    fn index_cb() {
        assert_eq!(dis(&[0xDD, 0xCB, 0x05, 0x06]), "RLC (IX+$05)");
        assert_eq!(dis(&[0xDD, 0xCB, 0x05, 0x00]), "RLC (IX+$05),B");
        assert_eq!(dis(&[0xFD, 0xCB, 0xFE, 0x37]), "SLL (IY-$02),A");
        assert_eq!(dis(&[0xDD, 0xCB, 0x05, 0x46]), "BIT 0,(IX+$05)");
        assert_eq!(dis(&[0xDD, 0xCB, 0x05, 0x41]), "BIT 0,(IX+$05)");
        assert_eq!(dis(&[0xFD, 0xCB, 0x10, 0x9E]), "RES 3,(IY+$10)");
        assert_eq!(dis(&[0xFD, 0xCB, 0x10, 0x9C]), "RES 3,(IY+$10),H");
        assert_eq!(dis(&[0xDD, 0xCB, 0xFD, 0xFF]), "SET 7,(IX-$03),A");
    }

    #[test]
    fn ed() {
        assert_eq!(dis(&[0xED, 0x40]), "IN B,(C)");
        assert_eq!(dis(&[0xED, 0x70]), "IN F,(C)");
        assert_eq!(dis(&[0xED, 0x71]), "OUT (C),0");
        assert_eq!(dis(&[0xED, 0x79]), "OUT (C),A");
        assert_eq!(dis(&[0xED, 0x42]), "SBC HL,BC");
        assert_eq!(dis(&[0xED, 0x7A]), "ADC HL,SP");
        assert_eq!(dis(&[0xED, 0x43, 0x34, 0x12]), "LD ($1234),BC");
        assert_eq!(dis(&[0xED, 0x6B, 0x34, 0x12]), "LD HL,($1234)");
        assert_eq!(dis(&[0xED, 0x7B, 0x34, 0x12]), "LD SP,($1234)");
        assert_eq!(dis(&[0xED, 0x44]), "NEG");
        assert_eq!(dis(&[0xED, 0x7C]), "NEG");
        assert_eq!(dis(&[0xED, 0x45]), "RETN");
        assert_eq!(dis(&[0xED, 0x4D]), "RETI");
        assert_eq!(dis(&[0xED, 0x46]), "IM 0");
        assert_eq!(dis(&[0xED, 0x56]), "IM 1");
        assert_eq!(dis(&[0xED, 0x5E]), "IM 2");
        assert_eq!(dis(&[0xED, 0x6E]), "IM 0");
        assert_eq!(dis(&[0xED, 0x47]), "LD I,A");
        assert_eq!(dis(&[0xED, 0x4F]), "LD R,A");
        assert_eq!(dis(&[0xED, 0x57]), "LD A,I");
        assert_eq!(dis(&[0xED, 0x5F]), "LD A,R");
        assert_eq!(dis(&[0xED, 0x67]), "RRD");
        assert_eq!(dis(&[0xED, 0x6F]), "RLD");
        assert_eq!(dis(&[0xED, 0x77]), "NOP*");
        assert_eq!(dis(&[0xED, 0xA0]), "LDI");
        assert_eq!(dis(&[0xED, 0xA9]), "CPD");
        assert_eq!(dis(&[0xED, 0xB2]), "INIR");
        assert_eq!(dis(&[0xED, 0xBB]), "OTDR");
        assert_eq!(dis(&[0xED, 0x00]), "NOP*");
        assert_eq!(dis(&[0xED, 0xA4]), "NOP*");
        assert_eq!(dis(&[0xED, 0xFF]), "NOP*");
    }

    #[test]
    fn ignored_prefixes() {
        // A prefix followed by another prefix or ED is a 1-byte NOP*.
        assert_eq!(dis_at(0, &[0xDD, 0xFD, 0x21, 0, 0]), ("NOP*".to_string(), 1));
        assert_eq!(dis_at(0, &[0xFD, 0xDD]), ("NOP*".to_string(), 1));
        assert_eq!(dis_at(0, &[0xDD, 0xED, 0xB0]), ("NOP*".to_string(), 1));
        assert_eq!(dis_at(1, &[0xFD, 0x21, 0x34, 0x12]), ("LD IY,$1234".to_string(), 4));
    }

    /// Every byte sequence decodes to 1-4 bytes and never to "DB".
    #[test]
    fn all_opcodes_have_lengths() {
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                for &c in &[0x00u8, 0x46, 0xFF] {
                    let bytes = [a, b, c, 0x36, 0x00];
                    let (s, len) = disassemble(|x| bytes[x as usize % 5], 0);
                    assert!((1..=4).contains(&len), "{a:02X} {b:02X}: {s} {len}");
                    assert!(!s.is_empty() && s == s.to_uppercase(), "{s}");
                }
            }
        }
    }
}
