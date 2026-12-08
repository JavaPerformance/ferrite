//! Tokenised Sinclair BASIC for the loader program.
//!
//! A line is its number (big-endian), the length of the rest (little
//! endian), the tokens and an ENTER (0x0D). Keywords are one byte each; a
//! number literal is its digits followed by 0x0E and the five-byte
//! floating-point form (small integers: 0, sign 0, low, high, 0).

pub const CLEAR: u8 = 0xFD;
pub const BORDER: u8 = 0xE7;
pub const PAPER: u8 = 0xDA;
pub const INK: u8 = 0xD9;
pub const CLS: u8 = 0xFB;
pub const LOAD: u8 = 0xEF;
pub const CODE: u8 = 0xAF;
pub const SCREEN: u8 = 0xAA; // SCREEN$
pub const POKE: u8 = 0xF4;
pub const RANDOMIZE: u8 = 0xF9;
pub const USR: u8 = 0xC0;
pub const IF: u8 = 0xFA;
pub const PEEK: u8 = 0xBE;
pub const THEN: u8 = 0xCB;
pub const PRINT: u8 = 0xF5;
pub const STOP: u8 = 0xE2;

/// One statement being built.
#[derive(Default)]
pub struct Stmt(pub Vec<u8>);

impl Stmt {
    pub fn tok(mut self, t: u8) -> Self {
        self.0.push(t);
        self
    }

    pub fn num(mut self, n: u16) -> Self {
        self.0.extend_from_slice(n.to_string().as_bytes());
        self.0.extend_from_slice(&[0x0E, 0, 0, n as u8, (n >> 8) as u8, 0]);
        self
    }

    pub fn ch(mut self, c: u8) -> Self {
        self.0.push(c);
        self
    }

    /// `""`.
    pub fn empty_string(self) -> Self {
        self.ch(b'"').ch(b'"')
    }
}

/// A program: statements joined with `:` into numbered lines.
#[derive(Default)]
pub struct Program {
    bytes: Vec<u8>,
    next: u16,
}

impl Program {
    pub fn new() -> Self {
        Program { bytes: Vec::new(), next: 10 }
    }

    /// Add a line of statements (separated by `:`), numbered 10, 20, ...
    pub fn line(&mut self, stmts: Vec<Stmt>) {
        let mut body = Vec::new();
        for (i, s) in stmts.into_iter().enumerate() {
            if i > 0 {
                body.push(b':');
            }
            body.extend(s.0);
        }
        self.bytes.extend_from_slice(&self.next.to_be_bytes());
        self.bytes.extend_from_slice(&((body.len() + 1) as u16).to_le_bytes());
        self.bytes.extend(body);
        self.bytes.push(0x0D);
        self.next += 10;
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// A readable listing of a tokenised program (for reports and tests):
/// keywords this module emits are spelled out, numbers shown once.
pub fn list(program: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i + 4 <= program.len() {
        let no = u16::from_be_bytes([program[i], program[i + 1]]);
        let len = u16::from_le_bytes([program[i + 2], program[i + 3]]) as usize;
        let body = &program[i + 4..(i + 4 + len).min(program.len())];
        out += &format!("{no} ");
        let mut j = 0;
        while j < body.len() {
            let b = body[j];
            match b {
                0x0E => j += 5,
                0x0D => {}
                CLEAR => out += "CLEAR ",
                BORDER => out += "BORDER ",
                PAPER => out += "PAPER ",
                INK => out += "INK ",
                CLS => out += "CLS",
                LOAD => out += "LOAD ",
                CODE => out += "CODE",
                SCREEN => out += "SCREEN$",
                POKE => out += "POKE ",
                RANDOMIZE => out += "RANDOMIZE ",
                USR => out += "USR ",
                IF => out += "IF ",
                PEEK => out += "PEEK ",
                THEN => out += " THEN ",
                PRINT => out += "PRINT ",
                STOP => out += "STOP",
                b':' => out += ": ",
                0x20..=0x7E => out.push(b as char),
                _ => out += &format!("<{b:02X}>"),
            }
            j += 1;
        }
        out.push('\n');
        i += 4 + len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenised_line() {
        let mut p = Program::new();
        p.line(vec![Stmt::default().tok(CLEAR).num(24575)]);
        p.line(vec![Stmt::default().tok(LOAD).empty_string().tok(CODE), Stmt::default().tok(RANDOMIZE).tok(USR).num(32768)]);
        let b = p.into_bytes();
        assert_eq!(&b[..4], &[0, 10, 13, 0]);
        assert_eq!(&b[4..], &[CLEAR, b'2', b'4', b'5', b'7', b'5', 0x0E, 0, 0, 0xFF, 0x5F, 0, 0x0D, 0, 20, 19, 0, LOAD, b'"', b'"', CODE, b':', RANDOMIZE, USR, b'3', b'2', b'7', b'6', b'8', 0x0E, 0, 0, 0, 0x80, 0, 0x0D][..]);
        assert_eq!(list(&b), "10 CLEAR 24575\n20 LOAD \"\"CODE: RANDOMIZE USR 32768\n");
    }
}
