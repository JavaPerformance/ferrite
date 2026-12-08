//! Inspecting a stop: the call stack with arguments, typed locals and
//! globals, watches and hover (all through `zxc_debug::expr`). A value the
//! build does not keep at the address shows as optimised out, never as a
//! guess.

use zxc_debug::expr::{self, Place, Scope, Shown, Ty};
use zxc_debug::{Addr, DebugInfo, Regs};

use crate::{Engine, syntax_at};

/// One frame of the call stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub index: usize,
    pub function: Option<String>,
    pub file: Option<String>,
    pub line: u32,
    pub pc: u16,
    pub sp: u16,
    pub ix: u16,
    /// Found by the unwind table (false: a heuristic, asm without it).
    pub exact: bool,
    /// A routine inlined into the frame below (a virtual frame).
    pub inline: bool,
    /// The function's parameters and their values in this frame.
    pub args: Vec<Shown>,
}

impl Frame {
    /// `update(p = $8123, n = 3) at game.c:42`.
    pub fn describe(&self) -> String {
        let args: Vec<String> =
            self.args.iter().map(|a| format!("{} = {}", a.name, a.value.as_deref().unwrap_or_else(|e| e.as_str()))).collect();
        let name = self.function.clone().unwrap_or_else(|| format!("${:04X}", self.pc));
        let at = match &self.file {
            Some(f) => format!(" at {f}:{}", self.line),
            None => String::new(),
        };
        format!("{name}({}){at}{}", args.join(", "), if self.inline { " [inlined]" } else { "" })
    }
}

/// The registers of a frame: frame 0 has them all; an outer frame only
/// PC, SP and IX (register-held values are optimised out there), and its
/// PC is looked up inside the call (the return address may already be the
/// next line).
fn frame_regs(f: &Frame, top: &Regs) -> (Regs, bool) {
    if f.pc == top.pc && f.sp == top.sp {
        (*top, false)
    } else {
        (Regs { pc: f.pc.wrapping_sub(1), sp: f.sp, ix: f.ix, ..Default::default() }, true)
    }
}

impl Engine {
    /// The call stack, innermost first, with each function's arguments.
    pub fn stack(&self, r: &Regs, mem: &dyn Fn(u16) -> u8) -> Vec<Frame> {
        let Some(d) = self.info.as_deref() else {
            return vec![Frame { index: 0, function: None, file: None, line: 0, pc: r.pc, sp: r.sp, ix: r.ix, exact: false, inline: false, args: Vec::new() }];
        };
        let raw = d.unwind(r, mem);
        let mut out: Vec<Frame> = Vec::new();
        for (i, f) in raw.iter().enumerate() {
            // Inlined routines come before their caller at the same PC.
            let inline = raw.get(i + 1).is_some_and(|n| n.pc == f.pc && n.sp == f.sp);
            let mut fr = Frame {
                index: i,
                function: f.function.clone(),
                file: f.file.clone(),
                line: f.line,
                pc: f.pc,
                sp: f.sp,
                ix: f.ix,
                exact: f.exact,
                inline,
                args: Vec::new(),
            };
            let (fregs, outer) = frame_regs(&fr, r);
            if outer && !inline {
                // The call's line, not the return address's.
                if let Some(row) = d.line_at(Addr::flat(fregs.pc)).filter(|x| x.line != 0) {
                    fr.file = d.files.get(row.file as usize).map(|x| x.path.clone());
                    fr.line = row.line;
                }
            }
            if !inline && let Some(func) = d.function_at(Addr::flat(fregs.pc)) {
                let scope = Scope { regs: fregs, mem, outer };
                let syntax = syntax_at(d, fregs.pc);
                for &p in &func.params {
                    let name = &d.variables[p as usize].name;
                    let mut s = expr::evaluate(d, name, syntax, &scope);
                    s.name = name.clone();
                    fr.args.push(s);
                }
            }
            out.push(fr);
        }
        out
    }

    fn scope_of<'a>(&self, frames: &[Frame], frame: usize, r: &Regs, mem: &'a dyn Fn(u16) -> u8) -> Scope<'a> {
        match frames.get(frame) {
            Some(f) => {
                let (regs, outer) = frame_regs(f, r);
                Scope { regs, mem, outer }
            }
            None => Scope { regs: *r, mem, outer: false },
        }
    }

    /// The local variables (and parameters) of a frame of the call stack,
    /// innermost scope first.
    pub fn locals(&self, r: &Regs, mem: &dyn Fn(u16) -> u8, frame: usize) -> Vec<Shown> {
        let Some(d) = self.info.as_deref() else { return Vec::new() };
        let frames = if frame == 0 { Vec::new() } else { self.stack(r, mem) };
        let scope = self.scope_of(&frames, frame, r, mem);
        expr::locals(d, &scope, false)
    }

    /// The program's global variables (and `;@ var` data).
    pub fn globals(&self, r: &Regs, mem: &dyn Fn(u16) -> u8) -> Vec<Shown> {
        let Some(d) = self.info.as_deref() else { return Vec::new() };
        let scope = Scope { regs: *r, mem, outer: false };
        expr::locals(d, &scope, true)
    }

    /// A watch: an expression in the frame's language, evaluated in that
    /// frame.
    pub fn evaluate(&self, text: &str, r: &Regs, mem: &dyn Fn(u16) -> u8, frame: usize) -> Shown {
        let Some(d) = self.info.as_deref() else {
            return Shown { name: text.to_string(), type_name: String::new(), value: Err("no build".into()), children: None };
        };
        let frames = if frame == 0 { Vec::new() } else { self.stack(r, mem) };
        let scope = self.scope_of(&frames, frame, r, mem);
        expr::evaluate(d, text, syntax_at(d, scope.regs.pc), &scope)
    }

    /// The parts of an expandable value.
    pub fn expand(&self, ty: &Ty, place: &Place, mem: &dyn Fn(u16) -> u8) -> Vec<Shown> {
        match self.info.as_deref() {
            Some(d) => expr::expand(d, ty, place, mem),
            None => Vec::new(),
        }
    }

    /// The value under the mouse: the variable (with its `.field`,
    /// `->field` and index chain) at column `col` of a line, evaluated in
    /// the frame. `None` when there is no variable there.
    pub fn hover(&self, line_text: &str, col: usize, r: &Regs, mem: &dyn Fn(u16) -> u8, frame: usize) -> Option<Shown> {
        self.info.as_deref()?;
        let text = hover_text(line_text, col)?;
        let s = self.evaluate(&text, r, mem, frame);
        match &s.value {
            Err(e) if e.starts_with("no variable") || e.contains("expected") || e.starts_with("unexpected") => None,
            _ => Some(s),
        }
    }
}

/// The expression under column `col`: an identifier with the member
/// chain before it (`p->pos.x` from anywhere on `x`) and the index after
/// it (`grid[3]`, BASIC `grid(3, 4)`).
pub fn hover_text(line: &str, col: usize) -> Option<String> {
    let b: Vec<char> = line.chars().collect();
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    if col >= b.len() || !word(b[col]) {
        return None;
    }
    let mut s = col;
    while s > 0 && word(b[s - 1]) {
        s -= 1;
    }
    let mut e = col;
    while e < b.len() && word(b[e]) {
        e += 1;
    }
    if b[s].is_ascii_digit() {
        return None;
    }
    // The member chain before: `a.b`, `a->b`, `a[i].b`.
    loop {
        if s >= 1 && b[s - 1] == '.' {
            s -= 1;
        } else if s >= 2 && b[s - 1] == '>' && b[s - 2] == '-' {
            s -= 2;
        } else {
            break;
        }
        // Skip a closing index `]` or `)` before the dot.
        while s > 0 && (b[s - 1] == ']' || b[s - 1] == ')') {
            let close = b[s - 1];
            let open = if close == ']' { '[' } else { '(' };
            let mut depth = 0;
            let mut k = s;
            while k > 0 {
                k -= 1;
                if b[k] == close {
                    depth += 1;
                } else if b[k] == open {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            s = k;
        }
        while s > 0 && word(b[s - 1]) {
            s -= 1;
        }
    }
    // An index right after (only when the cursor is on the array's name).
    if e < b.len() && (b[e] == '[' || b[e] == '(') {
        let open = b[e];
        let close = if open == '[' { ']' } else { ')' };
        let mut depth = 0;
        let mut k = e;
        while k < b.len() {
            if b[k] == open {
                depth += 1;
            } else if b[k] == close {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            k += 1;
        }
        if k < b.len() {
            e = k + 1;
        }
    }
    let t: String = b[s..e].iter().collect();
    // Keywords are not values.
    let kw = [
        "if", "else", "while", "for", "return", "int", "char", "void", "unsigned", "struct", "IF", "THEN", "ELSE", "FOR", "NEXT", "TO", "DIM",
        "AS", "LET", "PRINT", "SUB", "FUNCTION", "END", "WHILE", "WEND", "DO", "LOOP", "GOSUB", "GOTO", "RETURN", "AND", "OR", "NOT",
    ];
    if kw.iter().any(|k| k.eq_ignore_ascii_case(&t)) {
        return None;
    }
    Some(t)
}

/// The variables visible at an address with their declared types (for
/// completion and the AI's `debug_variables`).
pub fn visible_names(d: &DebugInfo, pc: u16) -> Vec<(String, String)> {
    d.visible_variables(Addr::flat(pc))
        .into_iter()
        .map(|(v, _)| {
            let var = &d.variables[v as usize];
            (var.name.clone(), expr::type_name(d, &Ty::Id(var.ty)))
        })
        .collect()
}
