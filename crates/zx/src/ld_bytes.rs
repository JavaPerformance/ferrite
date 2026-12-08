//! The ROM's LD-BYTES ($0556) at the byte level: what the routine leaves
//! in the registers and memory after reading a block, for the fast-load
//! trap. The model follows the ROM's instructions one by one where they
//! touch a register, so the trap ends exactly as the routine does: the
//! checksum stored as data when a program asks for more bytes than the
//! block holds, the flag byte stored as data when D is $FF on entry, the
//! flags of every exit, C (which follows the EAR level), and AF' (the
//! routine works with EX AF,AF').
//!
//! ```text
//! 0556 LD-BYTES  INC D / EX AF,AF' / DEC D / DI / ... / LD HL,053F / PUSH HL
//!                IN A,(FE) / RRA / AND 20 / OR 02 / LD C,A / CP A
//!      (leader and sync; every edge seen does LD A,C / CPL / LD C,A)
//!                LD A,C / XOR 03 / LD C,A / LD H,00 / LD B,B0 / JR LD-MARKER
//! 05A9 LD-LOOP   EX AF,AF' / JR NZ,LD-FLAG / JR NC,LD-VERIFY
//!                LD (IX+0),L / JR LD-NEXT
//! 05B3 LD-FLAG   RL C / XOR L / RET NZ / LD A,C / RRA / LD C,A / INC DE
//!                JR LD-DEC
//! 05BD LD-VERIFY LD A,(IX+0) / XOR L / RET NZ
//! 05C2 LD-NEXT   INC IX
//! 05C4 LD-DEC    DEC DE / EX AF,AF' / LD B,B2
//! 05C8 LD-MARKER LD L,01
//! 05CA LD-8-BITS (8 bits into L; LD B,B0 after each)
//!                LD A,H / XOR L / LD H,A / LD A,D / OR E / JR NZ,LD-LOOP
//!                LD A,H / CP 01 / RET
//! ```
//!
//! Reading a byte past the block's end times out in LD-EDGE-1's INC B / RET Z
//! (A = 0, F = $50, B = 0, L = 1), unless edges after the block are read as
//! bits; the trap only uses the model when it knows which (see
//! [`Edges`]).

use z80::flags::{C, H, N, P, S, X, Y, Z};

/// The registers LD-BYTES uses, on entry and on exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Regs {
    pub af: u16,
    pub af_alt: u16,
    pub bc: u16,
    pub de: u16,
    pub hl: u16,
    pub ix: u16,
}

/// What follows the block's last edge, as far as LD-BYTES can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edges {
    /// The routine times out after the block having seen this many more
    /// edges (0 or 1: half a bit at most, so no byte more).
    Then(u8),
    /// Edges come soon enough to be read as bits, or close to the
    /// timeout: only the real signal can tell.
    Unknown,
}

/// The result: the registers on the final RET (AF as pushed by
/// SA/LD-RET), the bytes LOAD stores (address, value), in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub regs: Regs,
    pub stores: Vec<(u16, u8)>,
    /// The block's bytes the routine read (the flag byte first): it
    /// returns just after the last edge of the last of them...
    pub read: usize,
    /// ... or, having read them all, gives up waiting for the next bit
    /// having seen this many more edges (some 5,200 T after the block's
    /// last edge, 360 T more with one edge).
    pub timed_out: Option<u8>,
}

/// Flags of OR/XOR/AND-less logic results (H and C clear): S, Z, P, X, Y.
fn szp(v: u8) -> u8 {
    let mut f = v & (S | X | Y);
    if v == 0 {
        f |= Z;
    }
    if v.count_ones() % 2 == 0 {
        f |= P;
    }
    f
}

/// Flags of CP 1 with A = `a`.
fn cp1(a: u8) -> u8 {
    let r = a.wrapping_sub(1);
    let mut f = (r & S) | N; // X and Y come from the operand, 1
    if r == 0 {
        f |= Z;
    }
    if a & 0x0F == 0 {
        f |= H;
    }
    if (a ^ 1) & (a ^ r) & 0x80 != 0 {
        f |= P;
    }
    if a == 0 {
        f |= C;
    }
    f
}

/// Flags of INC on `v` with the carry `f` had.
fn inc(v: u8, f: u8) -> u8 {
    let r = v.wrapping_add(1);
    let mut g = (r & (S | X | Y)) | (f & C);
    if r == 0 {
        g |= Z;
    }
    if v & 0x0F == 0x0F {
        g |= H;
    }
    if v == 0x7F {
        g |= P;
    }
    g
}

/// Model LD-BYTES on `block` (flag, data, checksum as the tape holds
/// them). `entry_level`: the EAR level the routine reads on entry;
/// `level_after`: the level after the block's last edge. `peek` reads
/// memory (VERIFY). `None` when the result depends on the signal after
/// the block and `edges` is `Unknown`.
pub(crate) fn run(
    entry: Regs,
    block: &[u8],
    entry_level: bool,
    level_after: bool,
    edges: Edges,
    peek: impl Fn(u16) -> u8,
) -> Option<Outcome> {
    let hi = |v: u16| (v >> 8) as u8;
    let lo = |v: u16| v as u8;
    let pair = |h: u8, l: u8| (h as u16) << 8 | l as u16;
    // INC D / EX AF,AF': the working AF (the caller's AF', overwritten
    // before it is seen) and the other one, which holds the flag byte
    // expected and the carry (LOAD/VERIFY).
    let d0 = hi(entry.de);
    let (mut a, mut f): (u8, u8);
    let (mut a2, mut f2) = (hi(entry.af), inc(d0, lo(entry.af)));
    let mut de = entry.de;
    let mut ix = entry.ix;
    // C: bit 5 the EAR level at entry, border red; every edge seen
    // inverts it (bit 5 then follows the level); XOR 3 after the sync.
    // Whole bytes are 16 edges, so after any byte C only depends on how
    // the level at entry compares with the level after the block.
    let mut c = (if entry_level { 0x22u8 } else { 0x02 }) ^ 0x03;
    if entry_level != level_after {
        c = !c;
    }
    let mut h: u8 = 0;
    let mut l: u8;
    let mut b: u8;
    let mut stores = Vec::new();
    let mut next = 0usize;
    let mut timed_out = None;
    loop {
        // LD-MARKER / LD-8-BITS: the next byte, or the timeout.
        let Some(&byte) = block.get(next) else {
            let Edges::Then(seen) = edges else { return None };
            timed_out = Some(seen);
            if seen % 2 == 1 {
                c = !c;
            }
            a = 0;
            f = Z | H; // INC B from $FF; the carry was clear
            b = 0;
            l = 1;
            break;
        };
        next += 1;
        l = byte;
        b = 0xB0;
        h ^= l;
        // LD A,D / OR E / JR NZ,LD-LOOP
        a = hi(de) | lo(de);
        f = szp(a);
        if de == 0 {
            // LD A,H / CP 1 / RET
            a = h;
            f = cp1(h);
            break;
        }
        // LD-LOOP: EX AF,AF'
        std::mem::swap(&mut a, &mut a2);
        std::mem::swap(&mut f, &mut f2);
        if f & Z == 0 {
            // LD-FLAG: RL C (the carry, LOAD/VERIFY, into bit 0) / XOR L
            // (flags of the result, carry clear) / RET NZ
            c = (c << 1) | (f & C);
            a ^= l;
            f = szp(a);
            if a != 0 {
                break;
            }
            // LD A,C / RRA (the clear carry into bit 7, bit 0 into the
            // carry; S, Z, P kept) / LD C,A: C loses bit 7.
            a = c >> 1;
            f = (f & (S | Z | P)) | (a & (X | Y)) | (c & 1);
            c = a;
            // INC DE / JR LD-DEC / DEC DE: no change
        } else {
            if f & C == 0 {
                // LD-VERIFY: LD A,(IX+0) / XOR L / RET NZ
                a = peek(ix) ^ l;
                f = szp(a);
                if a != 0 {
                    break;
                }
            } else {
                stores.push((ix, l));
            }
            // LD-NEXT: INC IX; LD-DEC: DEC DE
            ix = ix.wrapping_add(1);
            de = de.wrapping_sub(1);
        }
        // EX AF,AF' / LD B,B2 / LD L,01
        std::mem::swap(&mut a, &mut a2);
        std::mem::swap(&mut f, &mut f2);
    }
    Some(Outcome {
        regs: Regs {
            af: pair(a, f),
            af_alt: pair(a2, f2),
            bc: pair(b, c),
            de,
            hl: pair(h, l),
            ix,
        },
        stores,
        read: next,
        timed_out,
    })
}

/// What the edges after a block mean for LD-BYTES waiting for the next
/// bit (T-states from the block's last edge). The routine starts sampling
/// about 600 T after that edge (at least 535 without contention) and
/// gives up when B wraps: 77 samples of 59 T (up to 71 T with I/O
/// contention) plus a 358 T delay per edge looked for, so between 5,078
/// and about 6,100 T after the edge, or 6,500 T when one more edge was
/// seen. An edge by 4,500 T is surely seen; one after 8,000 T (9,500 T
/// for the second) surely not.
pub(crate) fn edges_after(edges: &[u64]) -> Edges {
    match edges {
        // The last pulse does not end with an edge: the last bit's length
        // depends on what comes next.
        [0, ..] => Edges::Unknown,
        [] => Edges::Then(0),
        [e, ..] if *e > 8_000 => Edges::Then(0),
        [e] if *e <= 4_500 => Edges::Then(1),
        [e, e2, ..] if *e <= 4_500 && *e2 > 9_500 => Edges::Then(1),
        _ => Edges::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn regs(a: u8, carry: bool, de: u16) -> Regs {
        Regs { af: (a as u16) << 8 | carry as u16, af_alt: 0x1234, bc: 0, de, hl: 0, ix: 0x8000 }
    }

    fn block(flag: u8, data: &[u8]) -> Vec<u8> {
        let mut b = vec![flag];
        b.extend_from_slice(data);
        b.push(data.iter().fold(flag, |a, x| a ^ x));
        b
    }

    #[test]
    fn exact_length_loads_and_ends_with_cp_1() {
        let blk = block(0xFF, &[1, 2, 3]);
        let o = run(regs(0xFF, true, 3), &blk, false, false, Edges::Unknown, |_| 0).unwrap();
        assert_eq!(o.stores, vec![(0x8000, 1), (0x8001, 2), (0x8002, 3)]);
        assert_eq!(o.regs.af, 0x0093);
        assert_eq!(o.regs.de, 0);
        assert_eq!(o.regs.ix, 0x8003);
        assert_eq!(o.regs.bc, 0xB001);
        assert_eq!(o.regs.hl, (0u16 << 8) | blk[4] as u16);
    }

    #[test]
    fn longer_request_stores_the_checksum_and_times_out() {
        let blk = block(0xFF, &[1, 2, 3]);
        let o = run(regs(0xFF, true, 10), &blk, false, false, Edges::Then(0), |_| 0).unwrap();
        assert_eq!(o.stores.len(), 4, "the checksum is stored as data");
        assert_eq!(o.stores[3], (0x8003, blk[4]));
        assert_eq!(o.regs.af, 0x0050);
        assert_eq!(o.regs.de, 10 - 4);
        assert_eq!(o.regs.ix, 0x8004);
        assert_eq!(o.regs.bc >> 8, 0);
        assert_eq!(o.regs.hl & 0xFF, 1);
        assert!(run(regs(0xFF, true, 10), &blk, false, false, Edges::Unknown, |_| 0).is_none());
    }

    #[test]
    fn wrong_flag_returns_after_the_flag() {
        let blk = block(0x00, &[1, 2, 3]);
        let o = run(regs(0xFF, true, 3), &blk, false, false, Edges::Unknown, |_| 0).unwrap();
        assert!(o.stores.is_empty());
        assert_eq!(o.regs.af >> 8, 0xFF);
        assert_eq!(o.regs.af & 0xFF, szp(0xFF) as u16);
        assert_eq!(o.regs.de, 3);
    }

    #[test]
    fn d_ff_stores_the_flag_byte() {
        let blk = block(0x00, &[1, 2, 3]);
        let o = run(regs(0xFF, true, 0xFF00), &blk, false, false, Edges::Then(0), |_| 0).unwrap();
        assert_eq!(o.stores[0], (0x8000, 0x00));
        assert_eq!(o.stores.len(), 5);
    }

    #[test]
    fn edge_windows() {
        assert_eq!(edges_after(&[]), Edges::Then(0));
        assert_eq!(edges_after(&[3500]), Edges::Then(1));
        assert_eq!(edges_after(&[3500, 12_000]), Edges::Then(1));
        assert_eq!(edges_after(&[3500, 5668]), Edges::Unknown);
        assert_eq!(edges_after(&[2168, 4336]), Edges::Unknown);
        assert_eq!(edges_after(&[9000]), Edges::Then(0));
        assert_eq!(edges_after(&[6000]), Edges::Unknown);
        assert_eq!(edges_after(&[0, 3500]), Edges::Unknown);
    }
}
