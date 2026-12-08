//! Instruction lengths and control flow, for block formation.
//!
//! One "instruction" here is what one `Z80::step` executes: a whole DD/FD
//! prefix chain plus the instruction it modifies (`DD FD 21 nn nn` is one
//! instruction of 5 bytes), exactly as the interpreter treats it.

/// How an instruction continues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flow {
    /// Falls through to the next instruction.
    Next,
    /// JP nn / JR e: always to the target.
    Jump(u16),
    /// JP cc / JR cc / DJNZ: the target or the next instruction.
    CondJump(u16),
    /// CALL nn / RST n: the target; a later RET usually comes back to the
    /// next instruction.
    Call(u16),
    /// CALL cc,nn.
    CondCall(u16),
    /// RET / RETN / RETI: dynamic.
    Ret,
    /// RET cc: dynamic or the next instruction.
    CondRet,
    /// JP (HL) / JP (IX) / JP (IY).
    Indirect,
    /// HALT.
    Halt,
    /// EI (or DD/FD EI).
    Ei,
    /// LDIR, CPDR, INIR, OTDR ...: back to itself or the next instruction.
    Repeat,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Info {
    /// Length in bytes, prefixes included.
    pub len: u8,
    pub flow: Flow,
    /// Bit i set: byte i is an operand (n, nn, d, e), not an opcode byte.
    pub operands: u8,
    /// DD/FD prefixes in front (those that only act as NOPs included).
    pub prefixes: u8,
}

impl Info {
    /// The instruction ends a block (control may leave the straight line).
    pub fn ends_block(&self) -> bool {
        self.flow != Flow::Next
    }
}

/// Longest DD/FD chain decoded as one instruction; longer chains are left
/// to the interpreter.
pub(crate) const MAX_PREFIXES: u8 = 4;

/// Opcodes that take (HL) as an operand, which a DD/FD prefix turns into
/// (IX+d) with an extra displacement byte.
fn uses_hl_mem(op: u8) -> bool {
    matches!(op, 0x34..=0x36) || (0x40..=0xBF).contains(&op) && op != 0x76 && (op & 7 == 6 || (op & 0xF8) == 0x70)
}

/// Decode the instruction at `pc`. `None` if the prefix chain is longer than
/// [`MAX_PREFIXES`].
pub(crate) fn decode(peek: impl Fn(u16) -> u8, pc: u16) -> Option<Info> {
    let at = |i: u16| peek(pc.wrapping_add(i));
    let mut p = 0u16;
    let mut idx = false;
    while matches!(at(p), 0xDD | 0xFD) {
        idx = true;
        p += 1;
        if p > MAX_PREFIXES as u16 {
            return None;
        }
    }
    let prefixes = p as u8;
    let op = at(p);
    let ops = |first: u16, n: u16| -> u8 { (((1u16 << n) - 1) << first) as u8 };
    let rel = |len: u16| {
        let e = at(len - 1) as i8 as u16;
        pc.wrapping_add(len).wrapping_add(e)
    };
    let nn = |i: u16| at(i) as u16 | (at(i + 1) as u16) << 8;
    let info = |len: u16, flow: Flow, operands: u8| Info { len: len as u8, flow, operands, prefixes };
    Some(match op {
        0xED => {
            let o2 = at(p + 1);
            match o2 {
                0x43 | 0x4B | 0x53 | 0x5B | 0x63 | 0x6B | 0x73 | 0x7B => info(p + 4, Flow::Next, ops(p + 2, 2)),
                0x45 | 0x4D | 0x55 | 0x5D | 0x65 | 0x6D | 0x75 | 0x7D => info(p + 2, Flow::Ret, 0),
                0xB0..=0xB3 | 0xB8..=0xBB => info(p + 2, Flow::Repeat, 0),
                _ => info(p + 2, Flow::Next, 0),
            }
        }
        0xCB => {
            if idx {
                // DD CB d op: d is an operand, op an opcode byte.
                info(p + 3, Flow::Next, ops(p + 1, 1))
            } else {
                info(2, Flow::Next, 0)
            }
        }
        _ => {
            let d = if idx && uses_hl_mem(op) { 1 } else { 0 };
            let b = p + 1 + d; // first byte after the opcode (and displacement)
            let dmask = if d == 1 { ops(p + 1, 1) } else { 0 };
            match op {
                0x10 => info(b + 1, Flow::CondJump(rel(b + 1)), ops(b, 1)),
                0x18 => info(b + 1, Flow::Jump(rel(b + 1)), ops(b, 1)),
                0x20 | 0x28 | 0x30 | 0x38 => info(b + 1, Flow::CondJump(rel(b + 1)), ops(b, 1)),
                0x06 | 0x0E | 0x16 | 0x1E | 0x26 | 0x2E | 0x36 | 0x3E => info(b + 1, Flow::Next, dmask | ops(b, 1)),
                0xC6 | 0xCE | 0xD6 | 0xDE | 0xE6 | 0xEE | 0xF6 | 0xFE | 0xD3 | 0xDB => {
                    info(b + 1, Flow::Next, ops(b, 1))
                }
                0x01 | 0x11 | 0x21 | 0x31 | 0x22 | 0x2A | 0x32 | 0x3A => info(b + 2, Flow::Next, ops(b, 2)),
                0xC3 => info(b + 2, Flow::Jump(nn(b)), ops(b, 2)),
                0xC2 | 0xCA | 0xD2 | 0xDA | 0xE2 | 0xEA | 0xF2 | 0xFA => info(b + 2, Flow::CondJump(nn(b)), ops(b, 2)),
                0xCD => info(b + 2, Flow::Call(nn(b)), ops(b, 2)),
                0xC4 | 0xCC | 0xD4 | 0xDC | 0xE4 | 0xEC | 0xF4 | 0xFC => info(b + 2, Flow::CondCall(nn(b)), ops(b, 2)),
                0xC9 => info(b, Flow::Ret, 0),
                0xC0 | 0xC8 | 0xD0 | 0xD8 | 0xE0 | 0xE8 | 0xF0 | 0xF8 => info(b, Flow::CondRet, 0),
                0xC7 | 0xCF | 0xD7 | 0xDF | 0xE7 | 0xEF | 0xF7 | 0xFF => info(b, Flow::Call((op & 0x38) as u16), 0),
                0xE9 => info(b, Flow::Indirect, 0),
                0x76 => info(b, Flow::Halt, 0),
                0xFB => info(b, Flow::Ei, 0),
                _ => info(b, Flow::Next, dmask),
            }
        }
    })
}

/// Unprefixed opcodes that transfer control (or HALT / EI): the next
/// instruction starts a block, taken or not. Tier 0 uses this on the first
/// opcode byte only (prefixed control flow is caught by the PC jumping).
pub(crate) const TERMINATORS: [bool; 256] = {
    let mut t = [false; 256];
    let list = [
        0x10, 0x18, 0x20, 0x28, 0x30, 0x38, 0x76, 0xC0, 0xC2, 0xC3, 0xC4, 0xC7, 0xC8, 0xC9, 0xCA, 0xCC, 0xCD, 0xCF,
        0xD0, 0xD2, 0xD4, 0xD7, 0xD8, 0xDA, 0xDC, 0xDF, 0xE0, 0xE2, 0xE4, 0xE7, 0xE8, 0xE9, 0xEA, 0xEC, 0xEF, 0xF0,
        0xF2, 0xF4, 0xF7, 0xF8, 0xFA, 0xFB, 0xFC, 0xFF,
    ];
    let mut i = 0;
    while i < list.len() {
        t[list[i]] = true;
        i += 1;
    }
    t
};

#[cfg(test)]
mod tests {
    use super::*;

    /// Lengths agree with the z80 crate's disassembler (which shows a
    /// prefix followed by another prefix or ED as a separate 1-byte NOP).
    #[test]
    fn lengths_match_disassembler() {
        let mut mem = [0u8; 8];
        for p0 in [None, Some(0xDDu8), Some(0xFD)] {
            for op in 0..=255u8 {
                for op2 in 0..=255u8 {
                    let mut i = 0;
                    if let Some(p) = p0 {
                        mem[0] = p;
                        i = 1;
                    }
                    mem[i] = op;
                    mem[i + 1] = op2;
                    mem[i + 2] = 0x12;
                    mem[i + 3] = 0x34;
                    mem[i + 4] = 0x56;
                    if op == 0xDD || op == 0xFD {
                        continue; // chains: covered below
                    }
                    let m = mem;
                    let info = decode(|a| m[a as usize & 7], 0).unwrap();
                    // Disassembler: a prefix before ED is a separate NOP.
                    let mut a = 0u16;
                    loop {
                        let (_, l) = z80::disassemble(|x| m[x as usize & 7], a);
                        a += l;
                        if a as usize > i || (p0.is_none()) {
                            break;
                        }
                    }
                    assert_eq!(info.len as u16, a, "{p0:?} {op:02X} {op2:02X}");
                    if op != 0xCB && op != 0xED {
                        break;
                    }
                }
            }
        }
        // A chain DD FD DD 21 nn nn is one instruction of 6 bytes.
        let m = [0xDD, 0xFD, 0xDD, 0x21, 1, 2, 0, 0];
        let info = decode(|a| m[a as usize & 7], 0).unwrap();
        assert_eq!(info.len, 6);
        assert_eq!(info.prefixes, 3);
        assert_eq!(info.operands, 0b110000);
    }
}
