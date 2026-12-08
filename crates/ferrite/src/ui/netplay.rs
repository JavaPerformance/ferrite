//! Netplay tab: host or join a two-player rollback session.

use egui::{Color32, RichText};

use super::Action;
use crate::config::{Config, Joystick};
use crate::emu::Status;

#[derive(Clone, Debug, PartialEq)]
pub enum NetAction {
    Host,
    Join,
    Leave,
    Suspend,
    Resync,
    Delay(u8),
}

pub fn ui(ui: &mut egui::Ui, cfg: &mut Config, st: &Status, actions: &mut Vec<Action>) {
    let n = &mut cfg.netplay;
    if let Some(net) = &st.net {
        let color =
            if net.phase == "connected" { Color32::from_rgb(120, 220, 120) } else { Color32::from_rgb(255, 210, 90) };
        ui.label(
            RichText::new(format!("{}: {}", if net.host { "Hosting" } else { "Guest" }, net.phase))
                .color(color)
                .strong(),
        );
        if let Some(l) = &net.local {
            ui.label(RichText::new(format!("local {l}")).weak());
        }
        if let Some(p) = &net.peer {
            ui.label(format!("other player: {p}"));
        }
        let s = &net.stats;
        ui.label(
            RichText::new(format!(
                "ping {} · frame {} · rollbacks {} ({} frames, deepest {}) · waits {} · checks {} · desyncs {}",
                s.ping_ms.map_or("–".into(), |p| format!("{p:.0} ms")),
                s.frame,
                s.rollbacks,
                s.rollback_frames,
                s.max_rollback,
                s.stalls_waiting + s.stalls_time_sync,
                s.checks,
                s.desyncs
            ))
            .monospace()
            .size(11.5),
        );
        ui.horizontal(|ui| {
            ui.label("Input delay");
            let mut d = n.input_delay;
            if ui.add(egui::Slider::new(&mut d, 0..=8).suffix(" frames")).changed() {
                n.input_delay = d;
                actions.push(Action::Net(NetAction::Delay(d)));
            }
        });
        ui.horizontal(|ui| {
            if net.host {
                if ui.button("Suspend").on_hover_text("Play alone (load a tape); the other side waits").clicked() {
                    actions.push(Action::Net(NetAction::Suspend));
                }
                if ui.button("Resync").on_hover_text("Send this machine to the other side and continue").clicked() {
                    actions.push(Action::Net(NetAction::Resync));
                }
            } else if ui.button("Request resync").clicked() {
                actions.push(Action::Net(NetAction::Resync));
            }
            if ui.button("Leave").clicked() {
                actions.push(Action::Net(NetAction::Leave));
            }
        });
        ui.label(
            RichText::new("During netplay: no rewind, run-ahead, fast-forward or breakpoints; only the host loads games (snapshots resync at once; a tape suspends play until Resync).")
                .small()
                .weak(),
        );
        return;
    }
    ui.label("Two players on two computers play the same Spectrum over the internet or a LAN (UDP). Each side has instant controls; the emulator rolls back when the other player's input arrives late.");
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Input delay");
        ui.add(egui::Slider::new(&mut n.input_delay, 0..=8).suffix(" frames"));
    });
    ui.horizontal(|ui| {
        ui.label("Rollback window");
        ui.add(egui::Slider::new(&mut n.max_rollback, 0..=30).suffix(" frames"));
    });
    ui.label(
        RichText::new("Delay 2 suits up to ~100 ms ping; use 3-4 and a larger window for long distances.")
            .small()
            .weak(),
    );
    ui.separator();
    ui.label(RichText::new("Host").strong());
    ui.horizontal(|ui| {
        ui.label("UDP port");
        ui.add(egui::DragValue::new(&mut n.port).range(1024..=65535));
    });
    joystick_combo(ui, "Player 1 joystick", &mut n.p1_joystick, "p1");
    joystick_combo(ui, "Player 2 joystick", &mut n.p2_joystick, "p2");
    if ui.button("Host a game").clicked() {
        actions.push(Action::Net(NetAction::Host));
    }
    ui.label(
        RichText::new("Forward the UDP port on your router if the other player is outside your network.")
            .small()
            .weak(),
    );
    ui.separator();
    ui.label(RichText::new("Join").strong());
    ui.horizontal(|ui| {
        ui.label("Host address");
        ui.add(egui::TextEdit::singleline(&mut n.address).hint_text("192.168.1.10:7777").desired_width(180.0));
        if ui.add_enabled(!n.address.trim().is_empty(), egui::Button::new("Join")).clicked() {
            actions.push(Action::Net(NetAction::Join));
        }
    });
}

fn joystick_combo(ui: &mut egui::Ui, label: &str, j: &mut Joystick, id: &str) {
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(id).selected_text(j.label()).show_ui(ui, |ui| {
            for k in Joystick::ALL {
                ui.selectable_value(j, k, k.label());
            }
        });
    });
}
