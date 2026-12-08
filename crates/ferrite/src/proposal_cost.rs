//! What an AI proposal to a project's source costs (U1-7, UX.md §12.12):
//! the program's size before and after (a build of each, the proposed file
//! read in place of the one on disk) and the T-states of the changed lines,
//! each instruction run once (a straight-line estimate: branches as the
//! zero flags take them, no contention).

use std::path::Path;

use zx::z80::{Bus, Z80};

use crate::project::{Built, Project};

/// The change in size and time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostDelta {
    /// The program's bytes after minus before.
    pub bytes: i64,
    /// The changed lines' T-states after minus before (None: the file has
    /// no lines in the debug info, e.g. data or an unused file).
    pub tstates: Option<i64>,
}

impl CostDelta {
    /// "+12 bytes, +38 T (the changed lines once each)".
    pub fn text(&self) -> String {
        let signed = |v: i64| if v > 0 { format!("+{v}") } else { v.to_string() };
        let bytes = format!("{} bytes", signed(self.bytes));
        match self.tstates {
            Some(t) => format!("{bytes}, {} T (the changed lines once each)", signed(t)),
            None => bytes,
        }
    }
}

/// The cost of replacing `path` (relative to the project) with `after`.
pub fn proposal_cost(dir: &Path, path: &str, after: &[u8]) -> Result<CostDelta, String> {
    let p = Project::open(dir)?;
    if !is_source(path) {
        return Err(format!("{path} is not a source file"));
    }
    let before = p.assemble().map_err(|f| format!("the project does not build now: {}", f.message))?;
    let next = p.assemble_replacing(path, after).map_err(|f| format!("with the change it does not build: {}", f.message))?;
    let size = |b: &Built| b.image.chunks.iter().map(|(_, d)| d.len() as i64).sum::<i64>();
    let old_text = String::from_utf8_lossy(&p.read(path).unwrap_or_default()).into_owned();
    let new_text = String::from_utf8_lossy(after).into_owned();
    let (removed, added) = changed_lines(&old_text, &new_text);
    let t_before = lines_tstates(&before, path, &removed);
    let t_after = lines_tstates(&next, path, &added);
    let tstates = match (t_before, t_after) {
        (None, None) => None,
        (a, b) => Some(b.unwrap_or(0) as i64 - a.unwrap_or(0) as i64),
    };
    Ok(CostDelta { bytes: size(&next) - size(&before), tstates })
}

/// A file the build compiles or assembles.
pub fn is_source(path: &str) -> bool {
    let l = path.to_ascii_lowercase();
    [".asm", ".s", ".z80", ".inc", ".c", ".h", ".bas"].iter().any(|e| l.ends_with(e))
}

/// The removed lines (numbers in the old text) and the added ones (in
/// the new text), 1-based.
fn changed_lines(old: &str, new: &str) -> (Vec<u32>, Vec<u32>) {
    use crate::ui::diff::Line;
    let d = crate::ui::diff::diff(old, new, 0);
    let (mut o, mut n) = (0u32, 0u32);
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    for l in &d.lines {
        match l {
            Line::Same(_) => {
                o += 1;
                n += 1;
            }
            Line::Skipped(k) => {
                o += *k as u32;
                n += *k as u32;
            }
            Line::Removed(_) => {
                o += 1;
                removed.push(o);
            }
            Line::Added(_) => {
                n += 1;
                added.push(n);
            }
        }
    }
    (removed, added)
}

/// The T-states of the code of `lines` of `path` in a build (None: no
/// code for them).
fn lines_tstates(b: &Built, path: &str, lines: &[u32]) -> Option<u32> {
    let info = &b.project.build.debug;
    let file = info.file_id(path)?;
    let mut mem = vec![0u8; 0x10000];
    for (a, d) in &b.image.chunks {
        for (i, v) in d.iter().enumerate() {
            mem[(*a as usize + i) & 0xFFFF] = *v;
        }
    }
    let mut total = None;
    for r in info.lines.iter().filter(|r| r.file == file && lines.contains(&r.line) && r.start.page == 0) {
        let (start, end) = (r.start.addr as u32, r.start.addr as u32 + r.len as u32);
        let mut pc = start;
        while pc < end {
            let (t, len) = instruction(&mem, pc as u16);
            *total.get_or_insert(0) += t;
            pc += len.max(1) as u32;
        }
    }
    total
}

/// One instruction at `pc`: its T-states (uncontended) and its length.
pub fn instruction(mem: &[u8], pc: u16) -> (u32, u16) {
    struct Count<'a> {
        mem: &'a [u8],
        t: u32,
    }
    impl Bus for Count<'_> {
        fn fetch(&mut self, addr: u16, _ir: u16) -> u8 {
            self.t += 4;
            self.mem[addr as usize]
        }
        fn read(&mut self, addr: u16) -> u8 {
            self.t += 3;
            self.mem[addr as usize]
        }
        fn write(&mut self, _addr: u16, _value: u8) {
            self.t += 3;
        }
        fn internal(&mut self, _addr: u16, n: u32) {
            self.t += n;
        }
        fn input(&mut self, _port: u16) -> u8 {
            self.t += 4;
            0xFF
        }
        fn output(&mut self, _port: u16, _value: u8) {
            self.t += 4;
        }
        fn int_ack(&mut self) -> u8 {
            0xFF
        }
        fn int_line(&mut self) -> bool {
            false
        }
    }
    let mut cpu = Z80::new();
    cpu.pc = pc;
    let mut bus = Count { mem, t: 0 };
    cpu.step(&mut bus);
    // The length: how far PC moved, unless it jumped.
    let len = cpu.pc.wrapping_sub(pc);
    let len = if (1..=4).contains(&len) { len } else { z80_len(mem, pc) };
    (bus.t, len)
}

/// An instruction's length when it jumped (step it again with the jump's
/// condition the other way is not needed: the bytes are the same).
fn z80_len(mem: &[u8], pc: u16) -> u16 {
    let op = mem[pc as usize];
    match op {
        // JR, DJNZ, JR cc: 2 bytes.
        0x10 | 0x18 | 0x20 | 0x28 | 0x30 | 0x38 => 2,
        // JP nn, JP cc, CALL, CALL cc: 3 bytes.
        0xC3 | 0xCD => 3,
        o if o & 0xC7 == 0xC2 || o & 0xC7 == 0xC4 => 3,
        // RST, RET, RET cc, JP (HL), RETI/RETN (ED xx: 2).
        0xED => 2,
        0xDD | 0xFD => 2,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instruction_timings() {
        let mut mem = vec![0u8; 0x10000];
        let at = |mem: &mut Vec<u8>, bytes: &[u8]| {
            mem[0x8000..0x8000 + bytes.len()].copy_from_slice(bytes);
            instruction(mem, 0x8000)
        };
        assert_eq!(at(&mut mem, &[0x00]), (4, 1)); // NOP
        assert_eq!(at(&mut mem, &[0x3E, 0x05]), (7, 2)); // LD A,5
        assert_eq!(at(&mut mem, &[0x21, 0x00, 0x40]), (10, 3)); // LD HL,$4000
        assert_eq!(at(&mut mem, &[0xDD, 0x7E, 0x01]), (19, 3)); // LD A,(IX+1)
        assert_eq!(at(&mut mem, &[0xD3, 0xFE]), (11, 2)); // OUT ($FE),A
        assert_eq!(at(&mut mem, &[0xCD, 0x00, 0x90]).1, 3); // CALL: jumps, 3 bytes
    }

    #[test]
    fn changed_line_numbers() {
        let (r, a) = changed_lines("a\nb\nc\nd\n", "a\nB\nc\nd\ne\n");
        assert_eq!(r, vec![2]);
        assert_eq!(a, vec![2, 5]);
    }

    /// A Minimal project: one more instruction is its bytes and T-states.
    #[test]
    fn a_proposal_to_a_project() {
        let dir = std::env::temp_dir().join(format!("ferrite-cost-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::project::create(&dir, crate::project::Template::Minimal).unwrap();
        let src = std::fs::read_to_string(dir.join("main.asm")).unwrap();
        let (first, rest) = src.split_once("halt").expect("a HALT in the template");
        let after = format!("{first}nop\n        ld a,(ix+1)\n        halt{rest}");
        let c = proposal_cost(&dir, "main.asm", after.as_bytes()).unwrap();
        assert_eq!(c, CostDelta { bytes: 4, tstates: Some(4 + 19) }, "{}", c.text());
        assert_eq!(c.text(), "+4 bytes, +23 T (the changed lines once each)");
        assert!(proposal_cost(&dir, "main.asm", b"this is not z80\n").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
