//! Developer tools: the debugger (CPU, disassembly, breakpoints and
//! watchpoints, stepping in both directions), memory editor and map, trace,
//! profiler, graphics viewer and sound chip view.
//!
//! Everything is drawn from the debugger snapshot the emulation thread
//! publishes (registers, a 64K image of the CPU's memory, trace, profile),
//! so browsing never waits for the machine. Disassembly happens here, with
//! the symbol table applied.

pub mod budget;
mod gfx;
mod memory;
mod profiler;
mod sound;
pub mod source;
mod timeline;
mod trace;

use crate::ui::keys::{Command as Key, with_key};
use egui::{Color32, RichText};

use super::Action;
use crate::emu::{Breakpoint, DebugCmd, DebugSnapshot, DebugView, Status, describe_stop};
use crate::symbols::Symbols;

const PC_COLOR: Color32 = Color32::from_rgb(255, 225, 110);
const BP_COLOR: Color32 = Color32::from_rgb(255, 110, 100);
const LABEL_COLOR: Color32 = Color32::from_rgb(130, 200, 255);
const DIM: Color32 = Color32::from_rgb(140, 140, 140);

/// Disassemble from the memory image.
pub fn disasm(mem: &[u8], addr: u16) -> (String, u16) {
    let (t, len) = zx::z80::disassemble(|a| mem[a as usize], addr);
    (t, len.clamp(1, 4))
}

/// An address about `before` instructions ahead of `pc` from which
/// disassembling forward lands exactly on `pc`.
fn disasm_start(mem: &[u8], pc: u16, before: usize) -> u16 {
    for back in (1..=(before as u16 * 3)).rev() {
        let start = pc.wrapping_sub(back);
        let mut a = start;
        let mut addrs = Vec::new();
        while a.wrapping_sub(start) < back {
            addrs.push(a);
            a = a.wrapping_add(disasm(mem, a).1);
        }
        if a == pc {
            return addrs[addrs.len().saturating_sub(before)];
        }
    }
    pc
}

fn kind_name(k: zx::WatchKind) -> &'static str {
    match k {
        zx::WatchKind::Read => "Read",
        zx::WatchKind::Write => "Write",
        zx::WatchKind::In => "Port IN",
        zx::WatchKind::Out => "Port OUT",
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum CpuPane {
    #[default]
    Disassembly,
    Registers,
    Breakpoints,
}

pub struct DebugTools {
    narrow_pane: CpuPane,
    pub cpu_open: bool,
    pub budget_open: bool,
    pub memory_open: bool,
    pub trace_open: bool,
    pub profiler_open: bool,
    pub gfx_open: bool,
    pub sound_open: bool,
    /// The Source tab (debugging by source line).
    pub source_open: bool,
    pub source: source::SourceView,
    pub symbols: Symbols,
    breakpoints: Vec<Breakpoint>,
    bp_addr: String,
    bp_cond: String,
    bp_error: Option<String>,
    watchpoints: Vec<(zx::Watchpoint, bool)>,
    wp_kind: zx::WatchKind,
    wp_a: String,
    wp_b: String,
    wp_error: Option<String>,
    follow_pc: bool,
    top: u16,
    goto: String,
    cursor: Option<u16>,
    scroll_acc: f32,
    memory: memory::MemoryView,
    trace: trace::TraceView,
    profiler: profiler::ProfilerView,
    gfx: gfx::GfxView,
    pub budget: budget::BudgetView,
    /// Disassembly lines that fit the tab.
    disasm_rows: usize,
}

impl Default for DebugTools {
    fn default() -> Self {
        DebugTools {
            narrow_pane: CpuPane::default(),
            cpu_open: false,
            budget_open: false,
            memory_open: false,
            trace_open: false,
            profiler_open: false,
            gfx_open: false,
            sound_open: false,
            source_open: false,
            source: source::SourceView::default(),
            symbols: Symbols::default(),
            breakpoints: Vec::new(),
            bp_addr: String::new(),
            bp_cond: String::new(),
            bp_error: None,
            watchpoints: Vec::new(),
            wp_kind: zx::WatchKind::Write,
            wp_a: String::new(),
            wp_b: String::new(),
            wp_error: None,
            follow_pc: true,
            top: 0,
            goto: String::new(),
            cursor: None,
            scroll_acc: 0.0,
            memory: memory::MemoryView::default(),
            trace: trace::TraceView::default(),
            profiler: profiler::ProfilerView::default(),
            gfx: gfx::GfxView::default(),
            budget: budget::BudgetView::default(),
            disasm_rows: 34,
        }
    }
}

/// The debugger's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugTab {
    Cpu,
    Memory,
    Trace,
    Profiler,
    Graphics,
    Sound,
    Budget,
    Source,
}

fn waiting(ui: &mut egui::Ui) {
    ui.label(RichText::new("Waiting for the machine…").weak());
}

impl DebugTools {
    /// What the emulation thread should publish for the tabs on screen
    /// (None: none of them is). A folded or hidden tab costs nothing.
    pub fn view(&self, shown: impl Fn(DebugTab) -> bool) -> Option<DebugView> {
        let tabs = [
            (DebugTab::Cpu, self.cpu_open),
            (DebugTab::Memory, self.memory_open),
            (DebugTab::Trace, self.trace_open),
            (DebugTab::Profiler, self.profiler_open),
            (DebugTab::Graphics, self.gfx_open),
            (DebugTab::Sound, self.sound_open),
            (DebugTab::Budget, self.budget_open),
            (DebugTab::Source, self.source_open),
        ];
        let on = |t: DebugTab| tabs.iter().any(|(k, open)| *k == t && *open) && shown(t);
        tabs.iter().any(|(t, _)| on(*t)).then(|| DebugView {
            bank: if on(DebugTab::Memory) { self.memory.bank() } else { None }.or(if on(DebugTab::Graphics) {
                self.gfx.bank()
            } else {
                None
            }),
            trace: if on(DebugTab::Trace) { self.trace.capacity() } else { 0 },
            profile: on(DebugTab::Profiler) && self.profiler.enabled(),
            ay: on(DebugTab::Sound),
            frame_usage: on(DebugTab::Budget),
            access: on(DebugTab::Memory) && self.memory.map_shown(),
        })
    }

    pub fn tab_ui(
        &mut self,
        tab: DebugTab,
        ui: &mut egui::Ui,
        st: &Status,
        actions: &mut Vec<Action>,
        overlay: &mut bool,
        source: &dyn Fn(u16) -> Option<String>,
        open: &dyn Fn(u16) -> Option<(std::path::PathBuf, usize)>,
    ) {
        if tab == DebugTab::Budget {
            self.budget.ui(ui, st, overlay, &self.symbols, source, open, actions);
            return;
        }
        let Some(d) = &st.debug else { return waiting(ui) };
        match tab {
            DebugTab::Cpu => {
                // The disassembly fills the height; the rest scrolls.
                let row = ui.text_style_height(&egui::TextStyle::Monospace) + ui.spacing().item_spacing.y;
                self.disasm_rows = (((ui.available_height() - 110.0) / row).floor() as usize).clamp(8, 64);
                let narrow = ui.available_width() < 840.0;
                egui::ScrollArea::both()
                    .id_salt(("dbg-cpu", narrow))
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.cpu_window(ui, st, d, actions, narrow));
            }
            DebugTab::Memory => self.memory.ui(ui, d, &self.symbols, actions),
            DebugTab::Trace => self.trace.ui(ui, d, &self.symbols),
            DebugTab::Profiler => self.profiler.ui(ui, d, &self.symbols, actions),
            DebugTab::Graphics => self.gfx.ui(ui, d, &self.symbols),
            DebugTab::Sound => sound::ui(ui, d),
            DebugTab::Budget | DebugTab::Source => {}
        }
    }

    /// S6: show `a` in the Memory tab's hex editor.
    pub fn show_memory(&mut self, a: u16) {
        self.memory.goto(a);
        self.memory_open = true;
    }

    fn send_breakpoints(&self, actions: &mut Vec<Action>) {
        actions.push(Action::Debug(DebugCmd::SetBreakpoints(self.breakpoints.clone())));
    }

    fn send_watchpoints(&self, actions: &mut Vec<Action>) {
        let list = self.watchpoints.iter().filter(|(_, on)| *on).map(|(w, _)| *w).collect();
        actions.push(Action::Debug(DebugCmd::SetWatchpoints(list)));
    }

    fn toggle_breakpoint(&mut self, addr: u16, actions: &mut Vec<Action>) {
        if let Some(i) = self.breakpoints.iter().position(|b| b.addr == addr) {
            self.breakpoints.remove(i);
        } else {
            self.breakpoints.push(Breakpoint { addr, condition: String::new(), enabled: true });
            self.breakpoints.sort_by_key(|b| b.addr);
        }
        self.send_breakpoints(actions);
    }

    fn cpu_window(&mut self, ui: &mut egui::Ui, st: &Status, d: &DebugSnapshot, actions: &mut Vec<Action>, narrow: bool) {
        let stopped = st.debug_stopped || st.paused;
        let cmd = |actions: &mut Vec<Action>, c: DebugCmd| actions.push(Action::Debug(c));
        // Toolbar.
        ui.horizontal_wrapped(|ui| {
            if stopped {
                if ui.button("▶ Run").on_hover_text(with_key("Continue", Key::Continue)).clicked() {
                    cmd(actions, DebugCmd::Run);
                }
            } else if ui.button("⏸ Break").on_hover_text(with_key("Stop the machine here", Key::Break)).clicked() {
                cmd(actions, DebugCmd::Break);
            }
            ui.add_enabled_ui(stopped, |ui| {
                if ui.button("Step").on_hover_text(with_key("One instruction", Key::StepInto)).clicked() {
                    cmd(actions, DebugCmd::Step);
                }
                if ui.button("Over").on_hover_text(with_key("Step over CALL, RST, DJNZ, LDIR…, HALT", Key::StepOver)).clicked() {
                    cmd(actions, DebugCmd::StepOver);
                }
                if ui.button("Out").on_hover_text(with_key("Run until the current routine returns", Key::StepOut)).clicked() {
                    cmd(actions, DebugCmd::StepOut);
                }
                let to = self.cursor.unwrap_or(d.cpu.pc);
                if ui.button("To cursor").on_hover_text(format!("Run to {}", self.symbols.describe(to))).clicked() {
                    cmd(actions, DebugCmd::RunTo(to));
                }
                ui.separator();
                let back = d.history > 0;
                if ui.add_enabled(back, egui::Button::new("◀ Back")).on_hover_text(with_key("Undo one instruction", Key::StepBack)).clicked() {
                    cmd(actions, DebugCmd::StepBack);
                }
                if ui
                    .add_enabled(back, egui::Button::new("◀◀ Frame"))
                    .on_hover_text("Back to the start of the previous frame")
                    .clicked()
                {
                    cmd(actions, DebugCmd::BackFrame);
                }
                // The session history (S4): back over calls, back to the last hit.
                crate::ui::travel::debugger_buttons(ui, st, actions);
            });
            ui.separator();
            let state = if st.debug_stopped {
                RichText::new("stopped").color(Color32::from_rgb(255, 160, 80))
            } else if st.paused {
                RichText::new("paused").color(Color32::from_rgb(255, 210, 90))
            } else {
                RichText::new("running").color(Color32::from_rgb(120, 220, 120))
            };
            ui.label(state);
        });
        if let Some(r) = &d.stop_reason {
            ui.label(RichText::new(self.annotate_reason(r)).color(Color32::from_rgb(255, 190, 120)));
        }
        ui.label(
            RichText::new(format!(
                "frame {}  T {}  instructions {}  history {} frames{}",
                d.frame,
                d.tstate,
                d.instructions,
                d.history,
                if d.paging.is_empty() { String::new() } else { format!("  |  {}", d.paging) }
            ))
            .small()
            .color(DIM),
        );
        ui.separator();

        if narrow {
            ui.horizontal_wrapped(|ui| {
                for (pane, name) in [(CpuPane::Disassembly, "Disassembly"), (CpuPane::Registers, "Registers"), (CpuPane::Breakpoints, "Breakpoints")] {
                    ui.selectable_value(&mut self.narrow_pane, pane, name);
                }
            });
            match self.narrow_pane {
                CpuPane::Disassembly => self.disassembly(ui, d, actions),
                CpuPane::Registers => self.registers(ui, d, actions),
                CpuPane::Breakpoints => self.breakpoint_lists(ui, actions),
            }
            return;
        }
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(190.0);
                self.registers(ui, d, actions);
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width(390.0);
                self.disassembly(ui, d, actions);
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_min_width(220.0);
                ui.set_max_width(ui.available_width().max(220.0));
                self.breakpoint_lists(ui, actions);
            });
        });
    }

    fn annotate_reason(&self, r: &zx::StopReason) -> String {
        let mut s = describe_stop(r);
        let pc = match *r {
            zx::StopReason::Breakpoint { pc } | zx::StopReason::Step { pc } | zx::StopReason::Watch { pc, .. } => pc,
        };
        if let Some(l) = self.symbols.label(pc) {
            s.push_str(&format!(" ({l})"));
        }
        s
    }

    fn registers(&mut self, ui: &mut egui::Ui, d: &DebugSnapshot, actions: &mut Vec<Action>) {
        let c = &d.cpu;
        let mono = |ui: &mut egui::Ui, s: String| {
            ui.label(RichText::new(s).monospace());
        };
        ui.label(RichText::new("Registers").strong());
        mono(ui, format!("AF {:04X}  AF' {:04X}", c.af, c.af_alt));
        mono(ui, format!("BC {:04X}  BC' {:04X}", c.bc, c.bc_alt));
        mono(ui, format!("DE {:04X}  DE' {:04X}", c.de, c.de_alt));
        mono(ui, format!("HL {:04X}  HL' {:04X}", c.hl, c.hl_alt));
        mono(ui, format!("IX {:04X}  IY  {:04X}", c.ix, c.iy));
        mono(ui, format!("SP {:04X}  PC  {:04X}", c.sp, c.pc));
        mono(ui, format!("I {:02X}  R {:02X}  WZ {:04X}", c.i, c.r, c.wz));
        mono(ui, format!("IM {} IFF {}{}{}", c.im, c.iff1 as u8, c.iff2 as u8, if c.halted { " HALT" } else { "" }));
        let f = c.f();
        let flags: String = [
            (zx::z80::flags::S, 'S'),
            (zx::z80::flags::Z, 'Z'),
            (zx::z80::flags::Y, 'Y'),
            (zx::z80::flags::H, 'H'),
            (zx::z80::flags::X, 'X'),
            (zx::z80::flags::P, 'P'),
            (zx::z80::flags::N, 'N'),
            (zx::z80::flags::C, 'C'),
        ]
        .iter()
        .map(|(b, ch)| if f & b != 0 { *ch } else { '·' })
        .collect();
        mono(ui, format!("F  {flags}"));
        mono(ui, format!("border {}", d.border));
        ui.add_space(6.0);
        ui.label(RichText::new("Stack").strong());
        for i in 0..8u16 {
            let a = c.sp.wrapping_add(i * 2);
            let w = d.mem[a as usize] as u16 | (d.mem[a.wrapping_add(1) as usize] as u16) << 8;
            let label = self.symbols.label(w).map(|l| format!(" {l}")).unwrap_or_default();
            let r = ui.add(
                egui::Label::new(RichText::new(format!("{a:04X}: {w:04X}{label}")).monospace().size(11.5))
                    .sense(egui::Sense::click()),
            );
            if r.on_hover_text("Click: show this address in the disassembly").clicked() {
                self.follow_pc = false;
                self.top = w;
            }
        }
        let _ = actions;
    }

    fn disassembly(&mut self, ui: &mut egui::Ui, d: &DebugSnapshot, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Disassembly").strong());
            if ui.checkbox(&mut self.follow_pc, "follow PC").changed() && !self.follow_pc {
                self.top = disasm_start(&d.mem, d.cpu.pc, 6);
            }
        });
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.goto).hint_text("go to address or label").desired_width(130.0),
            );
            if r.lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                && let Some(a) = self.symbols.parse_address(&self.goto)
            {
                self.follow_pc = false;
                self.top = a;
                self.cursor = Some(a);
            }
            if ui.small_button("⏶").on_hover_text("Earlier").clicked() {
                self.follow_pc = false;
                self.top = disasm_start(&d.mem, self.top, 4);
            }
            if ui.small_button("⏷").on_hover_text("Later").clicked() {
                self.follow_pc = false;
                let mut a = self.top;
                for _ in 0..8 {
                    a = a.wrapping_add(disasm(&d.mem, a).1);
                }
                self.top = a;
            }
        });
        if self.follow_pc {
            self.top = disasm_start(&d.mem, d.cpu.pc, 6);
        }
        // Mouse wheel scrolls by instructions.
        let rect = ui.available_rect_before_wrap();
        if ui.rect_contains_pointer(rect) {
            self.scroll_acc += ui.input(|i| i.smooth_scroll_delta.y);
        }
        while self.scroll_acc.abs() >= 12.0 {
            self.follow_pc = false;
            if self.scroll_acc > 0.0 {
                self.top = disasm_start(&d.mem, self.top, 1);
            } else {
                self.top = self.top.wrapping_add(disasm(&d.mem, self.top).1);
            }
            self.scroll_acc -= 12.0 * self.scroll_acc.signum();
        }
        let mut a = self.top;
        let mut toggle = None;
        let mut lines = 0;
        while lines < self.disasm_rows {
            let (text, len) = disasm(&d.mem, a);
            for l in self.symbols.labels(a) {
                ui.label(RichText::new(format!("{l}:")).monospace().color(LABEL_COLOR));
                lines += 1;
            }
            let is_pc = a == d.cpu.pc;
            let bp = self.breakpoints.iter().find(|b| b.addr == a);
            let bytes: String =
                (0..len).map(|i| format!("{:02X}", d.mem[a.wrapping_add(i) as usize])).collect::<Vec<_>>().join(" ");
            let marker = match (bp, is_pc) {
                (Some(b), _) if !b.enabled => "○",
                (Some(_), _) => "●",
                _ => " ",
            };
            let line = format!(
                "{marker}{}{a:04X}  {bytes:<11} {}",
                if is_pc { "▶" } else { " " },
                self.symbols.annotate(&text)
            );
            let mut rt = RichText::new(line).monospace();
            if is_pc {
                rt = rt.color(PC_COLOR).strong();
            } else if bp.is_some() {
                rt = rt.color(BP_COLOR);
            }
            if self.cursor == Some(a) {
                rt = rt.background_color(Color32::from_rgb(45, 55, 75));
            }
            let r = ui.add(egui::Label::new(rt).sense(egui::Sense::click()));
            if r.double_clicked() {
                toggle = Some(a);
            } else if r.clicked() {
                self.cursor = Some(a);
            }
            r.context_menu(|ui| {
                if ui.button("Toggle breakpoint").clicked() {
                    toggle = Some(a);
                    ui.close();
                }
                if ui.button("Run to here").clicked() {
                    actions.push(Action::Debug(DebugCmd::RunTo(a)));
                    ui.close();
                }
                if ui.button("Set PC here").clicked() {
                    actions.push(Action::Debug(DebugCmd::SetPc(a)));
                    ui.close();
                }
                if ui.button("Show in memory").clicked() {
                    self.memory.goto(a);
                    self.memory_open = true;
                    ui.close();
                }
            });
            a = a.wrapping_add(len);
            lines += 1;
        }
        ui.label(RichText::new("Click: select · double-click: breakpoint · right-click: more").small().color(DIM));
        if let Some(addr) = toggle {
            self.toggle_breakpoint(addr, actions);
        }
    }

    fn breakpoint_lists(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.label(RichText::new("Breakpoints").strong());
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.bp_addr).hint_text("address/label").desired_width(90.0));
            ui.add(
                egui::TextEdit::singleline(&mut self.bp_cond).hint_text("condition (optional)").desired_width(120.0),
            );
        });
        ui.horizontal(|ui| {
            if ui.button("Add").clicked() {
                self.bp_error = None;
                match self.symbols.parse_address(&self.bp_addr) {
                    None => self.bp_error = Some("unknown address or label".into()),
                    Some(addr) => {
                        let cond = self.bp_cond.trim().to_string();
                        if let Err(e) = (!cond.is_empty()).then(|| zx::Condition::parse(&cond)).transpose() {
                            self.bp_error = Some(e);
                        } else {
                            self.breakpoints.retain(|b| b.addr != addr);
                            self.breakpoints.push(Breakpoint { addr, condition: cond, enabled: true });
                            self.breakpoints.sort_by_key(|b| b.addr);
                            self.bp_addr.clear();
                            self.bp_cond.clear();
                            self.send_breakpoints(actions);
                        }
                    }
                }
            }
            // Narrow docks: an ellipsis, not a clipped word (U1-5).
            ui.add(egui::Label::new(RichText::new("e.g. A == 0 && (HL) > $80").small().color(DIM)).truncate());
        });
        if let Some(e) = &self.bp_error {
            ui.label(RichText::new(e).color(BP_COLOR).small());
        }
        let mut changed = false;
        let mut remove = None;
        for (i, b) in self.breakpoints.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                changed |= ui.checkbox(&mut b.enabled, "").changed();
                let name = self.symbols.describe(b.addr);
                ui.add(egui::Label::new(RichText::new(&name).monospace()).truncate()).on_hover_text(&name);
                let r = ui.add(egui::TextEdit::singleline(&mut b.condition).hint_text("always").desired_width(110.0));
                let parse = (!b.condition.trim().is_empty()).then(|| zx::Condition::parse(&b.condition)).transpose();
                if let Err(e) = &parse {
                    ui.label(RichText::new("⚠").color(BP_COLOR)).on_hover_text(e);
                }
                if r.lost_focus() && parse.is_ok() {
                    changed = true;
                }
                if ui.small_button("✖").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.breakpoints.remove(i);
            changed = true;
        }
        if changed {
            self.send_breakpoints(actions);
        }

        ui.add_space(8.0);
        ui.label(RichText::new("Watchpoints").strong());
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("wpkind").selected_text(kind_name(self.wp_kind)).width(80.0).show_ui(
                ui,
                |ui| {
                    for k in [zx::WatchKind::Read, zx::WatchKind::Write, zx::WatchKind::In, zx::WatchKind::Out] {
                        ui.selectable_value(&mut self.wp_kind, k, kind_name(k));
                    }
                },
            );
            let port = matches!(self.wp_kind, zx::WatchKind::In | zx::WatchKind::Out);
            ui.add(
                egui::TextEdit::singleline(&mut self.wp_a)
                    .hint_text(if port { "port" } else { "from" })
                    .desired_width(60.0),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.wp_b)
                    .hint_text(if port { "mask FFFF" } else { "to" })
                    .desired_width(60.0),
            );
            if ui.button("Add").clicked() {
                let a = self.symbols.parse_address(&self.wp_a);
                let b = if self.wp_b.trim().is_empty() {
                    Some(if port { 0xFFFF } else { a.unwrap_or(0) })
                } else {
                    self.symbols.parse_address(&self.wp_b)
                };
                match (a, b) {
                    (Some(a), Some(b)) => {
                        let w = if port {
                            zx::Watchpoint::port(self.wp_kind, a, b)
                        } else {
                            zx::Watchpoint::memory(self.wp_kind, a.min(b), a.max(b))
                        };
                        self.watchpoints.push((w, true));
                        self.wp_a.clear();
                        self.wp_b.clear();
                        self.wp_error = None;
                        self.send_watchpoints(actions);
                    }
                    _ => self.wp_error = Some("bad address".into()),
                }
            }
        });
        if let Some(e) = &self.wp_error {
            ui.label(RichText::new(e).color(BP_COLOR).small());
        }
        let mut changed = false;
        let mut remove = None;
        for (i, (w, on)) in self.watchpoints.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                changed |= ui.checkbox(on, "").changed();
                let text = match w.kind {
                    zx::WatchKind::In | zx::WatchKind::Out => {
                        format!("{} ${:04X} mask ${:04X}", kind_name(w.kind), w.start, w.end)
                    }
                    _ if w.start == w.end => format!("{} {}", kind_name(w.kind), self.symbols.describe(w.start)),
                    _ => format!("{} ${:04X}-${:04X}", kind_name(w.kind), w.start, w.end),
                };
                ui.label(RichText::new(text).monospace());
                if ui.small_button("✖").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.watchpoints.remove(i);
            changed = true;
        }
        if changed {
            self.send_watchpoints(actions);
        }
        ui.add_space(8.0);
        ui.label(RichText::new(format!("Symbols: {}", self.symbols.len())).small().color(DIM));
    }
}
