//! Trace: the last executed instructions with registers.

use egui::{Color32, RichText};

use crate::emu::DebugSnapshot;
use crate::symbols::Symbols;

pub struct TraceView {
    capacity: usize,
}

impl Default for TraceView {
    fn default() -> Self {
        TraceView { capacity: 10_000 }
    }
}

impl TraceView {
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, d: &DebugSnapshot, symbols: &Symbols) {
        if d.trace.is_empty() {
            // Empty state (F30).
            ui.label(RichText::new("Nothing traced yet.").strong());
            ui.label(
                RichText::new(
                    "While this tab is open, the machine keeps its last instructions with the registers. \
                     Run it, or step in the Debugger (F6), and they show here, newest at the bottom.",
                )
                .weak(),
            );
        }
        ui.horizontal(|ui| {
            ui.label("Keep the last");
            for n in [1_000usize, 10_000, 100_000] {
                ui.selectable_value(&mut self.capacity, n, format!("{n}"));
            }
            ui.label("instructions");
            ui.separator();
            if ui.button("Save…").clicked()
                && let Some(p) =
                    rfd::FileDialog::new().set_file_name("trace.txt").add_filter("Text", &["txt"]).save_file()
            {
                let text: String = d.trace.iter().map(|e| line(e, d, symbols) + "\n").collect();
                if let Err(e) = std::fs::write(&p, text) {
                    log::error!("{}: {e}", p.display());
                }
            }
        });
        ui.label(
            RichText::new("Disassembly uses current memory (self-modifying code may differ). Newest at the bottom.")
                .small()
                .color(Color32::GRAY),
        );
        ui.label(
            RichText::new(format!(
                "{:>7} {:>5} {:<18} {:<20} AF   BC   DE   HL   IX   IY   SP",
                "frame", "T", "PC", "instruction"
            ))
            .monospace()
            .color(Color32::from_rgb(130, 200, 255)),
        );
        let row_h = ui.text_style_height(&egui::TextStyle::Monospace);
        egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).show_rows(
            ui,
            row_h,
            d.trace.len(),
            |ui, range| {
                for e in &d.trace[range] {
                    let mut rt = RichText::new(line(e, d, symbols)).monospace();
                    if e.pc == d.cpu.pc {
                        rt = rt.color(super::PC_COLOR);
                    }
                    ui.label(rt);
                }
            },
        );
    }
}

fn line(e: &zx::TraceEntry, d: &DebugSnapshot, symbols: &Symbols) -> String {
    let (text, _) = super::disasm(&d.mem, e.pc);
    format!(
        "{:>7} {:>5} {:<18} {:<20} {:04X} {:04X} {:04X} {:04X} {:04X} {:04X} {:04X}",
        e.frame,
        e.t,
        symbols.describe(e.pc),
        symbols.annotate(&text),
        e.af,
        e.bc,
        e.de,
        e.hl,
        e.ix,
        e.iy,
        e.sp
    )
}
