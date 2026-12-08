//! Machine > Hardware (UX.md §10.3, §11 U1-14): the add-ons grouped as
//! Sound · Video · Input · Disks and printer · Board. Each option says what
//! it is for, with a "when you'd want it" tooltip (the port and other
//! detail for experts after it). Options that don't apply to the machine
//! are disabled with the reason; dependencies and shared ports are stated.
//! What Ferrite set for the game shows its source and an undo
//! (`scope.rs`); what detection found but left off gets a Turn on button.
//!
//! The mouse is chosen in the Input menu (Off / Kempston mouse /
//! Joystick): here only the light gun, which takes the mouse.

use egui::{Color32, RichText};

use super::{Action, TabId, disks, keys, periph};
use crate::config::Config;
use crate::emu::Status;
use crate::scope::{GameScope, Setting};

/// Why an option can't be used on this machine, if so.
pub fn not_here(s: Setting, model: zx::Model, cfg: &Config) -> Option<&'static str> {
    let amstrad = matches!(model, zx::Model::SpectrumPlus2A | zx::Model::SpectrumPlus3);
    match s {
        Setting::AyOn48k if !model.is_48k_class() => Some("Built into this machine"),
        Setting::AyOn48k if cfg.machine.turbosound => Some("TurboSound brings it"),
        Setting::Issue2 if amstrad => Some("Not on the +2A/+3: they don't read the keyboard that way"),
        Setting::LateTimings if amstrad => Some("Not on the +2A/+3: their gate array has one timing"),
        Setting::LateTimings if model == zx::Model::Pentagon128 => Some("Not on the Pentagon: it has no contention"),
        _ => None,
    }
}

/// An option's words: the label, the purpose ("when you'd want it") and
/// the detail.
pub fn words(s: Setting) -> (&'static str, &'static str, &'static str) {
    match s {
        Setting::AyOn48k => (
            "AY sound chip (128K sound on the 48K)",
            "Music and effects for 48K games written for an AY add-on (Melodik, Fuller Box, ZX-AY). \
             Games that don't use it sound the same.",
            "The 128K's AY on ports $FFFD and $BFFD.",
        ),
        Setting::TurboSound => (
            "TurboSound (two AYs, six voices)",
            "Music written for two AY chips: some demos and new games (the Kit's six-voice player). \
             On the 16K/48K it brings both AYs.",
            "Write $FF or $FE to port $FFFD to pick the chip.",
        ),
        Setting::Specdrum => (
            "SpecDrum (drum samples)",
            "The Cheetah SpecDrum's drum-kit software, and games that play samples through it.",
            "An 8-bit DAC on port $DF (writes).",
        ),
        Setting::Covox => (
            "Covox (sample playback)",
            "Digitised speech and music in Pentagon software.",
            "An 8-bit DAC on port $FB (writes); the ZX Printer uses the same port.",
        ),
        Setting::Ulaplus => (
            "ULAplus (64 colours)",
            "A palette of 64 colours for games and demos made for it. Other games look the same.",
            "Ports $BF3B and $FF3B.",
        ),
        Setting::Issue2 => (
            "Issue 2 keyboard (early 48K boards)",
            "A few early games read the keyboard the way only the first 16K/48K boards answer: \
             turn it on if one ignores the keys or acts as if a key is held.",
            "Bits 3 and 4 of port $FE read back on EAR (issue 3 boards: bit 4 only).",
        ),
        Setting::LateTimings => (
            "Late ULA timings",
            "Some 48K and 128K boards' ULA runs one T-state late. Only border and multicolour effects \
             notice: turn it on if a demo's picture tears where it shouldn't.",
            "Contention and the picture one T-state later.",
        ),
        _ => (s.label(), "", ""),
    }
}

/// The add-on detection knows by this setting.
pub fn peripheral(s: Setting) -> Option<zx::Peripheral> {
    Some(match s {
        Setting::AyOn48k => zx::Peripheral::AyOn48k,
        Setting::TurboSound => zx::Peripheral::TurboSound,
        Setting::Specdrum => zx::Peripheral::Specdrum,
        Setting::Covox => zx::Peripheral::Covox,
        Setting::Ulaplus => zx::Peripheral::Ulaplus,
        Setting::Issue2 => zx::Peripheral::Issue2,
        Setting::KempstonMouse => zx::Peripheral::KempstonMouse,
        _ => return None,
    })
}

/// What detection says about `s` for the game, when it is off: "uses it"
/// (with the confidence) or a note, and the evidence.
pub fn found(s: Setting, a: Option<&zx::Assessment>) -> Option<(String, String)> {
    let p = peripheral(s)?;
    let o = a?.options.iter().find(|o| o.option == p)?;
    if o.evidence.is_empty() {
        return None;
    }
    let head = if o.confidence > 0.0 {
        format!("The game uses it ({} % sure)", (o.confidence * 100.0).floor())
    } else {
        "The game may use it".to_string()
    };
    Some((head, o.why()))
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(2.0);
    ui.label(RichText::new(text).strong().small());
}

/// One option: the checkbox (disabled with the reason when it doesn't
/// apply), the tooltip, where its value came from (with an undo) and what
/// detection found.
fn option(
    ui: &mut egui::Ui,
    cfg: &mut Config,
    s: Setting,
    st: &Status,
    scope: &GameScope,
    a: Option<&zx::Assessment>,
    actions: &mut Vec<Action>,
) {
    let (label, purpose, detail) = words(s);
    let tip = if detail.is_empty() { purpose.to_string() } else { format!("{purpose}\n\n{detail}") };
    let reason = not_here(s, st.model, cfg);
    let mut on = matches!(s.get(cfg), crate::scope::Value::Bool(true));
    // Wrapped: the Hardware tab may sit in a narrow dock.
    ui.horizontal_wrapped(|ui| {
        match reason {
            Some(why) => {
                // Shown as the machine has it.
                let mut shown = s == Setting::AyOn48k;
                ui.add_enabled(false, egui::Checkbox::new(&mut shown, label))
                    .on_disabled_hover_text(format!("{why}.\n\n{tip}"));
                ui.label(RichText::new(why).small().weak());
            }
            None => {
                if ui.checkbox(&mut on, label).on_hover_text(&tip).changed() {
                    s.set(cfg, &crate::scope::Value::Bool(on));
                }
                if let Some(src) = scope.source_of(s) {
                    ui.label(RichText::new(format!("{} for this game", src.icon())).small())
                        .on_hover_text(format!("Set for this game only: {}", src.text()));
                    if ui.small_button("Undo").on_hover_text("Back to your setting").clicked() {
                        actions.push(Action::ScopeUndo(s));
                    }
                }
            }
        }
    });
    if reason.is_some() {
        return;
    }
    // Dependencies and shared ports.
    let warn = Color32::from_rgb(255, 190, 90);
    if s == Setting::Covox && on && st.printer.is_some() {
        ui.label(RichText::new("   ⚠ Silent while the ZX Printer is attached (same port)").small().color(warn));
    }
    if !on && let Some((head, why)) = found(s, a) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("   ✨ {head}")).small().color(Color32::from_rgb(150, 210, 255)))
                .on_hover_text(&why);
            if let Some(p) = peripheral(s)
                && ui.small_button("Turn on").on_hover_text(format!("For this game: {why}")).clicked()
            {
                actions.push(Action::TurnOnOption(p));
            }
        });
    }
}

/// The Hardware submenu: quick toggles, then the Hardware tab.
pub fn menu(
    ui: &mut egui::Ui,
    cfg: &mut Config,
    st: &Status,
    scope: &GameScope,
    a: Option<&zx::Assessment>,
    actions: &mut Vec<Action>,
) {
    ui.set_min_width(330.0);
    if !scope.changes.is_empty()
        && ui
            .button(format!("✨ Set for this game: {}", scope.changes.len()))
            .on_hover_text("What Ferrite set for this game, why, and undo: the Hardware tab (also: the machine in the status bar)")
            .clicked()
    {
        actions.push(Action::ShowTab(TabId::Hardware));
        ui.close();
    }
    sections(ui, cfg, st, scope, a, actions);
    ui.separator();
    if ui
        .button("Hardware settings")
        .on_hover_text("The Hardware tab: all of this with the reasons, the CPU speed, the machine for a tape, and whether the settings are this game's or your defaults")
        .clicked()
    {
        actions.push(Action::ShowTab(TabId::Hardware));
        ui.close();
    }
}

/// Sound, Video, Input, Disks and printer, Board: the menu's and the
/// Hardware tab's sections.
pub fn sections(
    ui: &mut egui::Ui,
    cfg: &mut Config,
    st: &Status,
    scope: &GameScope,
    a: Option<&zx::Assessment>,
    actions: &mut Vec<Action>,
) {
    heading(ui, "Sound");
    for s in [Setting::AyOn48k, Setting::TurboSound, Setting::Specdrum, Setting::Covox] {
        option(ui, cfg, s, st, scope, a, actions);
    }
    ui.separator();
    heading(ui, "Video");
    option(ui, cfg, Setting::Ulaplus, st, scope, a, actions);
    ui.separator();
    heading(ui, "Input");
    let gun_name = st.light_gun.map_or("none", |k| k.name());
    ui.menu_button(format!("Light gun: {gun_name}"), |ui| {
        let mut gun = st.light_gun;
        let before = gun;
        ui.radio_value(&mut gun, None, "None");
        for k in zx::peripherals::LightGunKind::ALL {
            ui.radio_value(&mut gun, Some(k), k.name());
        }
        if gun != before {
            actions.push(Action::Periph(periph::PeriphAction::LightGun(gun)));
        }
        ui.label(RichText::new("For shooting games made for a gun: the mouse aims, the left button pulls the trigger.").weak());
    })
    .response
    .on_hover_text("For shooting games made for a light gun (the Magnum, the Defender…)");
    if st.light_gun.is_some() && (cfg.input.kempston_mouse || cfg.input.mouse_joystick) {
        let what = if cfg.input.kempston_mouse { "Kempston mouse" } else { "mouse joystick" };
        ui.label(
            RichText::new(format!("   ⚠ The gun takes the mouse: the {what} waits while it is attached"))
                .small()
                .color(Color32::from_rgb(255, 190, 90)),
        );
    }
    let mouse = if cfg.input.kempston_mouse {
        "Kempston mouse"
    } else if cfg.input.mouse_joystick {
        "joystick"
    } else {
        "off"
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("Mouse: {mouse}, joysticks: Input menu")).weak());
        if let Some(src) = scope.source_of(Setting::KempstonMouse) {
            ui.label(RichText::new(format!("{} for this game", src.icon())).small()).on_hover_text(src.text());
        }
    });
    if !cfg.input.kempston_mouse
        && let Some((head, why)) = found(Setting::KempstonMouse, a)
    {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("   ✨ Kempston mouse: {head}")).small().color(Color32::from_rgb(150, 210, 255)))
                .on_hover_text(&why);
            if ui.small_button("Turn on").clicked() {
                actions.push(Action::TurnOnOption(zx::Peripheral::KempstonMouse));
            }
        });
    }
    ui.separator();
    heading(ui, "Disks and printer");
    let tabs = [
        (st.divmmc.is_some(), "DivMMC (SD card)", "Games and tools on an SD card image (esxDOS)", TabId::Divmmc),
        (st.beta.is_some(), "Beta 128 (TR-DOS disks)", "TR-DOS disk games (.trd, .scl), as on Pentagons", TabId::Beta),
        (st.if1.is_some(), "Interface 1 (Microdrives)", "Microdrive cartridges (.mdr) and the RS-232 port", TabId::If1),
        (st.printer.is_some(), "ZX Printer", "Programs that print (LPRINT, COPY): the paper is a picture", TabId::Printer),
    ];
    for (attached, name, tip, tab) in tabs {
        // They open tabs: no "…" (F22).
        let text = if attached { format!("{name}: attached") } else { name.to_string() };
        if ui.button(text).on_hover_text(tip).clicked() {
            actions.push(Action::ShowTab(tab));
            ui.close();
        }
    }
    let disks = [st.divmmc.is_some(), st.beta.is_some(), st.if1.is_some()].iter().filter(|x| **x).count();
    if disks > 1 {
        ui.label(RichText::new("   Several disk interfaces: each pages its own ROM in").small().weak());
    }
    if st.printer.is_some() && cfg.machine.covox {
        ui.label(RichText::new("   The printer silences the Covox (same port)").small().weak());
    }
    if (st.divmmc.is_some() || st.beta.is_some())
        && super::item(ui, "NMI / magic button", &keys::hint(keys::Command::Nmi))
    {
        actions.push(Action::Disk(disks::DiskAction::Nmi));
    }
    ui.separator();
    heading(ui, "Board");
    option(ui, cfg, Setting::Issue2, st, scope, a, actions);
    option(ui, cfg, Setting::LateTimings, st, scope, a, actions);
    ui.horizontal(|ui| {
        if st.has_custom_rom {
            ui.label("ROM: custom");
            if ui.button("Remove custom ROM").on_hover_text("Back to the machine's own ROM").clicked() {
                actions.push(Action::RemoveCustomRom);
                ui.close();
            }
        } else {
            ui.label("ROM: built in");
            if ui
                .button("Load custom ROM…")
                .on_hover_text("A modified or replacement ROM for this machine (a .rom file the size of its own)")
                .clicked()
            {
                actions.push(Action::LoadCustomRom);
                ui.close();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::UiMode;
    use crate::script::Harness;

    #[test]
    fn options_that_do_not_apply_say_why() {
        let mut cfg = Config::default();
        assert_eq!(not_here(Setting::AyOn48k, zx::Model::Spectrum128k, &cfg), Some("Built into this machine"));
        assert_eq!(not_here(Setting::AyOn48k, zx::Model::Spectrum48k, &cfg), None);
        cfg.machine.turbosound = true;
        assert_eq!(not_here(Setting::AyOn48k, zx::Model::Spectrum48k, &cfg), Some("TurboSound brings it"));
        assert!(not_here(Setting::Issue2, zx::Model::SpectrumPlus3, &cfg).is_some());
        assert!(not_here(Setting::LateTimings, zx::Model::SpectrumPlus2A, &cfg).is_some());
        assert!(not_here(Setting::LateTimings, zx::Model::Pentagon128, &cfg).is_some());
        assert!(not_here(Setting::LateTimings, zx::Model::Spectrum128k, &cfg).is_none());
        for s in Setting::ALL {
            let (label, purpose, _) = words(s);
            assert!(!label.contains("port") && !label.contains('$'), "purpose first: {label}");
            if peripheral(s).is_some() && s != Setting::KempstonMouse {
                assert!(!purpose.is_empty(), "{s:?} says when you'd want it");
            }
        }
    }

    /// The menu: grouped, explained, with what Ferrite set for the game
    /// (and an undo) and a Turn on button for what detection left off.
    #[test]
    fn hardware_menu_shows_sources_and_offers() {
        let mut h = Harness::new(UiMode::Studio);
        h.ui.demo_game_scope(&mut h.cfg, false);
        let failures = h.run(
            "wait 5\nclick \"Machine\"\nwait 3\nhover \"Hardware\"\nwait 10\n\
             expect text \"Sound\"\nexpect text \"Disks and printer\"\nexpect text \"Board\"\n\
             expect text \"TurboSound (two AYs, six voices)\"\nexpect text \"TurboSound brings it\"\n\
             expect text \"✨ for this game\"\nexpect text \"📚 for this game\"\n\
             expect text \"✨ The game may use it\"\nexpect text \"Load custom ROM…\"\n\
             expect text \"Mouse: Kempston mouse, joysticks: Input menu\"\nclick \"Turn on\"\nwait 2\nexpect action TurnOnOption(Ulaplus)",
            600,
        );
        assert!(failures.is_empty(), "{failures:?}");
    }

    /// The status bar's machine chip: ✨ when something is set for the
    /// game; a click opens the Hardware tab (U1-16), which lists each with
    /// the source and an undo, says whose settings these are, and has the
    /// sections, the CPU speed and the machine for a tape.
    #[test]
    fn machine_chip_opens_the_hardware_tab() {
        let mut h = Harness::new(UiMode::Studio);
        h.size = (1600.0, 2000.0);
        h.ui.demo_game_scope(&mut h.cfg, false);
        let failures = h.run(
            "wait 5\nclick \"✨ 48K + TurboSound + mouse\"\nwait 5\n\
             expect text \"Set for this game only (your settings are kept):\"\n\
             expect text \"detected: the game wrote the second AY's volume in 212 frames of a test run\"\n\
             expect text \"the library's record (ZXDB)\"\nexpect text \"Detection found, left off:\"\n\
             expect text \"Settings for:\"\nexpect text \"📌 this game\"\nexpect text \"Now: 48K + TurboSound + mouse\"\n\
             expect text \"CPU speed:\"\nexpect text \"When a tape needs another machine\"\n\
             click \"Undo\"\nwait 2\nexpect action ScopeUndo\n\
             click \"Reset to my defaults\"\nwait 2\nexpect action ScopeReset\n\
             click \"📌 this game\"\nwait 2",
            600,
        );
        assert!(h.cfg.ui.layout.visible(crate::config::TabId::Hardware));
        assert!(h.ui.scope.remember, "Settings for: this game");
        assert!(failures.is_empty(), "{failures:?}");
    }
}
