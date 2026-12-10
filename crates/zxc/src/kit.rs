//! The Game Kit in project builds (`kit = true` or a `[kit]` section):
//! module selection, configuration, the memory layout and the bindings
//! (`kit.h`, `kit.bas`).
//!
//! * A Kit module is an `.asm` file in the Kit directory (`[kit] path`,
//!   default `kit`) with a `;@ module NAME [uses A B ...]` line. `[kit]
//!   modules = [...]` picks some (plus what they use, plus `core`);
//!   without it every module is linked. Modules the game's asm already
//!   includes are not added again.
//! * `;@ config NAME [default]`: an EQU the game may set in `[kit]` (any
//!   case). The driver writes `NAME equ value` first, so IFDEF sees it;
//!   names the game's asm defines itself are left to it. A config without
//!   a default is only defined when set.
//! * `;@ reserve NAME SIZE [page | align N] [fast | draw | contended |
//!   any]`: memory the layout places: `contended` (and `any`, while it
//!   fits) upwards from $5B00, `fast` and `draw` downwards from the stack
//!   (`STACK_TOP - STACK_SIZE`). With a compiled main the heap is a
//!   contended block too, and compiled code and data must end below the
//!   lowest fast block (an assert).

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::io;

use zx_pack::KitSpec;
use zx_pack::include::normalise;
use zxc_contract::bind::{self, Source, Style};
use zxc_contract::{Declarations, Place, eval};

/// A Kit module found in the Kit directory.
#[derive(Clone, Debug)]
pub struct Module {
    pub name: String,
    /// Project path (`kit/core.asm`).
    pub path: String,
    pub text: String,
    pub decls: Declarations,
}

/// Where the layout put a reserved block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub name: String,
    pub addr: u16,
    pub size: u16,
    pub place: Place,
    /// The module that asked (`""` for the heap).
    pub module: String,
}

/// What the Kit adds to a build.
#[derive(Clone, Debug, Default)]
pub struct KitBuild {
    /// The selected modules, in assembly order.
    pub modules: Vec<Module>,
    /// `build/kit.asm`: configuration and layout EQUs (assembled first).
    pub config: String,
    /// EQUs giving C's externs their asm names (`_kit_frames equ frames`).
    pub aliases: String,
    /// `build/include/kit.h` and `kit.bas`.
    pub header: String,
    pub basic: String,
    pub placements: Vec<Placement>,
    /// The heap's address (a contended block), if it fitted.
    pub heap_at: Option<u16>,
    /// Compiled code and data must end at or below this (the lowest fast
    /// block).
    pub code_limit: Option<u16>,
    /// Problems in the bindings (errors when C uses the Kit).
    pub binding_errors: Vec<String>,
    /// Values of the configuration, layout and the Kit's EQUs.
    pub values: HashMap<String, i64>,
    /// The Kit's records laid out (for `asm.h`: a game's tables of them).
    pub records: Vec<bind::Record>,
    /// `build/kit-steps.asm`: `kit_setup`, `kit_start`, `kit_frame_begin`
    /// and `kit_frame_end`, from the modules' `;@ setup` / `;@ start` /
    /// `;@ frame` lines (empty without any). The build leaves out those a
    /// program does not call.
    pub steps: String,
}

/// The path of the generated step routines.
pub const STEPS_FILE: &str = "build/kit-steps.asm";

/// `kit_setup` and the other step routines: each calls its steps in
/// order (lower first, then module order) and jumps to the last; the last
/// step's outputs are its outputs. Errors: a step with an input no
/// preset gives.
pub fn step_routines(modules: &[Module]) -> (String, Vec<String>) {
    use zxc_contract::{RegSet, StepKind};
    let mut out = String::new();
    let mut errors = Vec::new();
    for kind in [StepKind::Setup, StepKind::Start, StepKind::FrameBegin, StepKind::FrameEnd] {
        let mut steps: Vec<(i32, usize, &zxc_contract::Contract, &zxc_contract::Step)> = Vec::new();
        for (mi, m) in modules.iter().enumerate() {
            for c in &m.decls.contracts {
                for st in c.steps.iter().filter(|st| st.kind == kind) {
                    for p in &c.inputs {
                        if !st.presets.iter().any(|(r, _)| zxc_contract::Loc::parse(r).as_ref() == Some(&p.loc)) {
                            errors.push(format!("{}:{}: {} is a step of {}, but its input {} has no value (write {}=VALUE on the line)", m.path, c.line, c.name, kind.routine(), p.name, p.loc));
                        }
                    }
                    steps.push((st.order, mi, c, st));
                }
            }
        }
        if steps.is_empty() {
            continue;
        }
        steps.sort_by_key(|(o, mi, _, _)| (*o, *mi));
        let last = steps.last().unwrap().2;
        let mut w = zxc_contract::Contract::new(kind.routine());
        w.outputs = last.outputs.clone();
        let mut clobbers = RegSet::EMPTY;
        let mut stack = 0u16;
        for (_, _, c, st) in &steps {
            clobbers = clobbers | c.changed();
            for (r, _) in &st.presets {
                if let Some(l) = zxc_contract::Loc::parse(r) {
                    clobbers = clobbers | l.regs();
                }
            }
            stack = stack.max(c.stack.unwrap_or(0) + 2);
            w.stack_more |= c.stack_more;
            if c.ints.is_some() {
                w.ints = c.ints;
            }
        }
        for o in &w.outputs {
            clobbers = clobbers - o.loc.regs();
        }
        w.clobbers = clobbers;
        w.stack = Some(stack);
        w.requires = steps[0].2.requires.clone();
        let names: Vec<String> = steps.iter().map(|(_, _, c, _)| Style::kit().name(&c.name)).collect();
        w.doc = Some(match kind {
            StepKind::Setup => format!("Set the Kit up (call once, first): {}.", names.join(", ")),
            StepKind::Start => format!("The first picture is drawn: go ({}).", names.join(", ")),
            StepKind::FrameBegin => format!("Start a frame: {}.", names.join(", ")),
            StepKind::FrameEnd => format!("Finish the frame: {}.", names.join(", ")),
        });
        let _ = writeln!(out, "\n; {}: {}", kind.routine(), w.doc.as_deref().unwrap_or(""));
        for l in w.to_lines() {
            let _ = writeln!(out, "{l}");
        }
        let _ = writeln!(out, "{}:", kind.routine());
        for (k, (_, _, c, st)) in steps.iter().enumerate() {
            for (r, v) in &st.presets {
                let _ = writeln!(out, "        ld {},{v}", r.to_ascii_lowercase());
            }
            let op = if k + 1 == steps.len() { "jp" } else { "call" };
            let _ = writeln!(out, "        {op} {}", c.name);
        }
    }
    if out.is_empty() {
        return (out, errors);
    }
    (format!("; generated: the Kit's step routines (;@ setup, start and frame lines)\n{out}"), errors)
}

impl KitBuild {
    /// The first block of the Kit's map over the system variables and
    /// calculator stack the ROM calculator needs ($5C00-$5DFF), as its
    /// EQU (`SPR_TAB equ $5C00 (2048 bytes, kit/sprites.asm)`).
    pub fn rom_float_conflict(&self) -> Option<String> {
        let mut ps: Vec<&Placement> = self.placements.iter().filter(|p| p.size > 0 && (p.addr as u32) < 0x5E00 && p.addr as u32 + p.size as u32 > 0x5C00).collect();
        ps.sort_by_key(|p| p.addr);
        let p = ps.first()?;
        let whose = if p.module.is_empty() { "the heap".to_string() } else { format!("Kit module {}", p.module) };
        Some(format!("{} equ ${:04X} ({} bytes, {whose})", if p.name.is_empty() { "heap" } else { &p.name }, p.addr, p.size))
    }

    /// A short report: modules and where the layout put things.
    pub fn report(&self) -> String {
        let mut s = String::new();
        let names: Vec<&str> = self.modules.iter().map(|m| m.name.as_str()).collect();
        let _ = writeln!(s, "Kit modules: {}", names.join(" "));
        for p in &self.placements {
            let what = if p.module.is_empty() { "heap".to_string() } else { p.module.clone() };
            let _ = writeln!(s, "  {:<14} ${:04X}-${:04X} {:5} bytes {:9} ({what})", p.name, p.addr, p.addr as u32 + p.size as u32 - 1, p.size, p.place.name());
        }
        s
    }
}

/// The definition of `name` in asm text: a label (`name:` or in column
/// 1) or an EQU.
pub fn defines(text: &str, name: &str) -> bool {
    text.lines().any(|l| {
        let Some(rest) = l.strip_prefix(name) else { return false };
        match rest.chars().next() {
            None => true,
            Some(c) if c.is_ascii_alphanumeric() || c == '_' || c == '.' => false,
            // `name:`, `name = 1`, `name equ 1`, `name  ld a,1`, `name ; x`
            Some(':' | '=' | ';') => true,
            Some(c) => c.is_whitespace(),
        }
    })
}

/// The modules of the Kit directory (files with a `;@ module` line).
pub fn find_modules(
    dir: &str,
    read: &dyn Fn(&str) -> io::Result<Vec<u8>>,
    list: &dyn Fn(&str) -> io::Result<Vec<String>>,
) -> Result<Vec<Module>, Vec<String>> {
    let mut names = list(dir).map_err(|e| vec![format!("[kit] path {dir}: {e}")])?;
    names.retain(|n| n.to_ascii_lowercase().ends_with(".asm"));
    names.sort();
    let mut out: Vec<Module> = Vec::new();
    let mut errors = Vec::new();
    for n in names {
        let path = normalise(&format!("{dir}/{n}"));
        let bytes = read(&path).map_err(|e| vec![format!("{path}: {e}")])?;
        let Ok(text) = String::from_utf8(bytes) else { continue };
        let decls = zxc_contract::parse_source(&text);
        let Some(m) = &decls.module else { continue };
        if let Some(o) = out.iter().find(|o| o.name == m.name) {
            errors.push(format!("{path}:{}: module {} is also {}", m.line, m.name, o.path));
            continue;
        }
        out.push(Module { name: m.name.clone(), path, text, decls });
    }
    if out.is_empty() && errors.is_empty() {
        errors.push(format!("[kit] path {dir}: no Kit modules there (.asm files with a ;@ module line)"));
    }
    if errors.is_empty() { Ok(out) } else { Err(errors) }
}

fn align_up(a: u32, n: u32) -> u32 {
    a.div_ceil(n) * n
}

/// The EQU values of `texts` (in assembly order) as the assembler sees
/// them: each text without the lines its `IF`/`IFDEF`/`IFNDEF` blocks
/// leave out, given the values before it. (maths.asm's `IFNDEF MX_TRIG`
/// default gives way to build/kit.asm's `MX_TRIG equ 0`.)
fn assembled_values(texts: &[&str]) -> HashMap<String, i64> {
    let mut values = HashMap::new();
    for t in texts {
        let dead = bind::dead_lines(t, &|n| values.get(n).copied());
        let live: Vec<&str> = t.lines().zip(dead).filter(|(_, d)| !d).map(|(l, _)| l).collect();
        values = bind::values(&[&live.join("\n")], &values);
    }
    values
}

/// Resolve explicit modules, their dependencies and legacy aliases in the
/// same order for code generation and Studio's routine browser.
pub fn module_order(spec: &KitSpec, all: &mut [Module]) -> Result<Vec<String>, Vec<String>> {
    // A project can name the shipped module in its manifest or in a dependency.
    // Leave projects with a separately declared module of the old name alone.
    let alias = all.iter().any(|m| m.name == "sprite_frames") && !all.iter().any(|m| m.name == "sprites2");
    let resolve = |name: &mut String| {
        if alias && name == "sprites2" {
            *name = "sprite_frames".into();
        }
    };
    for module in all.iter_mut() {
        for dep in &mut module.decls.module.as_mut().unwrap().uses {
            resolve(dep);
        }
    }
    let known: Vec<&str> = all.iter().map(|m| m.name.as_str()).collect();
    let mut errors = Vec::new();

    // Selection: what was asked, what it uses, and core.
    let mut want: Vec<String> = match &spec.modules {
        Some(v) => v.clone(),
        None => known.iter().map(|s| s.to_string()).collect(),
    };
    want.iter_mut().for_each(resolve);
    if known.contains(&"core") && !want.iter().any(|w| w == "core") {
        want.insert(0, "core".into());
    }
    let mut i = 0;
    while i < want.len() {
        match all.iter().find(|m| m.name == want[i]) {
            Some(m) => {
                for u in &m.decls.module.as_ref().unwrap().uses {
                    if !want.contains(u) {
                        want.push(u.clone());
                    }
                }
            }
            None => errors.push(format!("[kit] modules: no module '{}' in {} (there are: {})", want[i], spec.path, known.join(", "))),
        }
        i += 1;
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    // Order: core first, then each module after what it uses (cycles:
    // file order).
    let mut order: Vec<String> = Vec::new();
    fn visit(n: &str, all: &[Module], order: &mut Vec<String>, stack: &mut Vec<String>) {
        if order.iter().any(|o| o == n) || stack.iter().any(|s| s == n) {
            return;
        }
        stack.push(n.to_string());
        if let Some(m) = all.iter().find(|m| m.name == n) {
            for u in &m.decls.module.as_ref().unwrap().uses {
                visit(u, all, order, stack);
            }
        }
        stack.pop();
        order.push(n.to_string());
    }
    let mut sorted: Vec<&Module> = all.iter().filter(|m| want.contains(&m.name)).collect();
    sorted.sort_by_key(|m| (m.name != "core", m.path.clone()));
    for m in &sorted {
        visit(&m.name, all, &mut order, &mut Vec::new());
    }
    Ok(order)
}

/// Prepare the Kit for a build. `game` is the game's own asm (expanded),
/// `heap` the heap size for a compiled main (0: none).
pub fn prepare(
    spec: &KitSpec,
    game: &str,
    heap: u16,
    read: &dyn Fn(&str) -> io::Result<Vec<u8>>,
    list: &dyn Fn(&str) -> io::Result<Vec<String>>,
) -> Result<KitBuild, Vec<String>> {
    let mut all = find_modules(&spec.path, read, list)?;
    let order = module_order(spec, &mut all)?;
    let mut errors = Vec::new();
    let mut modules: Vec<Module> = order.iter().filter_map(|n| all.iter().find(|m| &m.name == n).cloned()).collect();
    let absent = absent_names(&all, &order);
    for m in &modules {
        for e in &m.decls.errors {
            errors.push(format!("{}:{}: {}", m.path, e.line, e.message));
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // Configuration.
    let mut config = String::new();
    let names: Vec<&str> = modules.iter().map(|m| m.name.as_str()).collect();
    let _ = writeln!(config, "; build/kit.asm - generated from [kit] and the Kit's ;@ config / ;@ reserve lines - do not edit");
    let _ = writeln!(config, "; modules: {}", names.join(" "));
    let mut set: Vec<(String, String)> = Vec::new();
    for (key, value, line) in &spec.config {
        let found = modules.iter().flat_map(|m| m.decls.configs.iter().map(move |c| (m, c))).find(|(_, c)| c.name.eq_ignore_ascii_case(key));
        match found {
            Some((m, c)) => {
                if defines(game, &c.name) {
                    errors.push(format!("ferrite-game.toml:{line}: [kit] {key}: {} is also defined in the game's asm ({} config)", c.name, m.path));
                }
                set.push((c.name.clone(), value.clone()));
            }
            None => {
                let other = all.iter().find(|m| m.decls.configs.iter().any(|c| c.name.eq_ignore_ascii_case(key)));
                let mut cfgs: Vec<String> = modules.iter().flat_map(|m| m.decls.configs.iter().map(|c| c.name.to_ascii_lowercase())).collect();
                cfgs.sort();
                errors.push(match other {
                    Some(o) => format!("ferrite-game.toml:{line}: [kit] {key} configures module {}, which is not selected", o.name),
                    None => format!("ferrite-game.toml:{line}: unknown [kit] key '{key}' (path, modules, or a config: {})", cfgs.join(", ")),
                });
            }
        }
    }
    for m in &modules {
        for c in &m.decls.configs {
            if defines(game, &c.name) {
                continue;
            }
            let (v, how) = match set.iter().find(|(n, _)| *n == c.name) {
                Some((_, v)) => (v.clone(), "[kit]"),
                None => match &c.default {
                    Some(d) => (d.clone(), "default"),
                    None => continue,
                },
            };
            let _ = writeln!(config, "{:<16} equ {:<12} ; {}:{} ({how})", c.name, v, m.path, c.line);
        }
    }
    // Values for sizes, offsets and constants: the game's EQUs, the
    // configuration, the Kit's EQUs.
    let mut texts: Vec<&str> = vec![game, &config];
    texts.extend(modules.iter().map(|m| m.text.as_str()));
    let mut values = assembled_values(&texts);

    // Layout.
    let mut placements = Vec::new();
    let val = |values: &HashMap<String, i64>, n: &str| values.get(n).copied();
    let stack_top = val(&values, "STACK_TOP").unwrap_or(0xBE00) as u32;
    let stack_size = val(&values, "STACK_SIZE").unwrap_or(512) as u32;
    let fast_top = stack_top.saturating_sub(stack_size).min(0xC000);
    let mut low = 0x5B00u32; // contended, upwards
    let mut high = fast_top; // fast, downwards
    let mut reserves: Vec<(String, String, u32, u32, Place, usize)> = Vec::new();
    for m in &modules {
        for r in &m.decls.reserves {
            if defines(game, &r.name) {
                continue;
            }
            match eval::eval(&r.size, &|n| val(&values, n)) {
                // (Size 0, a feature configured off: the name still gets
                // an address, so code that names it assembles.)
                Ok(n) if (0..0x8000).contains(&n) => reserves.push((r.name.clone(), m.name.clone(), n as u32, r.align as u32, r.place, r.line)),
                Ok(n) => errors.push(format!("{}:{}: reserve {}: size {n} is out of range", m.path, r.line, r.name)),
                Err(e) => errors.push(format!("{}:{}: reserve {}: size {}: {e}", m.path, r.line, r.name, r.size)),
            }
        }
    }
    if heap >= 4 {
        reserves.push(("__zxc_heap".into(), String::new(), heap as u32, 2, Place::Contended, 0));
    }
    let mut heap_at = None;
    let _ = writeln!(config, "; layout: contended RAM up from $5B00, fast RAM down from ${fast_top:04X} (STACK_TOP - STACK_SIZE)");
    for (name, module, size, align, place, line) in reserves {
        if size == 0 {
            // No RAM, and no alignment to waste it on.
            let addr = if matches!(place, Place::Fast | Place::Draw) { high } else { low };
            let path = modules.iter().find(|m| m.name == module).map_or("", |m| m.path.as_str());
            let _ = writeln!(config, "{name:<16} equ ${addr:04X}        ; {path}:{line} (0 bytes: not used)");
            values.insert(name.clone(), addr as i64);
            continue;
        }
        let up = align_up(low, align);
        let fits_low = up + size <= 0x8000;
        let addr = match place {
            Place::Contended | Place::Any if fits_low => {
                low = up + size;
                Some(up)
            }
            Place::Contended if name != "__zxc_heap" => None,
            _ => {
                let a = (high.saturating_sub(size)) / align * align;
                if a < 0x8000 {
                    None
                } else {
                    high = a;
                    Some(a)
                }
            }
        };
        let Some(addr) = addr else {
            if name == "__zxc_heap" {
                continue; // after the program's data instead
            }
            let path = modules.iter().find(|m| m.name == module).map_or("", |m| m.path.as_str());
            errors.push(format!("{path}:{line}: reserve {name} ({size} bytes, {}) does not fit in the {} RAM left", place.name(), if place == Place::Contended { "contended" } else { "fast" }));
            continue;
        };
        if name == "__zxc_heap" {
            heap_at = Some(addr as u16);
        } else {
            let path = modules.iter().find(|m| m.name == module).map_or("", |m| m.path.as_str());
            let _ = writeln!(config, "{name:<16} equ ${addr:04X}        ; {path}:{line} ({size} bytes, {})", place.name());
            values.insert(name.clone(), addr as i64);
        }
        placements.push(Placement { name, addr: addr as u16, size: size as u16, place, module });
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    // The Kit's EQUs again, now that the layout is known: as assembled
    // (a module's `IFNDEF` default gives way to the configuration, so
    // kit.h and kit.bas say what [kit] set: Saltglass's KIT_W3_ERASE 3).
    let mut texts: Vec<&str> = vec![game, &config];
    texts.extend(modules.iter().map(|m| m.text.as_str()));
    let values = assembled_values(&texts);

    // Bindings (of what the configuration assembles: a routine inside
    // `IF SPR_MIRROR` exists only with mirroring on).
    // The modules keep only those declarations, for every later use.
    for m in modules.iter_mut() {
        m.decls = bind::assembled(&m.decls, &bind::dead_lines(&m.text, &|n| values.get(n).copied()));
    }
    let (steps, step_errors) = step_routines(&modules);
    let steps_decls = zxc_contract::parse_source(&steps);
    let mut sources: Vec<Source> = modules.iter().map(|m| Source { file: &m.path, decls: &m.decls, text: &m.text }).collect();
    if !steps.is_empty() {
        sources.push(Source { file: STEPS_FILE, decls: &steps_decls, text: &steps });
    }
    let b = bind::generate(&sources, &|n| values.get(n).copied(), &Style::kit());
    let mut aliases = String::new();
    let _ = writeln!(aliases, "; generated: C names of the Kit's variables");
    for (sym, target) in &b.aliases {
        if !defines(game, sym) {
            let _ = writeln!(aliases, "{sym} equ {target}");
        }
    }
    // The names of the modules left out, for "add it to [kit] modules"
    // (inside kit.h's guard; kit.bas has none).
    let mut header = b.c;
    let mut basic = b.basic;
    if !absent.is_empty() {
        let mut c = String::from("/* names in Kit modules this game does not select (for zxc's messages) */\n");
        for (module, names) in &absent {
            for chunk in names.chunks(8) {
                let _ = writeln!(c, "#pragma zxc absent {module} {}", chunk.join(" "));
                let _ = writeln!(basic, "#pragma zxc_absent = \"{module} {}\"", chunk.join(" "));
            }
        }
        match header.rfind("\n#endif") {
            Some(at) => header.insert_str(at + 1, &format!("{c}\n")),
            None => header.push_str(&c),
        }
    }
    Ok(KitBuild {
        modules,
        config,
        aliases,
        header,
        basic,
        placements,
        heap_at,
        code_limit: Some(high as u16),
        binding_errors: b.errors.into_iter().chain(step_errors).collect(),
        values,
        records: b.records,
        steps,
    })
}

/// The binding names (routines, variables, constants, records) of the
/// modules not in `selected`, by module, in file order.
fn absent_names(all: &[Module], selected: &[String]) -> Vec<(String, Vec<String>)> {
    let st = Style::kit();
    let mut taken: HashSet<String> = HashSet::new();
    for m in all.iter().filter(|m| selected.contains(&m.name)) {
        let d = &m.decls;
        taken.extend(d.contracts.iter().map(|c| st.name(&c.name)));
        taken.extend(d.vars.iter().map(|v| st.name(&v.name)));
        taken.extend(d.consts.iter().map(|c| st.constant(&c.name)));
    }
    let mut out = Vec::new();
    for m in all.iter().filter(|m| !selected.contains(&m.name)) {
        let d = &m.decls;
        let mut names: Vec<String> = d.contracts.iter().map(|c| st.name(&c.name)).collect();
        names.extend(d.vars.iter().map(|v| st.name(&v.name)));
        names.extend(d.consts.iter().map(|c| st.constant(&c.name)));
        names.extend(d.structs.iter().map(|s| st.name(&s.name)));
        names.retain(|n| taken.insert(n.clone()));
        if !names.is_empty() {
            out.push((m.name.clone(), names));
        }
    }
    out
}

/// The names of the configuration a set of modules accepts (lower case).
pub fn config_names(modules: &[Module]) -> HashSet<String> {
    modules.iter().flat_map(|m| m.decls.configs.iter().map(|c| c.name.to_ascii_lowercase())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_definitions() {
        let g = "KIT_VARS equ $5B00\nstart:  di\nGLYPHS = $F800\nloop\n  ld a,1\n";
        assert!(defines(g, "KIT_VARS"));
        assert!(defines(g, "start"));
        assert!(defines(g, "GLYPHS"));
        assert!(defines(g, "loop"));
        assert!(!defines(g, "KIT"));
        assert!(!defines(g, "ld"));
    }

    #[test]
    fn old_sprite_module_name_resolves_in_manifests_and_dependencies() {
        let files = [
            ("kit/sprite_frames.asm", ";@ module sprite_frames\n"),
            ("kit/actor.asm", ";@ module actor uses sprites2\n"),
        ];
        let list = |_: &str| Ok(vec!["actor.asm".into(), "sprite_frames.asm".into()]);
        let read = |path: &str| files.iter().find(|(p, _)| *p == path)
            .map(|(_, text)| text.as_bytes().to_vec()).ok_or_else(|| io::ErrorKind::NotFound.into());
        for modules in [vec!["actor"], vec!["sprites2", "actor", "sprite_frames"]] {
            let spec = KitSpec { path: "kit".into(), modules: Some(modules.into_iter().map(String::from).collect()), config: vec![], line: 1 };
            let kit = prepare(&spec, "", 0, &read, &list).unwrap();
            assert_eq!(kit.modules.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["sprite_frames", "actor"]);
        }
    }

    /// A [kit] setting sizes the module's reserve, not the module's own
    /// `IFNDEF` default (maths.asm's `mx_trig = 0` and `MX_SIN`).
    #[test]
    fn config_beats_the_modules_ifndef_default() {
        let maths = ";@ module mx\n;@ config MX_TRIG 1\n;@ reserve MX_SIN 768*MX_TRIG page fast\n;@ reserve MX_QSQ 1024 page fast\n        IFNDEF MX_TRIG\nMX_TRIG     equ 1\n        ENDIF\n";
        let read = |p: &str| if p == "kit/mx.asm" { Ok(maths.as_bytes().to_vec()) } else { Err(io::Error::from(io::ErrorKind::NotFound)) };
        let list = |_: &str| Ok(vec!["mx.asm".to_string()]);
        let size = |config: Vec<(String, String, usize)>| {
            let spec = KitSpec { path: "kit".into(), modules: Some(vec!["mx".into()]), config, line: 1 };
            let kb = prepare(&spec, "", 0, &read, &list).unwrap_or_else(|e| panic!("{e:?}"));
            (kb.placements.iter().find(|p| p.name == "MX_SIN").map_or(0, |p| p.size), kb.header, kb.basic)
        };
        assert_eq!(size(vec![]).0, 768);
        let (n, c, basic) = size(vec![("mx_trig".into(), "0".into(), 1)]);
        assert_eq!(n, 0);
        // kit.h and kit.bas say what the configuration set too (M9)
        assert!(c.contains("#define KIT_MX_TRIG 0\n"), "{c}");
        assert!(basic.contains("KIT_MX_TRIG AS UByte = 0\n"), "{basic}");
    }
}
