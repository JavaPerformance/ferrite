//! The start screen: shown over the picture when Ferrite starts with
//! nothing to load. Three ways in, *Play* (a file, the game library, recent
//! files, the built-in demo), *Make* (a game from a template, a new or
//! recent game project, the AI designer, the graphics and music studios)
//! and *Learn* (the lessons, "one line, three ways"), with What's new and
//! the machine in one line (U3). Any key, a click beside the card or
//! loading anything dismisses it; the Spectrum is already running
//! underneath. It is never shown over a game given on the command line.

use egui::{Align2, Color32, Rect, RichText, Sense, pos2, vec2};

use super::Action;
use crate::config::{Config, TabId};

/// What the start screen asks for.
#[derive(Debug, Default, PartialEq)]
pub struct StartOut {
    pub dismiss: bool,
    pub focus: Option<TabId>,
    pub new_project: bool,
    pub demo: bool,
    /// U3: the New project form with this template.
    pub template: Option<crate::project::Template>,
    /// U3: the Learn tab at this lesson.
    pub lesson: Option<&'static str>,
}

/// `hardware`: the machine in one line (the status bar's chip).
pub fn show(ctx: &egui::Context, area: Rect, cfg: &mut Config, hardware: &str, actions: &mut Vec<Action>) -> StartOut {
    let mut out = StartOut::default();
    // Only the start screen's own choices dismiss it: an action another
    // part of the studio queued earlier in the frame must not (it hid the
    // start screen at launch).
    let before = actions.len();
    egui::Area::new(egui::Id::unique("ferrite-start"))
        .fixed_pos(area.min)
        .order(egui::Order::Middle)
        .movable(false)
        .show(ctx, |ui| {
            let (bg, resp) = ui.allocate_exact_size(area.size(), Sense::click());
            ui.painter().rect_filled(bg, 0.0, Color32::from_black_alpha(175));
            let wide = area.width() >= 640.0;
            let w = if wide { (area.width() - 64.0).min(780.0) } else { (area.width() - 24.0).max(200.0) };
            let card = Rect::from_center_size(bg.center(), vec2(w, 10.0));
            let mut card_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(Rect::from_min_size(pos2(card.min.x, area.min.y), vec2(w, area.height()))),
            );
            // Measure first (sizing pass): centre the card vertically.
            let h = ctx.data(|d| d.get_temp::<f32>(egui::Id::unique("ferrite-start-h"))).unwrap_or(420.0);
            let top = (area.center().y - h / 2.0).max(area.min.y + 12.0);
            card_ui.add_space(top - area.min.y);
            let r = egui::Frame::popup(ui.style()).corner_radius(10.0).inner_margin(egui::Margin::same(22)).show(
                &mut card_ui,
                |ui| {
                    ui.set_width(w - 44.0);
                    contents(ui, cfg, actions, &mut out, wide);
                    footer(ui, cfg, &mut out, hardware);
                },
            );
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("ferrite-start-h"), r.response.rect.height()));
            if resp.clicked() && !r.response.rect.contains(resp.interact_pointer_pos().unwrap_or_default()) {
                out.dismiss = true;
            }
        });
    if actions.len() > before || out.focus.is_some() || out.new_project || out.demo || out.template.is_some() || out.lesson.is_some() {
        out.dismiss = true;
    }
    out
}

fn contents(ui: &mut egui::Ui, cfg: &Config, actions: &mut Vec<Action>, out: &mut StartOut, wide: bool) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Ferrite").size(30.0).strong().color(ui.visuals().strong_text_color()));
        ui.add_space(8.0);
        ui.label(RichText::new("ZX Spectrum emulator and game studio").size(15.0).weak());
    });
    rainbow(ui);
    ui.add_space(14.0);
    let play = |ui: &mut egui::Ui, out: &mut StartOut, actions: &mut Vec<Action>| {
        heading(ui, "▶  Play", "games, tapes, snapshots, disks");
        if big(ui, "📂  Open a file…", "Tapes, snapshots, disks (or drop them here)").clicked() {
            actions.push(Action::Open);
        }
        #[cfg(feature = "library")]
        if big(ui, "📚  Game library", "Search ZXDB and play (Ctrl+L)").clicked() {
            out.focus = Some(TabId::Library);
        }
        if big(ui, "✨  Play Glimmerwood", "The built-in demo game (128K, AY music)").clicked() {
            out.demo = true;
        }
        recent(ui, "Recent files", &cfg.ui.recent_files, |p| Action::OpenRecent(p.clone()), actions, false);
        learn(ui, cfg, out);
    };
    let make = |ui: &mut egui::Ui, out: &mut StartOut, actions: &mut Vec<Action>| {
        heading(ui, "🔨  Make", "your own Spectrum game");
        // U3: one template per working style, in the language chosen there.
        for t in crate::templates::all().iter().filter(|t| t.available()) {
            let lang = t.langs.iter().copied().find(|l| *l == crate::templates::Lang::C).or(t.langs.first().copied());
            if let Some(lang) = lang {
                let langs: Vec<&str> = t.langs.iter().map(|l| l.label()).collect();
                if big(ui, &format!("✚  {}", t.title), &langs.join(" · ")).on_hover_text(&t.summary).clicked() {
                    out.template = Some(crate::project::Template::Gallery(crate::templates::Pick { id: t.id, lang }));
                }
            }
        }
        if big(ui, "✚  New project…", "Choose a template and a language in ~/ferrite-games").clicked() {
            out.new_project = true;
        }
        if big(ui, "📁  Open project…", "A ferrite-game.toml or its folder").clicked() {
            actions.push(Action::ProjectOpen);
        }
        #[cfg(feature = "ai")]
        if big(ui, "✨  AI designer", "Build a game with Claude or Codex using your API key or CLI login").clicked() {
            out.focus = Some(TabId::Designer);
        }
        ui.horizontal(|ui| {
            if ui.button("🎨 Graphics studio").clicked() {
                out.focus = Some(TabId::Studio);
            }
            if ui.button("🎵 Music studio").clicked() {
                out.focus = Some(TabId::Music);
            }
        });
        recent(ui, "Recent projects", &cfg.ui.recent_projects, |p| Action::ProjectOpenPath(p.clone()), actions, true);
    };
    if wide {
        ui.columns(2, |c| {
            play(&mut c[0], out, actions);
            make(&mut c[1], out, actions);
        });
    } else {
        play(ui, out, actions);
        ui.add_space(12.0);
        make(ui, out, actions);
    }
    ui.add_space(14.0);
    ui.separator();
    ui.label(
        RichText::new(
            "Any key starts the Spectrum  ·  F1 play / studio mode  ·  Shift+F1 the Controls tab: how to play  ·  \
             hold F8 to rewind  ·  F11 fullscreen",
        )
        .small()
        .weak(),
    );
}

/// U3: the lessons and "one line, three ways".
fn learn(ui: &mut egui::Ui, cfg: &Config, out: &mut StartOut) {
    ui.add_space(14.0);
    heading(ui, "🎓  Learn", "lessons inside the studio: from a first PRINT to a release");
    let all = crate::lessons::all();
    let done = all.iter().filter(|l| cfg.ui.lessons_done.iter().any(|d| d == l.id)).count();
    {
        if let Some(next) = super::learn::LearnUi::next_lesson(cfg) {
            let (title, sub) = if done == 0 {
                (format!("▶  Lesson 1: {}", next.title), format!("{} lessons, a few minutes each", all.len()))
            } else {
                (format!("▶  Lesson {}: {}", next.number(), next.title), format!("{done} of {} done", all.len()))
            };
            if big(ui, &title, &sub).clicked() {
                out.lesson = Some(next.id);
            }
        }
        if big(ui, "⚖  One line, three ways", "A line of BASIC: the ROM, zxbc and zxc side by side").clicked() {
            out.focus = Some(TabId::ThreeWays);
        }
    }
}

/// U3: What's new, the machine, and whether the page comes at start.
fn footer(ui: &mut egui::Ui, cfg: &mut Config, out: &mut StartOut, hardware: &str) {
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        // What's new: the first item of the help's page.
        let first = super::help::WHATS_NEW
            .lines()
            .find(|l| l.starts_with("- "))
            .map(|l| l.trim_start_matches("- ").replace("**", ""))
            .unwrap_or_default();
        let first: String = first.split(':').next().unwrap_or("").chars().take(60).collect();
        if ui.link(RichText::new(format!("✨ What's new: {first}…")).small()).clicked() {
            out.focus = Some(TabId::About);
        }
        ui.label(RichText::new("·").small().weak());
        if ui.link(RichText::new(format!("🔧 {hardware}")).small()).on_hover_text("The machine and its add-ons (Hardware)").clicked() {
            out.focus = Some(TabId::Hardware);
        }
        ui.label(RichText::new("·").small().weak());
        ui.checkbox(&mut cfg.ui.start_page, RichText::new("Show at start").small());
    });
}

fn heading(ui: &mut egui::Ui, title: &str, sub: &str) {
    ui.label(RichText::new(title).size(19.0).strong().color(ui.visuals().strong_text_color()));
    ui.label(RichText::new(sub).small().weak());
    ui.add_space(6.0);
}

/// A wide button with a second line.
fn big(ui: &mut egui::Ui, title: &str, sub: &str) -> egui::Response {
    let w = ui.available_width().min(330.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::click());
    let v = ui.visuals();
    let fill = if resp.hovered() { v.widgets.hovered.weak_bg_fill } else { v.widgets.inactive.weak_bg_fill };
    ui.painter().rect_filled(rect, 6.0, fill);
    if resp.hovered() {
        ui.painter().rect_stroke(rect, 6.0, egui::Stroke::new(1.0, v.selection.bg_fill), egui::StrokeKind::Inside);
    }
    ui.painter().text(
        rect.left_top() + vec2(12.0, 7.0),
        Align2::LEFT_TOP,
        title,
        egui::FontId::proportional(15.0),
        v.strong_text_color(),
    );
    ui.painter().text(
        rect.left_bottom() + vec2(12.0 + 22.0, -6.0),
        Align2::LEFT_BOTTOM,
        sub,
        egui::FontId::proportional(11.5),
        v.weak_text_color(),
    );
    ui.add_space(4.0);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn recent(
    ui: &mut egui::Ui,
    title: &str,
    list: &[std::path::PathBuf],
    action: impl Fn(&std::path::PathBuf) -> Action,
    actions: &mut Vec<Action>,
    folders: bool,
) {
    if list.is_empty() {
        return;
    }
    ui.add_space(8.0);
    ui.label(RichText::new(title).strong());
    for p in list.iter().take(5) {
        let shown = if folders { p.parent().unwrap_or(p) } else { p };
        let name = shown.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if ui.link(name).on_hover_text(p.display().to_string()).clicked() {
            actions.push(action(p));
        }
    }
}

/// The Spectrum's rainbow under the title.
fn rainbow(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(120.0, 4.0), Sense::hover());
    let colours = [
        Color32::from_rgb(0xD7, 0x00, 0x00),
        Color32::from_rgb(0xD7, 0xD7, 0x00),
        Color32::from_rgb(0x00, 0xD7, 0x00),
        Color32::from_rgb(0x00, 0xD7, 0xD7),
    ];
    for (i, c) in colours.iter().enumerate() {
        let w = rect.width() / 4.0;
        ui.painter().rect_filled(
            Rect::from_min_size(pos2(rect.min.x + i as f32 * w, rect.min.y), vec2(w, rect.height())),
            0.0,
            *c,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An action another part of the studio queued earlier in the frame
    /// leaves the start screen up (it used to hide it at launch).
    #[test]
    fn other_actions_do_not_dismiss_it() {
        let ctx = egui::Context::default();
        let mut cfg = Config::default();
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0));
        let mut actions = vec![Action::ProjectOpen];
        let mut dismissed = Vec::new();
        for t in 0..3 {
            let raw = egui::RawInput { screen_rect: Some(area), time: Some(t as f64 * 0.02), ..Default::default() };
            let mut out = ctx.run_ui(raw, |root| {
                dismissed.push(show(root.ctx(), area, &mut cfg, "48K", &mut actions).dismiss);
            });
            out.textures_delta.clear();
        }
        assert_eq!(dismissed, [false, false, false]);
        assert_eq!(actions.len(), 1, "the start screen added nothing of its own");
    }
}
