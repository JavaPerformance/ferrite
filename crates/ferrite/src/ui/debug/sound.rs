//! Sound chip view: the AY's registers, decoded per channel.

use egui::{Color32, RichText};

use crate::emu::DebugSnapshot;

const NOTES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

fn note(freq: f64) -> String {
    if !(16.0..20_000.0).contains(&freq) {
        return String::new();
    }
    let n = (12.0 * (freq / 440.0).log2()).round() as i32 + 57;
    format!("{}{}", NOTES[n.rem_euclid(12) as usize], n.div_euclid(12))
}

const SHAPES: [&str; 16] = [
    "\\___", "\\___", "\\___", "\\___", "/___", "/___", "/___", "/___", "\\\\\\\\", "\\___", "\\/\\/", "\\¯¯¯", "////",
    "/¯¯¯", "/\\/\\", "/___",
];

pub fn ui(ui: &mut egui::Ui, d: &DebugSnapshot) {
    if d.ay.is_none() {
        ui.label("This machine has no AY (enable \"AY on 16K/48K\" in Machine > Hardware).");
        return;
    }
    // The AY runs at half the CPU clock (1.7734 MHz on the 128K).
    let clock = d.model.cpu_hz() / 2.0;
    for (name, regs) in [("AY", d.ay), ("AY 2 (TurboSound)", d.ay2)] {
        let Some(r) = regs else { continue };
        ui.label(RichText::new(name).strong());
        egui::Grid::new(name).striped(true).show(ui, |ui| {
            for h in ["", "period", "Hz", "note", "volume", "tone", "noise"] {
                ui.label(RichText::new(h).small().color(Color32::GRAY));
            }
            ui.end_row();
            for ch in 0..3 {
                let period = (r[ch * 2] as u32 | (r[ch * 2 + 1] as u32 & 0x0F) << 8).max(1);
                let freq = clock / (16.0 * period as f64);
                let vol = r[8 + ch];
                let tone = r[7] & (1 << ch) == 0;
                let noise = r[7] & (8 << ch) == 0;
                ui.label(RichText::new(["A", "B", "C"][ch]).strong());
                ui.label(RichText::new(format!("{period}")).monospace());
                ui.label(RichText::new(format!("{freq:.1}")).monospace());
                ui.label(RichText::new(if tone { note(freq) } else { String::new() }).monospace());
                let level = if vol & 0x10 != 0 { 1.0 } else { (vol & 0x0F) as f32 / 15.0 };
                let (rect, _) = ui.allocate_exact_size(egui::vec2(90.0, 10.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 2.0, Color32::from_gray(40));
                let color =
                    if vol & 0x10 != 0 { Color32::from_rgb(160, 120, 255) } else { Color32::from_rgb(90, 200, 120) };
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(rect.min, egui::vec2(90.0 * level, rect.height())),
                    2.0,
                    color,
                );
                ui.label(if tone { "on" } else { "–" });
                ui.label(if noise { "on" } else { "–" });
                ui.end_row();
            }
        });
        let noise = (r[6] & 0x1F).max(1) as f64;
        let env = (r[11] as u32 | (r[12] as u32) << 8).max(1) as f64;
        ui.label(
            RichText::new(format!(
                "noise period {} ({:.0} Hz) · envelope period {} ({:.2} Hz) shape {} {}",
                r[6] & 0x1F,
                clock / (16.0 * noise),
                env as u32,
                clock / (256.0 * env),
                r[13] & 0x0F,
                SHAPES[(r[13] & 0x0F) as usize]
            ))
            .small(),
        );
        let regs: String = r.iter().map(|b| format!("{b:02X} ")).collect();
        ui.label(RichText::new(format!("R0-R15: {regs}")).monospace().small().color(Color32::GRAY));
        ui.add_space(6.0);
    }
}
