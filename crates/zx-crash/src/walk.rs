//! The walk-back: from the crash to the bad control transfer, from its
//! target to the write that put it there, from the write to its line.

use zx::Machine;
use zx_history::{Hit, HitKind, History, Pos, SearchKind};
use zxc_debug::{Addr, DebugInfo, Location, Type};

use crate::scan::{Entry, Step, find_entry, paged_in_at, trace_before};
use crate::{CauseKind, CodeMap, Evidence, Near, Report, SignKind, SourceRef, TraceLine, Transfer, TransferKind};

/// Lines of the last instructions kept in the report.
const LAST: usize = 24;

/// Everything the walk needs to name lines.
struct Ctx<'a> {
    debug: Option<&'a DebugInfo>,
    read: &'a dyn Fn(&str) -> Option<String>,
    map: &'a CodeMap,
}

impl Ctx<'_> {
    fn source(&self, pc: u16) -> Option<SourceRef> {
        crate::source_of(self.debug?, pc, self.read)
    }

    /// "main.c:12 (`enemies[i] = 0;`)", or the address.
    fn place(&self, pc: u16) -> String {
        match self.source(pc) {
            Some(s) => match &s.text {
                Some(t) if !t.is_empty() => format!("{} `{t}`", s.at()),
                _ => s.at(),
            },
            None => format!("${pc:04X}"),
        }
    }

    /// An instruction's text with addresses named: `CALL spawn_wave`.
    fn named(&self, text: &str) -> String {
        let Some(d) = self.debug else { return text.to_string() };
        let mut out = String::new();
        let mut rest = text;
        while let Some(i) = rest.find('$') {
            out.push_str(&rest[..i]);
            let hex = &rest[i + 1..];
            let n = hex.chars().take_while(|c| c.is_ascii_hexdigit()).count();
            let name = (n == 4)
                .then(|| u16::from_str_radix(&hex[..4], 16).ok())
                .flatten()
                .and_then(|a| {
                    d.functions.iter().find(|f| f.entry == Addr::flat(a)).map(|f| f.name.clone()).or_else(|| {
                        d.symbols.iter().find(|s| s.addr == Addr::flat(a) && s.kind == zxc_debug::SymKind::Code).map(|s| s.name.clone())
                    })
                });
            match name {
                Some(nm) => out.push_str(&nm),
                None => {
                    out.push('$');
                    out.push_str(&hex[..n]);
                }
            }
            rest = &hex[n..];
        }
        out.push_str(rest);
        out
    }

    fn function(&self, pc: u16) -> Option<String> {
        self.debug?.function_at(Addr::flat(pc)).map(|f| f.name.clone())
    }

    /// What memory is at `a`, in words.
    fn what_is(&self, a: u16, bank: Option<u8>) -> String {
        if a == 0 {
            return "$0000 (the reset address)".into();
        }
        if (0x4000..0x5800).contains(&a) {
            return format!("${a:04X} (screen memory)");
        }
        if (0x5800..0x5B00).contains(&a) {
            return format!("${a:04X} (the screen's attributes)");
        }
        if (0x386E..0x3D00).contains(&a) {
            return format!("${a:04X} (the ROM's empty space)");
        }
        if a >= 0xC000
            && let Some(b) = bank
        {
            let banks = self.map.banks_at(a);
            if !banks.is_empty() && !banks.contains(&b) {
                return format!("${a:04X} with RAM bank {b} paged in (the code there is in bank {})", list(&banks));
            }
            return format!("${a:04X} (RAM bank {b})");
        }
        format!("${a:04X} (not the program's code)")
    }
}

fn list(banks: &[u8]) -> String {
    banks.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(" or ")
}

/// Disassemble a step's instruction from the bytes it had.
fn dis(s: &Step) -> String {
    let op = s.op;
    let pc = s.pc;
    z80::disassemble(|a| op[(a.wrapping_sub(pc) as usize) & 3], pc).0
}

/// A write found in the history, located to its instruction.
#[derive(Clone, Debug)]
struct Write {
    hit: Hit,
    /// Just after the write (S4's "Go").
    at: Pos,
    op: [u8; 4],
    instr: String,
    ix: u16,
    sp: u16,
}

impl Write {
    fn is_cpu(&self) -> bool {
        self.hit.kind == HitKind::Cpu
    }
    fn is_push(&self) -> bool {
        let o = self.op;
        matches!(o[0], 0xC5 | 0xD5 | 0xE5 | 0xF5) || (matches!(o[0], 0xDD | 0xFD) && o[1] == 0xE5)
    }
    fn is_call(&self) -> bool {
        let o = self.op[0];
        o == 0xCD || (o & 0xC7) == 0xC4 || (o & 0xC7) == 0xC7
    }
}

/// The last `n` writes to `addr` before `from`, newest first, each
/// located (the machine is left anywhere).
fn writes(h: &mut History, m: &mut Machine, from: Pos, addr: u16, n: usize) -> Result<Vec<Write>, String> {
    h.seek(m, from)?;
    let hits = h.search_all(m, SearchKind::Writes(n), addr)?;
    let mut out = Vec::new();
    for hit in hits {
        let (at, op, instr, ix, sp) = match hit.kind {
            HitKind::Cpu => {
                let at = h.locate_write(m, &hit).unwrap_or(hit.pos);
                let pc = hit.pc;
                let op = [m.peek(pc), m.peek(pc.wrapping_add(1)), m.peek(pc.wrapping_add(2)), m.peek(pc.wrapping_add(3))];
                (at, op, m.disassemble(pc).0, m.cpu().ix, m.cpu().sp)
            }
            _ => (hit.pos, [0; 4], String::new(), 0, 0),
        };
        out.push(Write { hit, at, op, instr, ix, sp });
    }
    Ok(out)
}

/// The newest of two write lists (the two bytes of a word).
fn newest(a: &[Write], b: &[Write]) -> Option<Write> {
    let key = |w: &Write| (w.hit.pos.frame, w.at, w.hit.t);
    a.first().into_iter().chain(b.first()).max_by_key(|w| key(w)).cloned()
}

/// The register a JP (r) or OUT reads, by name and value.
fn reg16(s: &Step, r: &str) -> u16 {
    match r {
        "HL" => s.hl,
        "IX" => s.ix,
        "IY" => s.iy,
        "BC" => s.bc,
        "DE" => s.de,
        _ => 0,
    }
}

fn reg8(s: &Step, r: u8) -> u8 {
    match r {
        0 => (s.bc >> 8) as u8,
        1 => s.bc as u8,
        2 => (s.de >> 8) as u8,
        3 => s.de as u8,
        4 => (s.hl >> 8) as u8,
        5 => s.hl as u8,
        _ => s.a(),
    }
}

const REG8: [&str; 8] = ["B", "C", "D", "E", "H", "L", "(HL)", "A"];

/// What kind of transfer the step `t` made into `to`.
fn classify(t: &Step, to: &Step) -> (TransferKind, Option<&'static str>) {
    let o = t.op;
    // An interrupt: the step pushed its own address and went elsewhere.
    let pushed_self = to.sp == t.sp.wrapping_sub(2) && to.top == t.pc;
    let is_call = o[0] == 0xCD || (o[0] & 0xC7) == 0xC4;
    let is_rst = (o[0] & 0xC7) == 0xC7;
    if pushed_self && !is_call && !is_rst {
        return (TransferKind::Interrupt, None);
    }
    match o[0] {
        0xC9 => (TransferKind::Ret, None),
        x if (x & 0xC7) == 0xC0 => (TransferKind::Ret, None),
        0xED if (o[1] & 0xC7) == 0x45 => (TransferKind::Ret, None),
        0xE9 => (TransferKind::JumpRegister, Some("HL")),
        0xDD if o[1] == 0xE9 => (TransferKind::JumpRegister, Some("IX")),
        0xFD if o[1] == 0xE9 => (TransferKind::JumpRegister, Some("IY")),
        0xC3 | 0x18 | 0x10 | 0x20 | 0x28 | 0x30 | 0x38 => (TransferKind::Jump, None),
        x if (x & 0xC7) == 0xC2 => (TransferKind::Jump, None),
        _ if is_call => (TransferKind::Call, None),
        _ if is_rst => (TransferKind::Rst, None),
        _ => (TransferKind::FallThrough, None),
    }
}

/// The variable a write to `addr` (by the instruction at `pc`, with these
/// frame registers) was meant for: the nearest one that ends at or before
/// `addr`, within 64 bytes.
fn near_variable(d: &DebugInfo, pc: u16, ix: u16, sp: u16, addr: u16, line: Option<&str>) -> Option<Near> {
    let mut best: Option<(Near, (bool, bool, i64))> = None;
    for (v, loc) in d.visible_variables(Addr::flat(pc)) {
        let var = &d.variables[v as usize];
        let start = match loc {
            Location::Static(a) => a.addr,
            Location::Frame(zxc_debug::FrameReg::Ix, off) => ix.wrapping_add(off as u16),
            Location::Frame(zxc_debug::FrameReg::Sp, off) => sp.wrapping_add(off as u16),
            _ => continue,
        };
        let size = d.size_of(var.ty);
        if size == 0 {
            continue;
        }
        let end = start as u32 + size;
        let a = addr as u32;
        if a < end || a >= end + 64 || (start as u32) > a {
            continue;
        }
        let past = a - end;
        let index = match resolve(d, var.ty) {
            Type::Array { elem, dims } if dims.len() == 1 => {
                let es = d.size_of(*elem).max(1);
                Some(((a - start as u32) / es, dims[0].count))
            }
            _ => None,
        };
        // The variable the line indexes comes first, then arrays, then the
        // nearest.
        let named = line.is_some_and(|l| mentions(l, &var.name));
        let key = (named, index.is_some(), -(past as i64));
        if best.as_ref().is_some_and(|(_, k)| *k >= key) {
            continue;
        }
        best = Some((Near { name: var.name.clone(), ty: type_name(d, var.ty), addr: start, size, past_end: past, index }, key));
    }
    best.map(|(n, _)| n)
}

/// Does source line `l` use the identifier `name`?
fn mentions(l: &str, name: &str) -> bool {
    let b = l.as_bytes();
    let id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    l.match_indices(name).any(|(i, _)| {
        let before = i == 0 || !id(b[i - 1]);
        let after = b.get(i + name.len()).is_none_or(|&c| !id(c));
        before && after
    })
}

fn resolve(d: &DebugInfo, t: u32) -> &Type {
    let mut t = t;
    for _ in 0..16 {
        match &d.types[t as usize] {
            Type::Typedef { ty, .. } => t = *ty,
            other => return other,
        }
    }
    &d.types[t as usize]
}

fn type_name(d: &DebugInfo, t: u32) -> String {
    match &d.types[t as usize] {
        Type::Void => "void".into(),
        Type::Int { name, .. } => name.clone(),
        Type::Bool => "bool".into(),
        Type::Char { signed } => if *signed { "signed char" } else { "char" }.into(),
        Type::Fixed => "fixed".into(),
        Type::Float => "float".into(),
        Type::Pointer { to } => format!("{}*", to.map_or("void".into(), |t| type_name(d, t))),
        Type::Array { elem, dims } => {
            format!("{}{}", type_name(d, *elem), dims.iter().map(|x| format!("[{}]", x.count)).collect::<String>())
        }
        Type::Struct { name, .. } | Type::Enum { name, .. } | Type::Typedef { name, .. } => name.clone(),
        _ => "value".into(),
    }
}

fn ev(what: String, pos: Pos, pc: Option<u16>, source: Option<SourceRef>) -> Evidence {
    Evidence { what, frame: pos.frame, sub: pos.sub, pc, source }
}

/// Walk back from where the machine is (it must be on the history's
/// timeline: the newest moment, or a moment seeked to) to the cause of
/// the crash `sign`. `read` gives a source file's text by its
/// project-relative path (for quoting lines). The machine is put back
/// where it was.
pub fn walk_back(
    h: &mut History,
    m: &mut Machine,
    map: &CodeMap,
    debug: Option<&DebugInfo>,
    sign: SignKind,
    read: &dyn Fn(&str) -> Option<String>,
) -> Result<Report, String> {
    if h.keyframe_count() == 0 {
        return Err("Nothing is recorded: the walk-back needs the session history (Rewind on)".into());
    }
    let noticed = h.position();
    let here = Step::of(m, noticed);
    let cx = Ctx { debug, read, map };
    let r = walk(h, m, &cx, sign, noticed, here);
    h.seek(m, noticed)?;
    r
}

fn walk(h: &mut History, m: &mut Machine, cx: &Ctx, sign: SignKind, noticed: Pos, here: Step) -> Result<Report, String> {
    let mut rep = Report {
        sign,
        noticed_frame: noticed.frame,
        noticed_sub: noticed.sub,
        transfer: None,
        cause: CauseKind::Unknown,
        culprit: None,
        culprit_pc: None,
        culprit_frame: None,
        culprit_sub: None,
        near: None,
        evidence: Vec::new(),
        last: Vec::new(),
        summary: String::new(),
    };
    let entry = find_entry(h, m, cx.map, noticed)?;
    let Some(entry) = entry.filter(|e| !e.before.is_empty()) else {
        // No step into bad memory in the recording.
        let steps = trace_before(h, m, noticed, LAST)?;
        rep.last = lines(cx, &steps, None);
        if sign == SignKind::DiHalt {
            let pc = if m.peek(here.pc) == 0x76 { here.pc } else { here.pc.wrapping_sub(1) };
            rep.cause = CauseKind::StoppedItself;
            set_culprit(&mut rep, cx, pc, noticed);
            rep.evidence.push(ev(format!("HALT at {} with interrupts off", cx.place(pc)), noticed, Some(pc), cx.source(pc)));
            rep.summary = format!(
                "{} at {}{}. Interrupts were off, so nothing could wake it: the program stopped itself there.",
                sign.words(),
                cx.place(pc),
                cx.function(pc).map(|f| format!(" in `{f}`")).unwrap_or_default()
            );
        } else {
            rep.summary = format!(
                "{} (at ${:04X}), but the recorded history shows no jump into memory that is not code before it.",
                sign.words(),
                here.pc
            );
        }
        return Ok(rep);
    };
    let t = *entry.before.last().unwrap();
    let to = entry.at;
    let (kind, reg) = classify(&t, &to);
    let transfer = Transfer {
        kind: kind.clone(),
        pc: t.pc,
        instruction: cx.named(&dis(&t)),
        target: to.pc,
        frame: t.pos.frame,
        sub: t.pos.sub,
        source: cx.source(t.pc),
        sp: t.sp,
        bank: t.bank,
    };
    rep.last = lines(cx, &entry.before, Some(&to));
    let at_fn = cx.function(t.pc).map(|f| format!("`{f}`")).unwrap_or_else(|| format!("the code at ${:04X}", t.pc));
    let target_words = cx.what_is(to.pc, to.bank);
    rep.evidence.push(ev(
        format!("{} at {} went to {target_words}", transfer.instruction, cx.place(t.pc)),
        t.pos,
        Some(t.pc),
        transfer.source.clone(),
    ));
    let head = match kind {
        TransferKind::Ret => format!("{}: {at_fn} returned to {target_words}, with {} at {}", sign.words(), transfer.instruction, cx.place(t.pc)),
        TransferKind::Interrupt => format!("{}: an interrupt at ${:04X} went to {target_words}", sign.words(), t.pc),
        TransferKind::FallThrough => format!("{}: execution ran on from {} into {target_words}", sign.words(), cx.place(t.pc)),
        _ => format!("{}: {} at {} went to {target_words}", sign.words(), transfer.instruction, cx.place(t.pc)),
    };
    rep.transfer = Some(transfer);
    let tail = match kind {
        TransferKind::Ret => ret_cause(h, m, cx, &mut rep, &t, &to)?,
        TransferKind::JumpRegister => reg_cause(h, m, cx, &mut rep, &entry, reg.unwrap_or("HL"))?,
        TransferKind::Jump | TransferKind::Call | TransferKind::Rst => jump_cause(h, m, cx, &mut rep, &entry)?,
        TransferKind::Interrupt => {
            rep.cause = CauseKind::BadInterrupt;
            format!("An interrupt in IM {} mode jumped there: check the IM 2 table and the I register.", 2)
        }
        TransferKind::FallThrough => {
            rep.cause = CauseKind::RanOffTheEnd;
            set_culprit(&mut rep, cx, t.pc, t.pos);
            format!(
                "{} is the last instruction of the code there and it is not a jump or a return: a RET or JP is missing after it.",
                cx.place(t.pc)
            )
        }
    };
    if entry.count > 1 {
        rep.evidence.push(ev(
            format!("{} more jumps into memory that is not code followed it before the crash was noticed", entry.count - 1),
            to.pos,
            Some(to.pc),
            None,
        ));
    }
    rep.evidence.sort_by_key(|e| (e.frame, e.sub));
    rep.summary = format!("{head}. {tail}");
    Ok(rep)
}

fn set_culprit(rep: &mut Report, cx: &Ctx, pc: u16, at: Pos) {
    rep.culprit = cx.source(pc);
    rep.culprit_pc = Some(pc);
    rep.culprit_frame = Some(at.frame);
    rep.culprit_sub = Some(at.sub);
}

fn lines(cx: &Ctx, steps: &[Step], last: Option<&Step>) -> Vec<TraceLine> {
    let start = steps.len().saturating_sub(LAST);
    steps[start..]
        .iter()
        .chain(last)
        .map(|s| TraceLine {
            frame: s.pos.frame,
            sub: s.pos.sub,
            pc: s.pc,
            instruction: cx.named(&dis(s)),
            sp: s.sp,
            top: s.top,
            bank: s.bank,
            source: cx.source(s.pc).map(|r| r.at()),
        })
        .collect()
}

/// A RET: where did the word on the stack come from?
fn ret_cause(h: &mut History, m: &mut Machine, cx: &Ctx, rep: &mut Report, t: &Step, to: &Step) -> Result<String, String> {
    let slot = t.sp;
    let lo = writes(h, m, t.pos, slot, 3)?;
    let hi = writes(h, m, t.pos, slot.wrapping_add(1), 3)?;
    let Some(w) = newest(&lo, &hi) else {
        return Ok(format!("Nothing wrote the stack slot ${slot:04X} in the recorded history."));
    };
    if !w.is_cpu() {
        let how = match &w.hit.kind {
            HitKind::Outside(_, l) => format!("by {l}, from outside the program"),
            HitKind::Load(l) => format!("by nothing since {l}"),
            HitKind::Turbo => "during a frame at turbo speed".into(),
            _ => "by the machine".into(),
        };
        return Ok(format!("The stack slot ${slot:04X} held ${:04X}; it was last changed {how}.", to.pc));
    }
    let wpc = w.hit.pc;
    let wsrc = cx.source(wpc);
    set_culprit(rep, cx, wpc, w.at);
    if w.is_push() {
        rep.cause = CauseKind::StackImbalance;
        rep.evidence.push(ev(
            format!("{} at {} put ${:04X} on the stack at ${slot:04X}, and nothing took it off", cx.named(&w.instr), cx.place(wpc), to.pc),
            w.at,
            Some(wpc),
            wsrc,
        ));
        let f = cx.function(t.pc).map(|f| format!("`{f}`")).unwrap_or_else(|| "the routine".into());
        return Ok(format!(
            "The word it returned to was not a return address: {} at {} pushed ${:04X} and {f} returned without popping it (a stack imbalance: more pushes than pops).",
            cx.named(&w.instr),
            cx.place(wpc),
            to.pc
        ));
    }
    if w.is_call() {
        rep.cause = CauseKind::BadTarget;
        rep.evidence.push(ev(format!("{} at {} pushed the return address ${:04X}", cx.named(&w.instr), cx.place(wpc), to.pc), w.at, Some(wpc), wsrc));
        return Ok(format!("The return address was the one {} at {} pushed: the code after that call is not code.", cx.named(&w.instr), cx.place(wpc)));
    }
    rep.cause = CauseKind::ReturnAddressOverwritten;
    // The original return address: the older write that was a CALL.
    let older = lo.iter().chain(hi.iter()).filter(|x| x.is_cpu() && x.is_call()).max_by_key(|x| (x.hit.pos.frame, x.at, x.hit.t));
    let mut pushed = String::new();
    if let Some(c) = older {
        let ret = c.hit.pc.wrapping_add(if c.op[0] & 0xC7 == 0xC7 { 1 } else { 3 });
        rep.evidence.push(ev(
            format!("{} at {} pushed the return address ${ret:04X} at ${slot:04X}", cx.named(&c.instr), cx.place(c.hit.pc)),
            c.at,
            Some(c.hit.pc),
            cx.source(c.hit.pc),
        ));
        pushed = format!(" (pushed by {} at {})", cx.named(&c.instr), cx.place(c.hit.pc));
    }
    let line_text = wsrc.as_ref().and_then(|s| s.text.clone());
    let near = cx.debug.and_then(|d| near_variable(d, wpc, w.ix, w.sp, slot, line_text.as_deref()));
    rep.evidence.push(ev(
        format!("{} at {} wrote ${:02X} over the return address at ${:04X}", cx.named(&w.instr), cx.place(wpc), w.hit.new, w.hit.addr),
        w.at,
        Some(wpc),
        wsrc,
    ));
    let mut s = format!(
        "Its return address on the stack at ${slot:04X}{pushed} was overwritten with ${:04X} by {} at {}",
        to.pc,
        cx.named(&w.instr),
        cx.place(wpc)
    );
    if let Some(n) = &near {
        match n.index {
            Some((i, count)) => s += &format!(
                ": that write went {} past the end of `{}` ({}, {} bytes at ${:04X}), as element {i} of {count}",
                bytes(n.past_end),
                n.name,
                n.ty,
                n.size,
                n.addr
            ),
            None => s += &format!(": {} past the end of `{}` ({}, {} bytes)", bytes(n.past_end), n.name, n.ty, n.size),
        }
    }
    rep.near = near;
    s.push('.');
    Ok(s)
}

fn bytes(n: u32) -> String {
    match n {
        0 => "just".into(),
        1 => "1 byte".into(),
        n => format!("{n} bytes"),
    }
}

/// JP (HL) and the like: which instruction set the register, and from
/// where.
fn reg_cause(h: &mut History, m: &mut Machine, cx: &Ctx, rep: &mut Report, e: &Entry, reg: &str) -> Result<String, String> {
    let target = e.at.pc;
    let b = &e.before;
    let setter = (0..b.len().saturating_sub(1)).rev().find(|&i| reg16(&b[i + 1], reg) == target && reg16(&b[i], reg) != target);
    let Some(i) = setter else {
        rep.cause = CauseKind::BadRegister;
        return Ok(format!("{reg} held ${target:04X} for all of the last {} instructions.", b.len()));
    };
    let s = b[i];
    rep.cause = CauseKind::BadRegister;
    set_culprit(rep, cx, s.pc, s.pos);
    rep.evidence.push(ev(format!("{} at {} set {reg} to ${target:04X}", cx.named(&dis(&s)), cx.place(s.pc)), s.pos, Some(s.pc), cx.source(s.pc)));
    // From memory: POP, or LD rr,(nn).
    let o = s.op;
    let from = match (o[0], o[1]) {
        (0xE1, _) | (0xDD, 0xE1) | (0xFD, 0xE1) => Some(s.sp),
        (0x2A, _) => Some(o[1] as u16 | (o[2] as u16) << 8),
        (0xED, 0x6B) | (0xDD, 0x2A) | (0xFD, 0x2A) => Some(o[2] as u16 | (o[3] as u16) << 8),
        _ => None,
    };
    let mut out = format!("{reg} was set to ${target:04X} by {} at {}", cx.named(&dis(&s)), cx.place(s.pc));
    if let Some(a) = from {
        let lo = writes(h, m, s.pos, a, 1)?;
        let hi = writes(h, m, s.pos, a.wrapping_add(1), 1)?;
        if let Some(w) = newest(&lo, &hi).filter(|w| w.is_cpu()) {
            set_culprit(rep, cx, w.hit.pc, w.at);
            rep.evidence.push(ev(
                format!("{} at {} wrote ${:02X} at ${:04X}", cx.named(&w.instr), cx.place(w.hit.pc), w.hit.new, w.hit.addr),
                w.at,
                Some(w.hit.pc),
                cx.source(w.hit.pc),
            ));
            out += &format!(", which read it from ${a:04X}, last written by {} at {}", cx.named(&w.instr), cx.place(w.hit.pc));
        }
    }
    out.push('.');
    Ok(out)
}

/// A jump, call or RST with the target in the instruction.
fn jump_cause(h: &mut History, m: &mut Machine, cx: &Ctx, rep: &mut Report, e: &Entry) -> Result<String, String> {
    let t = *e.before.last().unwrap();
    let target = e.at.pc;
    let banks = cx.map.banks_at(target);
    if let Some(bank) = t.bank
        && target >= 0xC000
        && !banks.is_empty()
        && !banks.contains(&bank)
    {
        rep.cause = CauseKind::WrongBank;
        return wrong_bank(h, m, cx, rep, e, bank, &banks);
    }
    // Were the jump's bytes written at run time?
    let ws = writes(h, m, t.pos, t.pc.wrapping_add(1), 1)?;
    if let Some(w) = ws.first().filter(|w| w.is_cpu()) {
        rep.cause = CauseKind::CodeOverwritten;
        set_culprit(rep, cx, w.hit.pc, w.at);
        rep.evidence.push(ev(
            format!("{} at {} changed the jump's target byte at ${:04X} to ${:02X}", cx.named(&w.instr), cx.place(w.hit.pc), w.hit.addr, w.hit.new),
            w.at,
            Some(w.hit.pc),
            cx.source(w.hit.pc),
        ));
        return Ok(format!(
            "The jump's target was changed while the program ran, by {} at {}.",
            cx.named(&w.instr),
            cx.place(w.hit.pc)
        ));
    }
    rep.cause = CauseKind::BadTarget;
    set_culprit(rep, cx, t.pc, t.pos);
    Ok(if target == 0 {
        "The instruction itself jumps to $0000, which restarts the machine.".to_string()
    } else {
        format!("The target ${target:04X} is written in the instruction itself, and it is not code.")
    })
}

fn wrong_bank(h: &mut History, m: &mut Machine, cx: &Ctx, rep: &mut Report, e: &Entry, bank: u8, want: &[u8]) -> Result<String, String> {
    let t = *e.before.last().unwrap();
    let mut s = format!("Bank {bank} had been paged in instead of bank {}", list(want));
    // The OUT that paged it: in the last instructions, or further back.
    let b = &e.before;
    let (out_step, before): (Step, Vec<Step>) = match (0..b.len().saturating_sub(1)).rev().find(|&i| b[i + 1].bank == Some(bank) && b[i].bank != Some(bank)) {
        Some(i) => (b[i], b[..i].to_vec()),
        None => match paged_in_at(h, m, t.pos, bank)? {
            Some(p) => {
                let before = trace_before(h, m, p, 64)?;
                (Step::of(m, p), before)
            }
            None => {
                set_culprit(rep, cx, t.pc, t.pos);
                s += &format!(" (it was paged in for all of the recording). {} at {} is where it went wrong.", cx.named(&dis(&t)), cx.place(t.pc));
                return Ok(s);
            }
        },
    };
    let o = out_step.op;
    // The register written to the port.
    let r = match (o[0], o[1]) {
        (0xED, x) if (x & 0xC7) == 0x41 => Some((x >> 3) & 7),
        (0xD3, _) => Some(7),
        _ => None,
    };
    let value = r.map(|r| reg8(&out_step, r));
    rep.evidence.push(ev(
        format!(
            "{} at {} paged in RAM bank {bank}{}",
            cx.named(&dis(&out_step)),
            cx.place(out_step.pc),
            value.map(|v| format!(" (wrote ${v:02X} to $7FFD)")).unwrap_or_default()
        ),
        out_step.pos,
        Some(out_step.pc),
        cx.source(out_step.pc),
    ));
    set_culprit(rep, cx, out_step.pc, out_step.pos);
    s += &format!(" by {} at {}", cx.named(&dis(&out_step)), cx.place(out_step.pc));
    // Where the bank number in that register came from: the last
    // instruction that made its low three bits the bank.
    if let Some(r) = r {
        let mut all = before;
        all.push(out_step);
        let setter = (0..all.len().saturating_sub(1)).rev().find(|&i| reg8(&all[i + 1], r) & 7 == bank && reg8(&all[i], r) & 7 != bank);
        if let Some(i) = setter {
            let st = all[i];
            rep.evidence.push(ev(
                format!("{} at {} set the bank number {bank} in {}", cx.named(&dis(&st)), cx.place(st.pc), REG8[r as usize]),
                st.pos,
                Some(st.pc),
                cx.source(st.pc),
            ));
            if cx.source(st.pc).is_some() {
                set_culprit(rep, cx, st.pc, st.pos);
            }
            s += &format!(", with the bank number {bank} from {} at {}", cx.named(&dis(&st)), cx.place(st.pc));
        }
    }
    s.push('.');
    Ok(s)
}
