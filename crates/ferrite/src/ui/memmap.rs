//! S6: the Memory budget tab. A live map of all 64K (and, on the 128K,
//! of each bank) from the project's last build (`zxc::memmap`): every
//! byte coloured by what it is (ROM, screen, attributes, system
//! variables, the BASIC area; compiled code by function, Kit modules,
//! runtime routines, hand-written code; data by symbol, far calls, stack,
//! heap, free). With the program running, the machine is laid over it:
//! the bank paged at $C000, SP and the deepest stack seen, the BASIC
//! area from the system variables, and the bytes written since the
//! build was loaded (the debugger's access tracking while the tab is on
//! screen). Hover: the symbol, range, bytes and source line; click: the
//! source in the Editor (double-click: the memory view). Beside the map:
//! totals per kind and per bank, the free space and the largest free
//! block, and "What would moving this to a bank save?" (the move
//! analysis, `zxc::memmap::analyse_move`).

use std::path::{Path, PathBuf};

use egui::{Color32, RichText, Sense, Stroke, pos2, vec2};
use zxc::memmap::{self, Area, Kind, MemMap, MoveReport, Region};

use super::theme;
use crate::emu::Status;

/// What the panel asks the studio for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Want {
    /// Open this file at this line (1-based) in the Editor.
    Source(PathBuf, usize),
    /// Show this address in the Memory tab's hex editor.
    Memory(u16),
}

/// A move asked for before the map was ready (the Editor's menu, a
/// script): names (or a file and line to find the function), and the
/// bank.
#[derive(Clone, Debug, Default)]
struct Pending {
    names: Vec<String>,
    at: Option<(String, u32)>,
    /// `hot:N`: bank N's hot code.
    hot: Option<u8>,
    to: Option<u8>,
}

/// The rows the map is drawn in (1 KB each for the 64K, 256 bytes for a
/// bank).
const ROWS: u32 = 64;

pub struct MemBudget {
    pub open: bool,
    /// `None`: the 64K; `Some(n)`: bank n.
    view: Option<u8>,
    build_key: Option<(usize, u16, u64)>,
    live_key: Option<(u32, u32, u16)>,
    map: Option<MemMap>,
    model128: bool,
    /// Bytes written since the build was loaded (a flag a byte).
    written: Vec<bool>,
    mem_version: u64,
    deepest: Option<u16>,
    running: bool,
    paged: Option<u8>,
    sp: u16,
    /// The selection for the move analysis.
    selected: Vec<String>,
    sel_title: String,
    to: u8,
    with_data: bool,
    report: Option<(Vec<String>, u8, MoveReport)>,
    hovered: Option<u16>,
    pending: Option<Pending>,
    /// What the studio should do (taken each frame).
    pub want: Option<Want>,
    /// The project folder (source paths are relative to it).
    dir: Option<PathBuf>,
    /// The map as last drawn: its bytes' rectangle, row height, first
    /// address and bytes a row (tests: where an address is).
    last_map: Option<(egui::Rect, f32, u32, u32)>,
}

impl Default for MemBudget {
    fn default() -> Self {
        MemBudget {
            open: false,
            view: None,
            build_key: None,
            live_key: None,
            map: None,
            model128: false,
            written: vec![false; 0x10000],
            mem_version: 0,
            deepest: None,
            running: false,
            paged: None,
            sp: 0,
            selected: Vec::new(),
            sel_title: String::new(),
            to: 4,
            with_data: true,
            report: None,
            hovered: None,
            pending: None,
            want: None,
            dir: None,
            last_map: None,
        }
    }
}

/// A kind's colour on the map (the theme's chart palette and greys).
pub fn kind_color(k: Kind) -> Color32 {
    match k {
        Kind::Rom => Color32::from_rgb(78, 80, 88),
        Kind::Screen => Color32::from_rgb(52, 84, 120),
        Kind::Attributes => Color32::from_rgb(98, 76, 132),
        Kind::SysVars => Color32::from_rgb(120, 98, 70),
        Kind::Basic => Color32::from_rgb(110, 118, 60),
        Kind::Code => theme::SKY,
        Kind::Kit => theme::BLUISH_GREEN,
        Kind::Runtime => Color32::from_rgb(120, 200, 200),
        Kind::Asm => theme::ORANGE,
        Kind::FarCalls => theme::PURPLE,
        Kind::Data => theme::YELLOW,
        Kind::Stack => theme::VERMILION,
        Kind::Heap => Color32::from_rgb(230, 120, 200),
        Kind::Free => Color32::from_rgb(34, 36, 41),
    }
}

/// Neighbouring functions and symbols in alternating shades.
fn region_color(r: &Region) -> Color32 {
    let c = kind_color(r.kind);
    if !matches!(r.kind, Kind::Code | Kind::Kit | Kind::Asm | Kind::Data | Kind::Runtime) {
        return c;
    }
    let h = r.name.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32);
    let f = [1.0, 0.82, 0.66][(h % 3) as usize];
    Color32::from_rgb((c.r() as f32 * f) as u8, (c.g() as f32 * f) as u8, (c.b() as f32 * f) as u8)
}

fn word(mem: &[u8], a: usize) -> u32 {
    mem[a] as u32 | (mem[a + 1] as u32) << 8
}

fn paged_bank(paging: &str) -> Option<u8> {
    paging.split(" | ").nth(3)?.split(',').next()?.trim().strip_prefix("RAM ")?.parse().ok()
}

impl MemBudget {
    /// Ask for a move analysis (the Editor's menu: the word right-clicked
    /// in `path` at `line`, 0-based).
    pub fn request_move(&mut self, word: &str, path: Option<&Path>, line: usize) {
        let rel = match (path, &self.dir) {
            (Some(p), Some(d)) => p.strip_prefix(d).unwrap_or(p).to_string_lossy().replace('\\', "/"),
            (Some(p), None) => p.to_string_lossy().to_string(),
            _ => String::new(),
        };
        self.pending = Some(Pending { names: if word.is_empty() { Vec::new() } else { vec![word.to_string()] }, at: Some((rel, line as u32 + 1)), hot: None, to: None });
        self.open = true;
    }

    /// `--open-window mem-budget:...` (scripts): `bank=N` shows bank N;
    /// `move=a,b:N` analyses moving a and b to bank N; `move=hot1:4`
    /// bank 1's hot code to bank 4.
    pub fn script(&mut self, arg: &str) {
        self.open = true;
        if let Some(b) = arg.strip_prefix("bank=") {
            self.view = b.parse().ok();
        } else if let Some(m) = arg.strip_prefix("move=") {
            let (names, to) = m.rsplit_once(':').unwrap_or((m, "4"));
            let mut p = Pending { to: to.parse().ok(), ..Pending::default() };
            match names.strip_prefix("hot") {
                Some(n) if n.parse::<u8>().is_ok() => p.hot = n.parse().ok(),
                _ => p.names = names.split(',').map(str::to_string).collect(),
            }
            self.pending = Some(p);
        }
    }

    #[allow(dead_code)] // (tests)
    pub fn map(&self) -> Option<&MemMap> {
        self.map.as_ref()
    }

    #[allow(dead_code)] // (tests)
    pub fn report(&self) -> Option<&MoveReport> {
        self.report.as_ref().map(|r| &r.2)
    }

    /// Bring the map up to date: the build, then the running machine.
    pub fn update(&mut self, built: Option<&crate::project::Built>, manifest: Option<&zx_pack::Manifest>, dir: Option<PathBuf>, st: &Status) {
        self.dir = dir;
        let Some(b) = built else {
            self.map = None;
            self.build_key = None;
            return;
        };
        let pb = &b.project;
        let key = (pb.build.asm.len(), pb.build.entry, b.millis.to_bits());
        let man128 = manifest.is_some_and(|m| m.model == zx_pack::Target::Spectrum128k || m.models.iter().any(|x| x.is_128k_family()));
        let new_build = self.build_key != Some(key);
        if new_build {
            self.build_key = Some(key);
            self.written.iter_mut().for_each(|w| *w = false);
            self.deepest = None;
            self.report = None;
            self.live_key = None;
        }
        // Is the machine running this build? (The image's bytes at the
        // entry point are in memory.)
        let d = st.debug.as_ref();
        self.running = d.is_some_and(|d| {
            let img = pb.build.image();
            let at = pb.build.entry as usize;
            let Some((s, bytes)) = img.iter().find(|(s, v)| (*s as usize..*s as usize + v.len()).contains(&at)) else { return false };
            let off = at - *s as usize;
            let n = (bytes.len() - off).min(32);
            n > 0 && (0..n).filter(|&i| d.mem.get(at + i) == Some(&bytes[off + i])).count() * 10 >= n * 9
        });
        self.model128 = man128 || (self.running && !st.model.is_48k_class());
        let mut live = None;
        if let Some(d) = d.filter(|_| self.running) {
            self.sp = d.cpu.sp;
            self.paged = paged_bank(&d.paging);
            if d.mem_version != self.mem_version {
                self.mem_version = d.mem_version;
                for (i, &a) in d.access.iter().enumerate().take(0x10000) {
                    if a & 2 != 0 {
                        self.written[i] = true;
                    }
                }
            }
            // The deepest stack: SP, and stack bytes written below it.
            let top = self.map.as_ref().and_then(|m| m.stack_top).map(u32::from).or(pb.output.report.clear.map(|c| c as u32 + 1)).unwrap_or(0x10000);
            let mut deep = self.deepest.unwrap_or(d.cpu.sp).min(d.cpu.sp);
            if (d.cpu.sp as u32) < top && top - (d.cpu.sp as u32) < 0x2000 {
                let mut a = d.cpu.sp as u32;
                while a > 0x5D00 && self.written[a as usize - 1] && top - a < 0x2000 {
                    a -= 1;
                }
                deep = deep.min(a as u16);
            }
            self.deepest = Some(deep);
            let m = &d.mem;
            if m.len() >= 0x10000 {
                live = Some((word(m, 0x5C65), word(m, 0x5CB2), deep & 0xFFF0));
            }
        } else {
            self.paged = None;
        }
        if new_build || self.map.is_none() || live != self.live_key {
            self.live_key = live;
            let lv = d.filter(|_| self.running).map(|d| memmap::Live { mem: &d.mem, sp: d.cpu.sp, deepest: self.deepest, paged: None });
            self.map = Some(memmap::of_project(pb, self.model128, lv.as_ref()));
        }
        if self.view.is_some_and(|v| !self.model128 || v > 7) {
            self.view = None;
        }
        // A move asked for while there was no map.
        if let Some(p) = self.pending.take() {
            let map = self.map.as_ref().expect("map");
            let mut names: Vec<String> = p.names.iter().filter(|n| map.function(n).is_some() || pb.build.module.globals.iter().any(|g| g.name == **n)).cloned().collect();
            if let Some(h) = p.hot {
                names = memmap::hot_in_bank(&pb.build, h);
                self.sel_title = format!("bank {h}'s hot code ({} functions)", names.len());
            }
            if names.is_empty()
                && let Some((file, line)) = &p.at
            {
                // The function whose lines hold the line.
                if let Some(f) = map.functions.iter().filter(|f| f.file == *file && (f.line..=f.last).contains(line)).min_by_key(|f| f.last - f.line) {
                    names.push(f.name.clone());
                }
            }
            if !names.is_empty() {
                if p.hot.is_none() {
                    self.sel_title = names.join(", ");
                }
                self.selected = names;
                if let Some(t) = p.to {
                    self.to = t;
                } else {
                    self.to = self.suggest_bank(pb);
                }
            } else if let Some((file, line)) = p.at {
                self.sel_title = format!("nothing compiled at {file}:{line} (C and BASIC functions, data symbols)");
                self.selected.clear();
            }
        }
        // The analysis, when its question changed.
        if !self.selected.is_empty() {
            let mut names = self.selected.clone();
            if self.with_data {
                for g in memmap::banked_data_of(&pb.build, &self.selected) {
                    if !names.contains(&g) {
                        names.push(g);
                    }
                }
            }
            let fresh = self.report.as_ref().is_none_or(|(n, t, _)| *n != names || *t != self.to);
            if fresh {
                let profile = d.and_then(|d| d.profile.clone());
                let r = memmap::analyse_move(&pb.build, &names, self.to, self.model128, profile.as_ref().map(|p| p.as_slice()));
                self.report = Some((names, self.to, r));
            }
        }
    }

    /// The first uncontended bank on the 128K with the most room.
    fn suggest_bank(&self, pb: &zxc::project::ProjectBuild) -> u8 {
        let free = |b: u8| pb.build.bank_map.as_ref().and_then(|m| m.free(b)).unwrap_or(16382);
        if free(4) >= free(6) { 4 } else { 6 }
    }

    /// The regions shown for the view (the 64K with the paged bank at
    /// $C000).
    fn regions<'a>(&self, map: &'a MemMap) -> (u32, u32, Vec<&'a Region>) {
        match self.view {
            Some(b) => {
                let a = map.area(Some(b));
                (a.base as u32, a.size, a.regions.iter().collect())
            }
            None => {
                let paged = self.paged.filter(|&p| p != 0 && self.model128);
                match paged {
                    Some(p) => {
                        let mut v: Vec<&Region> = map.main.regions.iter().filter(|r| r.start < 0xC000).collect();
                        v.extend(map.area(Some(p)).regions.iter());
                        (0, 0x10000, v)
                    }
                    None => (0, 0x10000, map.main.regions.iter().collect()),
                }
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let Some(map) = self.map.take() else {
            ui.add_space(8.0);
            ui.label(RichText::new("Memory budget").strong());
            ui.label(
                RichText::new(
                    "Build the project (Project tab, 🔨 Build or Build & Run): the map of all 64K, and of each bank on the 128K, \
                     comes from the build's listing. While the game runs, the machine's state is laid over it.",
                )
                .color(theme::TEXT_WEAK),
            );
            return;
        };
        self.top_bar(ui, &map);
        let wide = ui.available_width() >= 760.0;
        if wide {
            let h = ui.available_height();
            let w = ui.available_width();
            let left = if w >= 1300.0 { (w * 0.48).clamp(360.0, 900.0) } else { (w * 0.55).clamp(360.0, 900.0) };
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(vec2(left, h), egui::Layout::top_down(egui::Align::Min), |ui| self.map_ui(ui, &map));
                ui.separator();
                // Room for two columns: the totals and banks, then the
                // move analysis beside them.
                if ui.available_width() >= 640.0 {
                    egui::ScrollArea::vertical().id_salt("membudget-side").auto_shrink([true, false]).max_width(330.0).show(ui, |ui| {
                        ui.vertical(|ui| self.totals_ui(ui, &map));
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().id_salt("membudget-move").auto_shrink([false, false]).show(ui, |ui| ui.vertical(|ui| self.move_ui(ui, &map)));
                } else {
                    egui::ScrollArea::vertical().id_salt("membudget-side").auto_shrink([false, false]).show(ui, |ui| ui.vertical(|ui| self.side_ui(ui, &map)));
                }
            });
        } else {
            egui::ScrollArea::vertical().id_salt("membudget-all").auto_shrink([false, false]).show(ui, |ui| {
                ui.allocate_ui_with_layout(vec2(ui.available_width(), (ROWS * 6 + 60) as f32), egui::Layout::top_down(egui::Align::Min), |ui| self.map_ui(ui, &map));
                self.side_ui(ui, &map);
            });
        }
        self.map = Some(map);
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, map: &MemMap) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.view, None, "64K").on_hover_text("What the CPU sees ($0000-$FFFF)");
            if self.model128 {
                for b in 0..8u8 {
                    let note = match b {
                        5 => " (the screen, at $4000)",
                        2 => " (at $8000)",
                        0 => " (at $C000 at start)",
                        _ => "",
                    };
                    let c = if memmap_contended(b) { " · contended on the 128K/+2" } else { "" };
                    ui.selectable_value(&mut self.view, Some(b), format!("{b}")).on_hover_text(format!("RAM bank {b}{note}{c}"));
                }
            }
            ui.separator();
            let live = if self.running {
                let mut s = String::from("● live");
                if let Some(p) = self.paged.filter(|_| self.model128) {
                    s += &format!(" · bank {p} at $C000");
                }
                s += &format!(" · SP ${:04X}", self.sp);
                if let (Some(d), Some(t)) = (self.deepest, map.stack_top) {
                    s += &format!(" · stack reached ${d:04X} ({} bytes)", (t as u32).saturating_sub(d as u32));
                }
                let n = self.written.iter().filter(|w| **w).count();
                s += &format!(" · {n} bytes written since load (while this tab is open)");
                RichText::new(s).color(theme::OK)
            } else {
                RichText::new("the build's layout (the game is not running it: no live state)").color(theme::TEXT_WEAK)
            };
            ui.label(live.small());
        });
    }

    fn map_ui(&mut self, ui: &mut egui::Ui, map: &MemMap) {
        let (base, size, regions) = self.regions(map);
        let per_row = size / ROWS;
        let label_w = 46.0;
        let w = (ui.available_width() - label_w - 4.0).max(120.0);
        let row_h = ((ui.available_height() - 56.0) / ROWS as f32).clamp(4.0, 10.0).floor();
        let (rect, resp) = ui.allocate_exact_size(vec2(label_w + w, row_h * ROWS as f32 + 2.0), Sense::click());
        let p = ui.painter_at(rect);
        let x0 = rect.left() + label_w;
        let px = |off: u32| x0 + w * (off as f32 / per_row as f32);
        let bytes_rect = egui::Rect::from_min_size(pos2(x0, rect.top()), vec2(w, row_h * ROWS as f32));
        self.last_map = Some((bytes_rect, row_h, base, per_row));
        p.rect_filled(bytes_rect, 0.0, kind_color(Kind::Free));
        for r in &regions {
            let (mut a, end) = (r.start as u32 - base, r.end() - base);
            let c = region_color(r);
            while a < end {
                let row = a / per_row;
                let row_end = ((row + 1) * per_row).min(end);
                let y = rect.top() + row as f32 * row_h;
                let (xa, xb) = (px(a - row * per_row), px(row_end - row * per_row));
                p.rect_filled(egui::Rect::from_min_max(pos2(xa, y), pos2(xb.max(xa + 0.5), y + row_h - 1.0)), 0.0, c);
                a = row_end;
            }
        }
        // Written since load (the 64K): a tick under the row where any
        // byte was.
        if self.running && self.view.is_none() {
            let cols = w as u32;
            for row in 0..ROWS {
                for c in 0..cols {
                    let a0 = row * per_row + c * per_row / cols;
                    let a1 = (row * per_row + (c + 1) * per_row / cols).max(a0 + 1);
                    if (a0..a1).any(|a| self.written[a as usize]) {
                        let y = rect.top() + (row + 1) as f32 * row_h - 2.0;
                        p.line_segment([pos2(x0 + c as f32, y), pos2(x0 + c as f32 + 1.0, y)], Stroke::new(1.5, Color32::WHITE));
                    }
                }
            }
        }
        // SP.
        if self.running && self.view.is_none() {
            let a = self.sp as u32;
            let (row, col) = (a / per_row, a % per_row);
            let y = rect.top() + row as f32 * row_h;
            p.line_segment([pos2(px(col), y - 1.0), pos2(px(col), y + row_h)], Stroke::new(2.0, theme::ERROR));
        }
        // Addresses.
        for row in (0..ROWS).step_by(8) {
            let a = base + row * per_row;
            p.text(pos2(rect.left() + 2.0, rect.top() + row as f32 * row_h), egui::Align2::LEFT_TOP, format!("${a:04X}"), egui::FontId::monospace(10.0), theme::TEXT_WEAK);
        }
        // Hover and click.
        self.hovered = None;
        if let Some(pt) = resp.hover_pos()
            && pt.x >= x0
        {
            let row = (((pt.y - rect.top()) / row_h).floor().max(0.0) as u32).min(ROWS - 1);
            let col = (((pt.x - x0) / w * per_row as f32).floor().max(0.0) as u32).min(per_row - 1);
            let a = (base + row * per_row + col) as u16;
            self.hovered = Some(a);
            let i = regions.partition_point(|r| r.end() <= a as u32);
            if let Some(r) = regions.get(i).filter(|r| r.contains(a)) {
                let r: Region = (*r).clone();
                let tip = self.region_text(map, &r, a);
                resp.clone().on_hover_ui_at_pointer(|ui| {
                    ui.label(RichText::new(&r.name).strong());
                    ui.label(tip);
                });
                if resp.double_clicked() {
                    self.want = Some(Want::Memory(a));
                } else if resp.clicked() {
                    self.select(map, &r);
                    if let Some(f) = &r.file {
                        let line = map.line_at(self.view, a).filter(|x| x.0 == f).map_or(r.line, |x| x.1);
                        if let Some(d) = &self.dir {
                            self.want = Some(Want::Source(d.join(f), line.max(1) as usize));
                        }
                    }
                }
            }
        }
        // The legend.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let area = self.area(map);
            for (k, _) in area.totals() {
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().rect_filled(r, 2.0, kind_color(k));
                ui.label(RichText::new(k.name()).small());
            }
        });
        ui.label(RichText::new("Hover: what a byte is · click: its source in the Editor, and select it below · double-click: the memory view").small().color(theme::TEXT_WEAK));
    }

    fn area<'a>(&self, map: &'a MemMap) -> &'a Area {
        map.area(self.view)
    }

    fn region_text(&self, map: &MemMap, r: &Region, a: u16) -> String {
        let mut s = format!("{} · ${:04X}-${:04X} · {} bytes", r.kind.name(), r.start, r.end() - 1, r.len);
        if let Some(b) = self.view {
            s += &format!(" (bank {b})");
        }
        if let Some((f, l)) = map.line_at(self.view, a) {
            s += &format!("\n${a:04X}: {f}:{l}");
        } else if let Some(f) = &r.file {
            s += &format!("\n{f}{}", if r.line > 0 { format!(":{}", r.line) } else { String::new() });
        }
        if self.running && self.view.is_none() {
            let w = (r.start as u32..r.end()).filter(|&x| self.written[x as usize]).count();
            if w > 0 {
                s += &format!("\nwritten since load: {w} of its bytes");
            }
        }
        s
    }

    fn select(&mut self, map: &MemMap, r: &Region) {
        let known = map.function(&r.name).is_some() || r.kind == Kind::Data;
        if known {
            self.selected = vec![r.name.clone()];
            self.sel_title = r.name.clone();
        }
    }

    fn side_ui(&mut self, ui: &mut egui::Ui, map: &MemMap) {
        self.totals_ui(ui, map);
        ui.add_space(8.0);
        self.move_ui(ui, map);
    }

    /// The totals of the area shown, its free space, the stack and the
    /// banks' table.
    fn totals_ui(&mut self, ui: &mut egui::Ui, map: &MemMap) {
        let area = self.area(map);
        ui.label(RichText::new(format!("{} · {} bytes", if self.view.is_none() { "All 64K".to_string() } else { area.title() }, area.size)).strong());
        egui::Grid::new("membudget-totals").num_columns(3).spacing([12.0, 2.0]).striped(true).show(ui, |ui| {
            for (k, n) in area.totals() {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter().rect_filled(r, 2.0, kind_color(k));
                    ui.label(k.name());
                });
                ui.label(RichText::new(format!("{n:>6}")).monospace());
                ui.label(RichText::new(format!("{:>5.1} %", 100.0 * n as f64 / area.size as f64)).monospace().color(theme::TEXT_WEAK));
                ui.end_row();
            }
        });
        match area.largest_free() {
            Some((at, n)) => ui.label(format!("Free: {} bytes; the largest block {n} at ${at:04X}-${:04X}", area.bytes(Kind::Free), at as u32 + n - 1)),
            None => ui.label("Free: none"),
        };
        if let Some(t) = map.stack_top
            && self.view.is_none()
        {
            let s = if map.stack_measured { "measured while it ran" } else { "not measured (the map shows 64 bytes): run the game" };
            ui.label(RichText::new(format!("Stack: below ${t:04X}, depth {s}")).small().color(theme::TEXT_WEAK));
        }
        if self.model128 {
            ui.add_space(6.0);
            ui.label(RichText::new("Banks").strong());
            egui::Grid::new("membudget-banks").num_columns(5).spacing([12.0, 2.0]).striped(true).show(ui, |ui| {
                for h in ["bank", "used", "free", "largest free", "contended"] {
                    ui.label(RichText::new(h).small().color(theme::TEXT_WEAK));
                }
                ui.end_row();
                for b in &map.banks {
                    let k = b.bank.unwrap_or(0);
                    let free = b.bytes(Kind::Free);
                    if ui.selectable_label(self.view == Some(k), format!("{k}")).clicked() {
                        self.view = Some(k);
                    }
                    ui.label(RichText::new(format!("{:>5}", b.size - free)).monospace());
                    ui.label(RichText::new(format!("{free:>5}")).monospace());
                    ui.label(RichText::new(format!("{:>5}", b.largest_free().map_or(0, |x| x.1))).monospace());
                    let c = match (memmap_contended(k), k >= 4) {
                        (true, true) => "128K, +2A",
                        (true, false) => "128K",
                        (false, true) => "+2A",
                        (false, false) => "",
                    };
                    ui.label(RichText::new(c).small());
                    ui.end_row();
                }
            });
        }
        if let Some(a) = self.hovered
            && let Some(r) = area_at(self, map, a)
        {
            ui.add_space(4.0);
            ui.label(RichText::new(format!("${a:04X}: {}", r.name)).monospace().small());
        }
    }

    fn move_ui(&mut self, ui: &mut egui::Ui, map: &MemMap) {
        ui.label(RichText::new("What would moving this to a bank save?").strong());
        if self.selected.is_empty() {
            ui.label(
                RichText::new(if self.sel_title.is_empty() {
                    "Click a function or a data symbol on the map, or right-click one in the Editor."
                } else {
                    &self.sel_title
                })
                .small()
                .color(theme::TEXT_WEAK),
            );
        } else {
            ui.label(RichText::new(&self.sel_title).monospace());
        }
        if !self.model128 {
            ui.label(
                RichText::new("This build runs on the 48K: there are no banks to move code to (a 128K project's ferrite-game.toml has model = \"128k\").")
                    .small()
                    .color(theme::TEXT_WEAK),
            );
        }
        ui.add_enabled_ui(self.model128, |ui| ui.horizontal_wrapped(|ui| {
            ui.label("to bank");
            for b in [0u8, 1, 3, 4, 6, 7] {
                ui.selectable_value(&mut self.to, b, format!("{b}")).on_hover_text(if memmap_contended(b) { "contended on the 128K and +2" } else { "not contended on the 128K and +2" });
            }
            ui.checkbox(&mut self.with_data, "with its banked data").on_hover_text("Also move the banked variables the functions use (only code in their bank sees them), and the banked data those point to");
        }));
        // Quick choices: hot code in a contended bank (M10b's hint).
        for b in [1u8, 3] {
            let n = map.functions.iter().filter(|f| f.bank == Some(b)).count();
            if n > 0 && ui.small_button(format!("Bank {b}'s hot code (contended on the 128K)")).clicked() {
                self.pending = Some(Pending { hot: Some(b), to: Some(self.to), ..Pending::default() });
            }
        }
        let Some((_, _, r)) = &self.report else { return };
        if self.selected.is_empty() {
            return;
        }
        let color = if r.allowed() && r.warnings.is_empty() {
            theme::OK
        } else if r.allowed() {
            theme::WARN
        } else {
            theme::ERROR
        };
        ui.label(RichText::new(r.headline()).color(color).strong());
        for line in r.text().lines().skip(1) {
            let c = if line.starts_with("not allowed") {
                theme::ERROR
            } else if line.starts_with("warning") {
                theme::WARN
            } else {
                theme::TEXT_BODY
            };
            ui.add(egui::Label::new(RichText::new(line).small().color(c)).wrap());
        }
        ui.label(RichText::new("An analysis with the banking rules' own checks (M8, M10b), not a rebuild.").small().color(theme::TEXT_WEAK));
    }
}

fn memmap_contended(b: u8) -> bool {
    zxc::banking::CONTENDED_128.contains(&b)
}

fn area_at<'a>(p: &MemBudget, map: &'a MemMap, a: u16) -> Option<&'a Region> {
    match (p.view, p.paged.filter(|&x| x != 0 && p.model128)) {
        (None, Some(k)) if a >= 0xC000 => map.area(Some(k)).at(a),
        _ => map.area(p.view).at(a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paging_text() {
        assert_eq!(paged_bank("ROM 1 | RAM 5 | RAM 2 | RAM 7, screen 5, 7FFD=17"), Some(7));
        assert_eq!(paged_bank("ROM 0 | RAM 5 | RAM 2 | RAM 0"), Some(0));
        assert_eq!(paged_bank("ROM 0 | - | -"), None);
    }

    use crate::ui::code::lang::tests::game_copy;

    /// Remove a `game_copy` (its own folder in the temp dir, only).
    fn remove_copy(dir: &Path) {
        if let Some(root) = dir.ancestors().find(|a| a.file_name().is_some_and(|n| n.to_string_lossy().starts_with("ferrite-u73b-s6"))) {
            let _ = std::fs::remove_dir_all(root);
        }
    }
    use zxc::memmap::Kind;

    fn built(dir: &Path) -> (crate::project::Built, zx_pack::Manifest) {
        let p = crate::project::Project::open(dir).unwrap();
        let b = p.build().unwrap_or_else(|e| panic!("{}", e.message));
        (b, p.manifest.clone())
    }

    fn frame(ctx: &egui::Context, p: &mut MemBudget, w: f32, h: f32, events: Vec<egui::Event>, t: &mut f64) -> egui::FullOutput {
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(w, h))), time: Some(*t), events, ..Default::default() };
        *t += 1.0 / 60.0;
        let mut out = ctx.run_ui(raw, |ui| {
            let r = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(w, h));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::top_down(egui::Align::Min)));
            child.set_clip_rect(r);
            p.ui(&mut child);
        });
        out.textures_delta.clear();
        out
    }

    /// Where address `a` is drawn.
    fn point(p: &MemBudget, a: u32) -> egui::Pos2 {
        let (r, row_h, base, per_row) = p.last_map.unwrap();
        let off = a - base;
        pos2(r.left() + r.width() * ((off % per_row) as f32 + 0.5) / per_row as f32, r.top() + (off / per_row) as f32 * row_h + row_h / 2.0)
    }

    fn click(at: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    /// The tab on a 48K C game (the Kit's demo) and on Glimmerwood 2
    /// (128K, banked): the map's areas add up, it draws at three widths,
    /// a click on a function selects it and opens its source line, and
    /// bank 1's hot code goes to bank 4 in the move analysis (with its
    /// level data: allowed).
    #[test]
    fn panel_on_a_48k_and_a_128k_game() {
        for (game, is128) in [("kit/demo-c", false), ("glimmerwood2", true)] {
            let dir = game_copy(&format!("s6panel{}", is128 as u8), game, &[]);
            let (b, m) = built(&dir);
            let mut p = MemBudget::default();
            p.open = true;
            let st = Status::default();
            p.update(Some(&b), Some(&m), Some(dir.clone()), &st);
            let map = p.map().expect("a map").clone();
            // (The Kit demo runs on the 48K and the 128K: it has banks.)
            let man128 = m.model == zx_pack::Target::Spectrum128k || m.models.iter().any(|x| x.is_128k_family());
            assert_eq!(map.model128, man128, "{game}");
            assert!(map.model128 || !is128);
            assert_eq!(map.main.totals().iter().map(|t| t.1).sum::<u32>(), 65536);
            assert_eq!(map.banks.len(), if map.model128 { 8 } else { 0 });
            for a in &map.banks {
                assert_eq!(a.totals().iter().map(|t| t.1).sum::<u32>(), 16384);
            }
            assert!(!p.running, "nothing runs it");
            let ctx = egui::Context::default();
            let mut t = 0.0;
            for w in [420.0, 900.0, 1500.0] {
                let out = frame(&ctx, &mut p, w, 520.0, vec![], &mut t);
                assert!(out.shapes.len() > 50, "{game} at {w}: {} shapes", out.shapes.len());
            }
            // A click on main's first byte: its source line in the Editor.
            let f = map.function("main").unwrap().clone();
            assert_eq!(f.bank, None);
            let at = point(&p, f.addr as u32);
            frame(&ctx, &mut p, 1500.0, 520.0, vec![egui::Event::PointerMoved(at)], &mut t);
            assert_eq!(p.hovered, Some(f.addr), "{game}");
            frame(&ctx, &mut p, 1500.0, 520.0, vec![click(at, true)], &mut t);
            frame(&ctx, &mut p, 1500.0, 520.0, vec![click(at, false)], &mut t);
            // (The line of the byte clicked: main's first statement.)
            let line = map.line_at(None, f.addr).map(|x| x.1).unwrap();
            assert!(line >= f.line && line <= f.last);
            assert_eq!(p.want.take(), Some(Want::Source(dir.join(&f.file), line as usize)), "{game}");
            assert_eq!(p.selected, vec!["main".to_string()]);
            p.update(Some(&b), Some(&m), Some(dir.clone()), &st);
            let r = p.report().expect("an analysis");
            assert!(r.blockers.iter().any(|x| x.contains("main stays in main memory")), "{}", r.text());
            if is128 {
                // The bank views, then bank 1's hot code to bank 4.
                p.script("bank=1");
                p.update(Some(&b), Some(&m), Some(dir.clone()), &st);
                frame(&ctx, &mut p, 1500.0, 520.0, vec![], &mut t);
                assert!(map.area(Some(1)).bytes(Kind::Code) > 6000);
                p.script("move=hot1:4");
                p.update(Some(&b), Some(&m), Some(dir.clone()), &st);
                let r = p.report().expect("an analysis");
                assert!(r.headline().starts_with("25 functions and 27 variables"), "{}", r.text());
                assert!(r.allowed(), "{}", r.text());
                frame(&ctx, &mut p, 1500.0, 520.0, vec![], &mut t);
            } else {
                assert!(map.main.bytes(Kind::Kit) > 1000);
                // The Editor's request: the function at a line.
                p.request_move("", Some(&dir.join("main.c")), f.line as usize + 1);
                p.update(Some(&b), Some(&m), Some(dir.clone()), &st);
                assert_eq!(p.selected, vec!["main".to_string()]);
                let r = p.report().unwrap();
                assert!(r.blockers.iter().any(|x| x.contains("main stays")), "{}", r.text());
            }
            remove_copy(&dir);
        }
    }

    /// No build: the tab says how to get one.
    #[test]
    fn panel_without_a_build() {
        let mut p = MemBudget::default();
        p.update(None, None, None, &Status::default());
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let out = frame(&ctx, &mut p, 600.0, 400.0, vec![], &mut t);
        assert!(!out.shapes.is_empty());
        assert!(p.map().is_none());
    }
}
