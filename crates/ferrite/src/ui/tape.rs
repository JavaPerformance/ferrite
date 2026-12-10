//! Tape browser tab.

use egui::RichText;

use super::Action;
use crate::config::{Config, SwitchMachine, Tape128};
use crate::emu::{Status, TapeCmd};

pub fn options(ui: &mut egui::Ui, cfg: &mut Config) {
    ui.checkbox(&mut cfg.tape.fast_load, "Fast load (instant ROM loading)");
    ui.checkbox(&mut cfg.tape.auto_play, "Auto play / stop");
    ui.checkbox(&mut cfg.tape.accelerate, "Accelerate custom loaders");
    ui.checkbox(&mut cfg.tape.auto_fast_forward, "Fast-forward while loading");
    ui.checkbox(&mut cfg.tape.sound, "Tape sound");
    ui.separator();
    ui.label("Tapes on 128K models:").on_hover_text(TAPE_128_HELP);
    for t in Tape128::ALL {
        ui.radio_value(&mut cfg.tape.on_128k, t, t.label()).on_hover_text(TAPE_128_HELP);
    }
    ui.separator();
    ui.label(RichText::new("The machine for a tape: Machine > Hardware > Hardware settings").small().weak());
}

/// When a tape opened on a 16K/48K is better on another machine (the
/// Hardware tab, §10.3 rule 8): switch, ask or never; the scores under
/// Advanced.
pub fn machine_choice(ui: &mut egui::Ui, cfg: &mut Config) {
    ui.label("For a tape opened on a 16K/48K:").on_hover_text(SWITCH_HELP);
    for m in SwitchMachine::ALL {
        ui.radio_value(&mut cfg.tape.switch_machine, m, m.label()).on_hover_text(SWITCH_HELP);
    }
    let t = &mut cfg.tape;
    egui::CollapsingHeader::new("Advanced").id_salt("machine-choice-advanced").show(ui, |ui| {
        ui.add_enabled(t.switch_machine == SwitchMachine::Auto, egui::Slider::new(&mut t.switch_at, 50..=100).text("% sure to switch"))
            .on_hover_text("Switch by itself from this score (the Machine line shows a tape's score)");
        ui.add_enabled(t.switch_machine != SwitchMachine::Never, egui::Slider::new(&mut t.ask_from, 50..=100).text("% sure to ask"))
            .on_hover_text("Ask from this score; below it the tape loads on your machine");
    });
}

const SWITCH_HELP: &str = "Before a tape loads on a 16K or 48K, Ferrite works out the machine it is best on: \
    its TZX hardware info, the game project it belongs to, its file name, a short test run on a 128K and \
    on a 48K (in the background, 0.3 s at most), and its code. The score is calibrated on a TOSEC \
    collection.\n\
    Never while debugging, recording an RZX, in netplay, or with a program running. Never switches \
    away from a 128K. A game that drives the AY but stays on the 48K gets the offer of the AY on the 48K. \
    Machine > Detect machine for this tape shows the score and its evidence.";

const TAPE_128_HELP: &str = "How a tape is loaded on the 128K, +2, +2A, +3 and Pentagon.\n\
    128 BASIC keeps its ROM-switching code at 23296 (0x5B00); many 48K games load over it and crash, \
    on a real 128K too. USR 0 starts 48 BASIC as typing USR 0 in 128 BASIC does: that memory is free, \
    and paging and the AY still work. 48 BASIC locks paging so a stray port write cannot switch memory banks.\n\
    Auto uses 128 BASIC when the tape is made for the 128K: its TZX hardware info says so, its BASIC \
    uses PLAY, SPECTRUM or the RAM disk, its code pages the 128K's memory, or its file name says \
    (128K), (+2A-+3) or (Pentagon 128K). Known Knight Lore game blocks select 48 BASIC. Other tapes use USR 0, also for a (48K-128K) name: it runs on the \
    48K too. A tape that switched the machine to a 128K starts the same way. Machine > Reload in … \
    switches for the tape in the deck.";

pub fn ui(ui: &mut egui::Ui, cfg: &mut Config, st: &Status, actions: &mut Vec<Action>, wav: zx_tape::WavOptions) {
    let tape = st.tape.as_ref();
    ui.horizontal(|ui| {
        let playing = tape.is_some_and(|t| t.playing);
        let has = tape.is_some();
        if ui.add_enabled(has && !playing, egui::Button::new("▶ Play")).clicked() {
            actions.push(Action::Tape(TapeCmd::Play));
        }
        if ui.add_enabled(has && playing, egui::Button::new("■ Stop")).clicked() {
            actions.push(Action::Tape(TapeCmd::Stop));
        }
        if ui.add_enabled(has, egui::Button::new("⏮ Rewind")).clicked() {
            actions.push(Action::Tape(TapeCmd::Rewind));
        }
        if ui.add_enabled(has, egui::Button::new("⏏ Eject")).clicked() {
            actions.push(Action::Tape(TapeCmd::Eject));
        }
        if ui.button("Insert…").clicked() {
            actions.push(Action::Open);
        }
        // U1-11: the tape as audio, here as well as in File > Export.
        if ui
            .add_enabled(has, egui::Button::new("Export WAV…"))
            .on_hover_text("The tape as a sound file to play into a real Spectrum's EAR socket (rate and bits: File > Export)")
            .on_disabled_hover_text("Insert a tape first")
            .clicked()
        {
            actions.push(Action::ExportWav { project: false, options: wav });
        }
    });
    if st.tape_loading {
        ui.label(RichText::new("Loading…").color(egui::Color32::from_rgb(120, 220, 120)));
    }
    ui.separator();
    match tape {
        None => {
            ui.label(
                RichText::new("No tape inserted. Open a TAP, TZX, PZX, CSW or WAV file, or drop it on the window.")
                    .weak(),
            );
        }
        Some(t) => {
            ui.label(format!("{} blocks{}", t.blocks.len(), if t.playing { ", playing" } else { "" }));
            egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
                for (i, b) in t.blocks.iter().enumerate() {
                    let current = i == t.current;
                    let text = format!("{:>3}  {:<10} {}", i + 1, b.kind, b.description);
                    let mut rt = RichText::new(text).monospace();
                    if !b.has_data {
                        rt = rt.weak();
                    }
                    let r = ui.selectable_label(current, rt).on_hover_text("Click to move the tape to this block");
                    if r.clicked() {
                        actions.push(Action::Tape(TapeCmd::Seek(i)));
                    }
                    if current && t.playing {
                        r.scroll_to_me(None);
                    }
                }
            });
        }
    }
    ui.separator();
    options(ui, cfg);
}
