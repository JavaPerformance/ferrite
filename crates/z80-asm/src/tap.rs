//! .tap output: a BASIC loader followed by the CODE blocks.

use crate::Assembly;

/// BASIC keyword tokens.
const CLEAR: u8 = 0xFD;
const LOAD: u8 = 0xEF;
const CODE: u8 = 0xAF;
const RANDOMIZE: u8 = 0xF9;
const USR: u8 = 0xC0;

/// The lowest address CLEAR is used for: code below it (the screen, for
/// example) does not move RAMTOP.
const CLEAR_FROM: u16 = 0x5E00;

fn block(flag: u8, data: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(data.len() + 4);
    b.extend_from_slice(&((data.len() + 2) as u16).to_le_bytes());
    b.push(flag);
    b.extend_from_slice(data);
    b.push(data.iter().fold(flag, |a, x| a ^ x));
    b
}

fn header(kind: u8, name: &[u8; 10], len: u16, p1: u16, p2: u16) -> Vec<u8> {
    let mut h = vec![kind];
    h.extend_from_slice(name);
    for v in [len, p1, p2] {
        h.extend_from_slice(&v.to_le_bytes());
    }
    block(0x00, &h)
}

/// A number in a BASIC line: its digits, then 0x0E and the 5-byte
/// small-integer form.
fn number(n: u16) -> Vec<u8> {
    let mut v = n.to_string().into_bytes();
    v.extend_from_slice(&[0x0E, 0, 0, n as u8, (n >> 8) as u8, 0]);
    v
}

fn basic_line(no: u16, body: &[u8]) -> Vec<u8> {
    let mut l = no.to_be_bytes().to_vec();
    l.extend_from_slice(&((body.len() + 1) as u16).to_le_bytes());
    l.extend_from_slice(body);
    l.push(0x0D);
    l
}

pub(crate) fn to_tap(asm: &Assembly, name: &str) -> Vec<u8> {
    let mut tape_name = [b' '; 10];
    for (d, c) in tape_name.iter_mut().zip(name.chars()) {
        *d = crate::lex::spectrum_char(c).filter(|b| (0x20..0x80).contains(b)).unwrap_or(b'?');
    }
    // Blocks of at most 65535 bytes (a block length is 16 bits).
    let blocks: Vec<(u16, &[u8])> = asm
        .chunks
        .iter()
        .flat_map(|(a, data)| data.chunks(0xFFFF).enumerate().map(move |(i, c)| (a + (i * 0xFFFF) as u16, c)))
        .collect();
    let entry = asm.entry.or_else(|| asm.listing.iter().find(|l| !l.bytes.is_empty()).map(|l| l.address));

    let mut program = Vec::new();
    let mut no = 10;
    if let Some(low) = blocks.iter().map(|b| b.0).filter(|&a| a >= CLEAR_FROM).min() {
        let mut body = vec![CLEAR];
        body.extend(number(low - 1));
        program.extend(basic_line(no, &body));
        no += 10;
    }
    for _ in &blocks {
        program.extend(basic_line(no, &[LOAD, b'"', b'"', CODE]));
        no += 10;
    }
    if let Some(e) = entry {
        let mut body = vec![RANDOMIZE, USR];
        body.extend(number(e));
        program.extend(basic_line(no, &body));
    }

    let mut tap = header(0, &tape_name, program.len() as u16, 10, program.len() as u16);
    tap.extend(block(0xFF, &program));
    for (addr, data) in blocks {
        tap.extend(header(3, &tape_name, data.len() as u16, addr, 32768));
        tap.extend(block(0xFF, data));
    }
    tap
}
