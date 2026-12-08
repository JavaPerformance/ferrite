//! The mixed view: source lines interleaved with the Z80 code they
//! became. Code inlined from a routine (`;@ inline`, C `inline`) is shown
//! at its call site: the caller's line, then the inlined routine's name and
//! its lines.

use zxc_debug::{Addr, DebugInfo};

/// One row of the mixed view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MixedRow {
    /// A source line (its text when the host has the file).
    Source { file: String, line: u32, text: Option<String> },
    /// Code inlined at the call site above: `callee`, called from
    /// `file:line`.
    Inline { callee: String, file: String, line: u32, depth: u32 },
    /// An instruction.
    Instr { addr: u16, bytes: Vec<u8>, text: String, stmt: bool, depth: u32 },
}

/// The mixed view of `start..end` (an address range of code). `source`
/// gives a file's text.
pub fn mixed(d: &DebugInfo, start: u16, end: u16, peek: &dyn Fn(u16) -> u8, source: &dyn Fn(&str) -> Option<String>) -> Vec<MixedRow> {
    let mut out = Vec::new();
    let mut cache: Vec<(String, Option<Vec<String>>)> = Vec::new();
    let mut text_of = |file: &str, line: u32| -> Option<String> {
        let i = match cache.iter().position(|(f, _)| f == file) {
            Some(i) => i,
            None => {
                cache.push((file.to_string(), source(file).map(|t| t.lines().map(str::to_string).collect())));
                cache.len() - 1
            }
        };
        cache[i].1.as_ref()?.get(line.checked_sub(1)? as usize).cloned()
    };
    let mut last: Option<(u32, u32, Option<u32>)> = None;
    let mut a = start;
    let mut guard = 0;
    while a < end && guard < 4096 {
        guard += 1;
        let row = d.line_at(Addr::flat(a));
        let key = row.map(|r| (r.file, r.line, r.inline));
        let mut depth = 0;
        if key != last && let Some(r) = row {
            // The inline chain, outermost call site first.
            let mut chain = Vec::new();
            let mut k = r.inline;
            while let Some(x) = k {
                let Some(s) = d.inline_sites.get(x as usize) else { break };
                chain.push(s);
                k = s.parent;
                if chain.len() > 16 {
                    break;
                }
            }
            chain.reverse();
            let prev_inline = last.and_then(|l| l.2);
            if r.inline != prev_inline {
                for (i, s) in chain.iter().enumerate() {
                    let file = d.files.get(s.file as usize).map_or_else(String::new, |f| f.path.clone());
                    // The call site's own line first (when it was not just shown).
                    if i == 0 && last.is_none_or(|l| l.0 != s.file || l.1 != s.line) {
                        let t = text_of(&file, s.line);
                        out.push(MixedRow::Source { file: file.clone(), line: s.line, text: t });
                    }
                    out.push(MixedRow::Inline { callee: s.callee.clone(), file, line: s.line, depth: i as u32 + 1 });
                }
            }
            depth = chain.len() as u32;
            if r.line != 0 {
                let file = d.files.get(r.file as usize).map_or_else(String::new, |f| f.path.clone());
                let t = text_of(&file, r.line);
                out.push(MixedRow::Source { file, line: r.line, text: t });
            }
        } else if let Some(r) = row {
            let mut k = r.inline;
            while let Some(x) = k {
                depth += 1;
                k = d.inline_sites.get(x as usize).and_then(|s| s.parent);
                if depth > 16 {
                    break;
                }
            }
        }
        last = key;
        let (text, len) = z80_text(peek, a);
        let len = len.max(1);
        let stmt = row.is_some_and(|r| r.is_stmt() && r.start.addr == a);
        out.push(MixedRow::Instr { addr: a, bytes: (0..len).map(|i| peek(a.wrapping_add(i))).collect(), text, stmt, depth });
        let next = a.wrapping_add(len);
        if next <= a {
            break;
        }
        a = next;
    }
    out
}

fn z80_text(peek: &dyn Fn(u16) -> u8, a: u16) -> (String, u16) {
    zx::z80::disassemble(peek, a)
}

/// The mixed view of the function containing `pc` (all its ranges).
pub fn mixed_function(d: &DebugInfo, pc: u16, peek: &dyn Fn(u16) -> u8, source: &dyn Fn(&str) -> Option<String>) -> Vec<MixedRow> {
    match d.function_at(Addr::flat(pc)) {
        Some(f) => {
            let mut out = Vec::new();
            for &(s, n) in &f.ranges {
                out.extend(mixed(d, s.addr, s.addr.saturating_add(n), peek, source));
            }
            out
        }
        // No function: the instructions around the PC with what lines
        // they have.
        None => mixed(d, pc, pc.saturating_add(48), peek, source),
    }
}

/// The mixed view as text (for the AI tools and tests): `  42 | x = x + 1;`
/// for a line, `     8012  21 34 12   ld hl,$1234` for an instruction.
pub fn render(rows: &[MixedRow], pc: Option<u16>) -> String {
    let mut s = String::new();
    for r in rows {
        match r {
            MixedRow::Source { file, line, text } => {
                s += &format!("{file}:{line}: {}\n", text.as_deref().unwrap_or("").trim_end());
            }
            MixedRow::Inline { callee, file, line, depth } => {
                s += &format!("{}[inlined {callee}, called at {file}:{line}]\n", "  ".repeat(*depth as usize));
            }
            MixedRow::Instr { addr, bytes, text, stmt, depth } => {
                let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
                let mark = if Some(*addr) == pc { "=>" } else if *stmt { " *" } else { "  " };
                s += &format!("{}{mark} {addr:04X}  {:<12} {text}\n", "  ".repeat(*depth as usize), hex.join(" "));
            }
        }
    }
    s
}
