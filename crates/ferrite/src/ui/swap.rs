//! U1.3: swap the screen and the Editor (the user's idea, 2026-12-08).
//!
//! While editing, the **Editor** takes the centre and the **screen** moves
//! to the top of the left dock as a live mini-view, the dock's tabs below
//! it. One key swaps back and forth, **Ctrl+`** (the key left of 1, on any
//! layout), and so do the ⇄ button in a corner of the mini-view (on hover),
//! the ⇄ button in the Editor's tab strip, View > Swap screen and Editor
//! and the command palette.
//!
//! * The swap only changes what the studio draws. The Editor stays in its
//!   dock's tab list: each frame it is lifted out before the docks are
//!   drawn and put back after, so its place, the docks' tab order and
//!   active tabs come back exactly; the left dock's size is kept in
//!   [`Swapped`] (saved with the layout) and put back by the swap back.
//! * Play mode and full screen show the screen in the centre as always;
//!   back in the studio the swap is there again.
//! * Keys: swapped, the Editor gets them and typing never reaches the
//!   Spectrum; a click on the mini-view gives them to the game (an accent
//!   outline around the one that has them); a click in the Editor or Esc
//!   gives them back. "Pause the game while the Editor has the keys" is a
//!   setting (`studio.pause_while_editing`, also in the mini-view's menu).
//! * The debugger's stops (breakpoints, steps) open their source line in
//!   the centred Editor.

use egui::{Align, Id, Layout, Rect, Sense, Stroke, StrokeKind, UiBuilder, vec2};
use serde::{Deserialize, Serialize};

use super::dock::Request;
use super::focus::Owner;
use super::keys::{self, Command};
use super::{Action, Ui, UiInput, theme};
use crate::config::{AUTO_SIZE, Config, LayoutCfg, TabId, UiMode};
use crate::video::DisplaySettings;

/// The swap's icon (buttons, menus).
pub const ICON: &str = "⇄";

/// Said on the mini-view for a moment when the game gets the keys.
const KEYS_NOTE: &str = "⌨ The game has the keys (Esc: the Editor)";
const KEYS_NOTE_SECONDS: f64 = 2.0;

/// What the swap puts back when it swaps back (saved with the layout).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Swapped {
    /// The left dock's size before the swap.
    pub left_size: f32,
    /// This frame shows the screen in the centre anyway (play mode, full
    /// screen): the Editor is in its dock. Not saved.
    #[serde(skip)]
    pub suspended: bool,
}

impl Default for Swapped {
    fn default() -> Self {
        Swapped { left_size: AUTO_SIZE, suspended: false }
    }
}

/// The Editor lifted out of its dock for a frame.
#[derive(Clone, Debug)]
struct Held {
    side: crate::config::DockSide,
    index: usize,
    was_active: bool,
    /// The dock's active tab without the Editor (a click on another tab
    /// this frame changes it, and is kept).
    active_after: Option<TabId>,
    left_expanded: bool,
    picture_folded: bool,
}

/// The swap's state between frames (not saved).
#[derive(Default)]
pub struct SwapUi {
    /// Swap (or swap back) at the next frame.
    want: bool,
    /// Who had the keys before the swap (they get them back after).
    before: Option<Owner>,
    /// The game was paused by "Pause the game while the Editor has the
    /// keys".
    paused: bool,
    /// The debugger's stop last shown in the Editor.
    stop: Option<(String, u32, u16)>,
    held: Option<Held>,
    /// Whether the game had the keys last frame, and when that changed.
    game_keys: Option<bool>,
    keys_moved: f64,
    /// This frame: the picture's band at the top of the left dock and the
    /// Editor's area (the centre), while swapped.
    pub band: Option<Rect>,
    pub editor: Option<Rect>,
}

impl SwapUi {
    /// Ctrl+`, a ⇄ button, the menu: swap at the next frame.
    pub fn request(&mut self) {
        self.want = true;
    }
}

/// The height of the picture (with its border) at the largest scale that
/// fits `width` points, keeping its aspect (whole multiples with integer
/// scaling, once it is at least 1x).
pub fn band_height(width: f32, ppp: f32, ds: &DisplaySettings) -> f32 {
    let [_, _, cw, ch] = ds.crop;
    let px = (width * ppp).max(1.0) as u32;
    let (_, _, _, h) = crate::video::letterbox(px, 1 << 20, cw, ch, ds.pixel_aspect, ds.integer_scaling);
    h as f32 / ppp
}

/// The left dock's width (points) for the picture at `scale` x (one
/// Spectrum pixel to `scale` screen pixels across).
fn width_for(scale: f32, ppp: f32, ds: &DisplaySettings) -> f32 {
    let [_, _, cw, _] = ds.crop;
    (cw as f32 * ds.pixel_aspect * scale / ppp).ceil()
}

impl Ui {
    /// Swapped now (the saved state; it shows in the studio only).
    pub fn swapped(layout: &LayoutCfg) -> bool {
        layout.swap.is_some()
    }

    /// The Editor to the centre: it is opened if it was closed (in its
    /// home dock, where it goes back to), and gets the keys.
    fn swap_in(&mut self, ctx: &egui::Context, layout: &mut LayoutCfg) {
        self.assembler.open = true;
        if layout.side_of(TabId::Assembler).is_none() {
            layout.place(TabId::Assembler, self.dock.home(TabId::Assembler), None);
        }
        layout.swap = Some(Swapped { left_size: layout.left.size, suspended: false });
        layout.mode = UiMode::Studio;
        self.return_to_play = false;
        self.swap.before = Some(self.focus.owner());
        self.focus.set(ctx, Owner::Tool);
        self.assembler.focus_text();
    }

    /// Back: the left dock's size as it was (the Editor never left its
    /// place in the tab list), the keys where they were.
    fn swap_out(&mut self, ctx: &egui::Context, layout: &mut LayoutCfg) {
        if let Some(s) = layout.swap.take()
            && layout.left.size != s.left_size
        {
            layout.left.size = s.left_size;
            // New panel ids: egui forgets the width it remembered.
            self.dock.generation += 1;
        }
        if let Some(owner) = self.swap.before.take() {
            self.focus.set(ctx, owner);
        }
    }

    /// Start of a frame, before the requests reach the docks: the swap
    /// asked for, and the Editor's requests while it is in the centre.
    pub(super) fn swap_requests(&mut self, ctx: &egui::Context, layout: &mut LayoutCfg) {
        if std::mem::take(&mut self.assembler.want_swap) {
            self.swap.want = true;
        }
        if std::mem::take(&mut self.swap.want) {
            if Self::swapped(layout) && layout.mode == UiMode::Studio {
                self.swap_out(ctx, layout);
            } else if Self::swapped(layout) {
                // From play mode: the studio, swapped as it was.
                layout.mode = UiMode::Studio;
            } else {
                self.swap_in(ctx, layout);
            }
        }
        if !Self::swapped(layout) || layout.workspace_tab().is_some() {
            return;
        }
        let mut out = Vec::new();
        for r in std::mem::take(&mut self.requests) {
            match r {
                // In the centre already: no dock unfolds for it.
                Request::Focus(TabId::Assembler) if layout.mode == UiMode::Studio => {}
                Request::Focus(TabId::Assembler) => out.push(Request::Mode(UiMode::Studio)),
                // Closed or toggled from a menu: back first.
                Request::Toggle(TabId::Assembler) | Request::Close(TabId::Assembler) => {
                    self.swap_out(ctx, layout);
                    out.push(r);
                }
                // The default layout has no swap.
                Request::ResetLayout => {
                    self.swap.before = None;
                    out.push(r);
                }
                r => out.push(r),
            }
        }
        self.requests = out;
    }

    /// After the tabs are synced: swapped in the studio (not full screen),
    /// the Editor comes out of its dock for this frame, the left dock is
    /// open and keeps a band for the picture. True when it shows swapped.
    pub(super) fn swap_lift(&mut self, ctx: &egui::Context, layout: &mut LayoutCfg, input: &UiInput<'_>) -> bool {
        self.swap.band = None;
        self.swap.editor = None;
        self.dock.band = None;
        // The Editor was closed (its tab's ✕ elsewhere): no swap.
        if Self::swapped(layout) && layout.side_of(TabId::Assembler).is_none() {
            self.swap_out(ctx, layout);
        }
        let on = layout.mode == UiMode::Studio && !input.fullscreen && layout.workspace_tab().is_none();
        if let Some(s) = &mut layout.swap {
            s.suspended = !on;
        }
        self.focus.swapped = on && Self::swapped(layout);
        if !self.focus.swapped {
            return false;
        }
        let side = layout.side_of(TabId::Assembler).expect("the Editor is in a dock");
        let d = layout.dock(side);
        let index = d.tabs.iter().position(|t| *t == TabId::Assembler).unwrap_or(0);
        let was_active = d.active == Some(TabId::Assembler);
        layout.remove(TabId::Assembler);
        self.swap.held = Some(Held {
            side,
            index,
            was_active,
            active_after: layout.dock(side).active,
            left_expanded: std::mem::replace(&mut layout.left.expanded, true),
            picture_folded: std::mem::take(&mut layout.picture_folded),
        });
        let ppp = ctx.pixels_per_point();
        let ds = input.display.clone();
        self.dock.band = Some(Box::new(move |w| band_height(w, ppp, &ds)));
        true
    }

    /// The Editor back in its place in the tab list, the left dock and
    /// the picture's fold as they were.
    fn swap_put_back(&mut self, layout: &mut LayoutCfg) {
        let Some(h) = self.swap.held.take() else { return };
        if layout.side_of(TabId::Assembler).is_none() {
            let d = layout.dock_mut(h.side);
            d.tabs.insert(h.index.min(d.tabs.len()), TabId::Assembler);
            if h.was_active && d.active == h.active_after {
                d.active = Some(TabId::Assembler);
            }
        }
        layout.left.expanded = h.left_expanded;
        layout.picture_folded = h.picture_folded;
    }

    /// After the docks: the Editor in the centre, the mini-view's buttons
    /// and menu, the Editor back in its dock's list. Returns the area for
    /// the picture (the band at the top of the left dock).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn swap_frame(
        &mut self,
        root: &mut egui::Ui,
        cfg: &mut Config,
        layout: &mut LayoutCfg,
        input: &UiInput<'_>,
        central: Rect,
        actions: &mut Vec<Action>,
    ) -> Option<Rect> {
        self.assembler.swap_button = Some(if self.swap.held.is_some() {
            keys::with_key("Swap back: the screen in the centre, the Editor in its dock", Command::SwapEditor)
        } else {
            keys::with_key(
                "Swap screen and Editor: the Editor in the centre, the screen in the left dock",
                Command::SwapEditor,
            )
        });
        self.swap.held.as_ref()?;
        let band = self.dock.band_rect;
        // The Editor fills the centre (its widgets keep their ids: the
        // same scope as in its dock).
        root.painter().rect_filled(central, 0.0, root.visuals().panel_fill);
        let inner = central.shrink2(vec2(theme::SPACE_M, theme::SPACE_M * 0.75));
        let mut child = root.new_child(
            UiBuilder::new()
                .scope_id(Id::unique(("ferrite-tab", TabId::Assembler)))
                .max_rect(inner)
                .layout(Layout::top_down(Align::Min)),
        );
        child.set_clip_rect(central.intersect(root.clip_rect()));
        self.tab_ui(TabId::Assembler, &mut child, cfg, input, actions);
        self.swap_put_back(layout);
        self.swap.editor = Some(central);
        self.swap.band = band;
        let band = band?;
        self.mini_view(root, cfg, layout, input.display, band);
        Some(band)
    }

    /// The mini-view's ⇄ (on hover) and context menu.
    fn mini_view(
        &mut self,
        root: &mut egui::Ui,
        cfg: &mut Config,
        layout: &mut LayoutCfg,
        ds: &DisplaySettings,
        band: Rect,
    ) {
        let ctx = root.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let r = root.interact(band, Id::unique("swap-mini-view"), Sense::click());
        let r = if self.focus.spectrum_has_keys() {
            r
        } else {
            r.on_hover_text("Click: the game gets the keys (Esc or a click in the Editor gives them back)")
        };
        let window = ctx.content_rect();
        r.context_menu(|ui| {
            if ui
                .add(
                    egui::Button::new(format!("{ICON} Swap back: the screen in the centre"))
                        .shortcut_text(keys::hint(Command::SwapEditor)),
                )
                .clicked()
            {
                self.swap.want = true;
                ui.close();
            }
            ui.separator();
            for k in [1.0, 2.0] {
                let w = width_for(k, ppp, ds);
                let fits = w <= (window.width() * 0.45).min(window.width() - 420.0);
                if ui
                    .add_enabled(fits, egui::Button::new(format!("Widen the dock to {k}x")))
                    .on_hover_text(format!("The left dock {w} pt wide: the picture at {k}x"))
                    .on_disabled_hover_text("The window is too narrow for it")
                    .clicked()
                {
                    layout.left.size = w;
                    self.dock.generation += 1;
                    ui.close();
                }
            }
            ui.separator();
            ui.checkbox(&mut cfg.studio.pause_while_editing, "Pause the game while the Editor has the keys");
        });
        let hover = ctx.pointer_hover_pos().is_some_and(|p| band.contains(p));
        if hover || r.context_menu_opened() {
            let size = vec2(28.0, 24.0);
            egui::Area::new(Id::unique("swap-mini-button"))
                .order(egui::Order::Foreground)
                .fixed_pos(band.right_top() + vec2(-size.x - theme::SPACE_S, theme::SPACE_S))
                .show(&ctx, |ui| {
                    let b = ui.add_sized(size, egui::Button::new(ICON)).on_hover_text(keys::with_key(
                        "Swap back: the screen in the centre, the Editor in its dock",
                        Command::SwapEditor,
                    ));
                    if b.clicked() {
                        self.swap.want = true;
                    }
                });
        }
    }

    /// The keyboard's areas while swapped: the Editor is a tool's area,
    /// the picture's band (not the left dock) the game's.
    pub(super) fn swap_focus_areas(&self, docks: &mut Vec<Rect>, central: &mut Rect) {
        let (Some(band), Some(editor)) = (self.swap.band, self.swap.editor) else { return };
        for r in docks.iter_mut() {
            if r.intersects(band) {
                r.min.y = r.min.y.max(band.max.y);
            }
        }
        docks.push(editor);
        *central = band;
    }

    /// End of a frame: the outline around the one with the keys, Esc's
    /// keys for the Editor, the pause setting, the debugger's stops.
    pub(super) fn swap_end(
        &mut self,
        ctx: &egui::Context,
        cfg: &Config,
        input: &UiInput<'_>,
        actions: &mut Vec<Action>,
    ) {
        let st = input.status;
        let on = self.swap.editor.is_some();
        if on {
            let painter = ctx.layer_painter(egui::LayerId::background());
            let stroke = Stroke::new(2.0, theme::ACCENT_TEXT);
            let game = self.focus.spectrum_has_keys();
            let now = ctx.input(|i| i.time);
            if self.swap.game_keys != Some(game) {
                self.swap.game_keys = Some(game);
                self.swap.keys_moved = now;
            }
            if game {
                if let Some(band) = self.swap.band {
                    // The accent, and a dark line inside it: clear on a
                    // light border too.
                    painter.rect_stroke(band, 0.0, stroke, StrokeKind::Inside);
                    painter.rect_stroke(band.shrink(2.0), 0.0, Stroke::new(1.0, theme::BG_STRIP), StrokeKind::Inside);
                    // In words for two seconds (never the colour alone).
                    if now - self.swap.keys_moved < KEYS_NOTE_SECONDS {
                        let galley = painter.layout_no_wrap(
                            KEYS_NOTE.into(),
                            egui::FontId::proportional(12.0),
                            theme::TEXT_STRONG,
                        );
                        let r = Rect::from_min_size(band.min + vec2(6.0, 6.0), galley.size() + vec2(10.0, 4.0));
                        painter.rect_filled(r, 3.0, theme::BG_WINDOW);
                        painter.galley(r.min + vec2(5.0, 2.0), galley, theme::TEXT_STRONG);
                        ctx.request_repaint_after(std::time::Duration::from_secs_f64(KEYS_NOTE_SECONDS));
                    }
                }
            } else if let Some(e) = self.swap.editor
                && self.focus.owner() == Owner::Tool
                && self.assembler.text_has_keys()
            {
                painter.rect_stroke(e, 0.0, stroke, StrokeKind::Inside);
            }
            let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
            if escape && self.focus.owner() == Owner::Tool && !self.focus_busy(ctx) {
                self.assembler.focus_text();
            }
        }
        // "Pause the game while the Editor has the keys".
        let editing = on && cfg.studio.pause_while_editing && self.focus.owner() == Owner::Tool;
        if editing && !self.swap.paused && !st.paused {
            self.swap.paused = true;
            actions.push(Action::SetPaused(true));
        } else if !editing && self.swap.paused {
            self.swap.paused = false;
            actions.push(Action::SetPaused(false));
        }
        // A breakpoint or a step: its line in the centred Editor.
        let at = st.source.as_ref().and_then(|s| s.stop.as_ref()).and_then(|s| Some((s.at.as_ref()?, s.pc)));
        match at {
            Some((loc, pc)) if on => {
                let key = (loc.file.clone(), loc.line, pc);
                if self.swap.stop.as_ref() != Some(&key) {
                    if let Some(dir) = self.project.dir()
                        && let Err(e) = self.assembler.open_at(&dir.join(&loc.file), loc.line as usize)
                    {
                        log::warn!("{e}");
                    }
                    self.swap.stop = Some(key);
                }
            }
            Some(_) => {}
            None => self.swap.stop = None,
        }
    }

    /// A popup or a question has the keys.
    fn focus_busy(&self, ctx: &egui::Context) -> bool {
        ctx.any_popup_open() || egui::Popup::is_any_open(ctx) || self.palette.open || self.assembler.modal_open()
            || self.project.confirming_close()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DockSide;
    use crate::script::Harness;

    /// The user's layout: Project and Library at the left, the AI designer
    /// and the Editor at the right, output, debugger and statistics at
    /// the bottom; sizes the user dragged.
    fn users_layout(h: &mut Harness) {
        let l = &mut h.cfg.ui.layout;
        l.mode = UiMode::Studio;
        for t in [TabId::Project, TabId::Library] {
            l.place(t, DockSide::Left, None);
        }
        l.left.active = Some(TabId::Library);
        for t in [TabId::Designer, TabId::Assembler] {
            l.place(t, DockSide::Right, None);
        }
        l.right.expanded = true;
        l.right.size = 430.0;
        l.left.size = 300.0;
        for t in [TabId::Output, TabId::Debugger, TabId::Stats] {
            l.place(t, DockSide::Bottom, None);
        }
        l.bottom.active = Some(TabId::Output);
        l.bottom.expanded = true;
        l.left.tabs.retain(|t| t.available());
        l.right.tabs.retain(|t| t.available());
        h.ui.restore_layout(&mut h.cfg.ui.layout);
    }

    fn passes(h: &mut Harness, script: &str) {
        let failures = h.run(script, 2000);
        assert!(failures.is_empty(), "{failures:?}");
    }

    /// Swapped, the Editor is in the centre and the picture at the top of
    /// the left dock; swapping back restores the layout exactly: the
    /// docks' tabs, their order and active tabs, sizes and folds, the
    /// Editor's place. A size changed while swapped ("Widen the dock")
    /// goes too.
    #[test]
    fn round_trip_restores_the_layout() {
        let mut h = Harness::new(UiMode::Studio);
        users_layout(&mut h);
        passes(&mut h, "wait 20");
        let before = h.cfg.ui.layout.clone();
        let left_before = h.ui.dock.rects().iter().find(|(s, _)| *s == DockSide::Left).unwrap().1;
        passes(&mut h, "key Ctrl+`\nwait 5\nexpect visible assembler");
        let l = &h.cfg.ui.layout;
        assert!(l.swap.is_some());
        assert_eq!(l.right.tabs, before.right.tabs, "the Editor keeps its place in the list");
        let band = h.ui.swap.band.expect("the picture's band");
        let editor = h.ui.swap.editor.expect("the Editor's area");
        let left = h.ui.dock.rects().iter().find(|(s, _)| *s == DockSide::Left).unwrap().1;
        assert!(left.contains_rect(band), "the band {band:?} is in the left dock {left:?}");
        assert!((band.min.y - left.min.y).abs() < 1.0, "at its top");
        let pic = h.ui.picture.unwrap();
        assert!(band.expand(1.0).contains_rect(pic), "the picture {pic:?} in its band {band:?}");
        assert!((pic.width() - band.width()).abs() < 2.0, "as wide as the dock");
        assert_eq!(h.ui.central, Some(band), "the picture's area for the renderer");
        assert!(editor.width() > 600.0 && editor.min.x >= left.max.x - 1.0, "{editor:?}");
        // The right dock shows the AI designer meanwhile.
        assert!(h.ui.dock.rects().iter().any(|(s, _)| *s == DockSide::Right) || !TabId::Designer.available());
        // The left dock made wider while swapped; then back.
        h.cfg.ui.layout.left.size = 360.0;
        passes(&mut h, "wait 3\nkey Ctrl+`\nwait 5");
        let after = h.cfg.ui.layout.clone();
        assert_eq!(after, before, "the layout as it was");
        let left_after = h.ui.dock.rects().iter().find(|(s, _)| *s == DockSide::Left).unwrap().1;
        assert!((left_after.width() - left_before.width()).abs() < 1.0, "{left_after:?} {left_before:?}");
        assert!(h.ui.swap.band.is_none() && h.ui.swap.editor.is_none());

        // Folded docks, the Editor active or not, a closed Editor.
        for (active, folded) in [(true, true), (false, false)] {
            h.cfg.ui.layout.right.active = Some(if active { TabId::Assembler } else { TabId::Designer });
            h.cfg.ui.layout.left.expanded = !folded;
            h.cfg.ui.layout.right.expanded = !folded;
            passes(&mut h, "wait 3");
            let before = h.cfg.ui.layout.clone();
            passes(&mut h, "key Ctrl+`\nwait 5");
            assert!(h.ui.swap.band.is_some(), "a folded left dock opens for the picture");
            passes(&mut h, "key Ctrl+`\nwait 5");
            assert_eq!(h.cfg.ui.layout, before);
        }
    }

    /// The Editor closed: the swap opens it (in its home dock, where it
    /// goes back to); its ✕ elsewhere ends the swap.
    #[test]
    fn a_closed_editor_opens() {
        let mut h = Harness::new(UiMode::Studio);
        passes(&mut h, "wait 5\nexpect hidden assembler\nkey Ctrl+`\nwait 5\nexpect visible assembler");
        assert!(h.ui.swap.editor.is_some());
        assert_eq!(h.cfg.ui.layout.side_of(TabId::Assembler), Some(DockSide::Right));
        h.ui.requests.push(Request::Close(TabId::Assembler));
        passes(&mut h, "wait 3\nexpect hidden assembler");
        assert!(h.cfg.ui.layout.swap.is_none());
    }

    /// Saved with the layout and back after a restart (a config save and
    /// load), swapped.
    #[test]
    fn persists_across_save_and_load() {
        let mut h = Harness::new(UiMode::Studio);
        users_layout(&mut h);
        passes(&mut h, "wait 5\nkey Ctrl+`\nwait 5");
        let text = toml::to_string_pretty(&h.cfg).unwrap();
        assert!(text.contains("[ui.layout.swap]"), "{text}");
        let mut back: Config = toml::from_str(&text).unwrap();
        back.sanitize();
        assert_eq!(back.ui.layout, h.cfg.ui.layout);
        // A new session with the saved settings starts swapped.
        let mut h2 = Harness::new(UiMode::Studio);
        h2.cfg = back;
        h2.ui.restore_layout(&mut h2.cfg.ui.layout);
        passes(&mut h2, "wait 5\nexpect visible assembler");
        assert!(h2.ui.swap.band.is_some() && h2.ui.swap.editor.is_some());
        // And without a swap nothing is written.
        let plain = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!plain.contains("swap"), "{plain}");
    }

    /// Play mode shows the screen in the centre, swapped or not; back in
    /// the studio the swap is there again. Ctrl+` in play mode goes to the
    /// studio, swapped.
    #[test]
    fn play_mode_is_unaffected() {
        let mut h = Harness::new(UiMode::Studio);
        users_layout(&mut h);
        passes(&mut h, "wait 5");
        h.cfg.ui.layout.mode = UiMode::Play;
        passes(&mut h, "wait 5");
        let plain_picture = h.ui.picture;
        let plain_layout = h.cfg.ui.layout.clone();
        h.cfg.ui.layout.mode = UiMode::Studio;
        passes(&mut h, "key Ctrl+`\nwait 5\nkey F1\nwait 5\nexpect mode play");
        assert_eq!(h.ui.picture, plain_picture, "the picture centred as before");
        assert!(h.ui.swap.band.is_none() && h.ui.swap.editor.is_none());
        assert!(h.cfg.ui.layout.swap.as_ref().is_some_and(|s| s.suspended));
        assert!(!h.cfg.ui.layout.visible(TabId::Assembler));
        let mut l = h.cfg.ui.layout.clone();
        l.swap = None;
        assert_eq!(l, plain_layout, "play mode's layout untouched");
        passes(&mut h, "type \"q\"\nexpect spectrum-key Q\nexpect focus spectrum");
        passes(&mut h, "key F1\nwait 5\nexpect mode studio\nexpect visible assembler");
        assert!(h.ui.swap.band.is_some(), "back in the studio: swapped again");
        passes(&mut h, "key F1\nwait 5\nexpect mode play\nkey Ctrl+`\nwait 5\nexpect mode studio");
        assert!(h.ui.swap.band.is_some(), "Ctrl+` in play mode: the studio, swapped");
    }

    /// Swapped, typing edits the code and never reaches the Spectrum; a
    /// click on the mini-view gives the game the keys; Esc or a click in
    /// the Editor gives them back; Esc never reaches the game then.
    #[test]
    fn keys_go_to_the_editor_until_the_mini_view_is_clicked() {
        let mut h = Harness::new(UiMode::Studio);
        users_layout(&mut h);
        passes(
            &mut h,
            r#"
            wait 20
            expect focus spectrum
            key Ctrl+`
            wait 5
            expect focus tool
            # (Ctrl went down first: SYMBOL SHIFT, the game's until the ` came.)
            expect spectrum-key SYM
            type "ld a,77"
            expect no-spectrum-key
            expect text "ld a,77"
            click picture
            wait 3
            expect focus spectrum
            type "q"
            expect spectrum-key Q
            key Esc
            wait 3
            expect no-spectrum-key
            expect focus tool
            type "w"
            expect no-spectrum-key
            click picture
            wait 3
            expect focus spectrum
            "#,
        );
        assert!(h.ui.assembler.source().contains("ld a,77w"), "{}", h.ui.assembler.source());
        assert!(!h.ui.assembler.source().contains('q'));
        // A click in the Editor gives it the keys back.
        let e = h.ui.swap.editor.unwrap().center();
        passes(
            &mut h,
            &format!("click {},{}\nwait 3\nexpect focus tool\ntype \"x\"\nexpect no-spectrum-key", e.x, e.y),
        );
        // Swapping back gives the keys to the one that had them before.
        passes(&mut h, "key Ctrl+`\nwait 3\nexpect focus spectrum");
    }

    /// "Pause the game while the Editor has the keys": off by default; on,
    /// the game pauses while the Editor has them and runs again when the
    /// mini-view is clicked or the swap ends.
    #[test]
    fn pause_while_editing() {
        let mut h = Harness::new(UiMode::Studio);
        users_layout(&mut h);
        assert!(!h.cfg.studio.pause_while_editing);
        passes(&mut h, "wait 5\nkey Ctrl+`\nwait 5");
        assert!(!h.actions.iter().any(|a| matches!(a, Action::SetPaused(_))), "off by default");
        passes(&mut h, "key Ctrl+`\nwait 5");
        h.cfg.studio.pause_while_editing = true;
        passes(
            &mut h,
            "key Ctrl+`\nwait 5\nexpect action SetPaused(true)\nclick picture\nwait 3\nexpect action SetPaused(false)",
        );
        passes(
            &mut h,
            "key Esc\nwait 3\nexpect action SetPaused(true)\nkey Ctrl+`\nwait 3\nexpect action SetPaused(false)",
        );
        h.actions.clear();
        passes(&mut h, "wait 10");
        assert!(!h.actions.iter().any(|a| matches!(a, Action::SetPaused(_))), "{:?}", h.actions);
    }

    /// The ⇄ buttons and the View menu swap too.
    #[test]
    fn buttons_and_menu() {
        let mut h = Harness::new(UiMode::Studio);
        users_layout(&mut h);
        h.cfg.ui.layout.right.active = Some(TabId::Assembler);
        passes(&mut h, "wait 10");
        passes(&mut h, &format!("wait 2\nclick \"{ICON}\"\nwait 5\nexpect visible assembler"));
        assert!(h.ui.swap.editor.is_some(), "the Editor's ⇄");
        let band = h.ui.swap.band.unwrap();
        let p = band.center();
        passes(&mut h, &format!("hover {},{}\nwait 3\nclick \"{ICON}\" 2\nwait 5", p.x, p.y));
        assert!(h.cfg.ui.layout.swap.is_none(), "the mini-view's ⇄");
        passes(&mut h, "wait 2\nmenu \"View > Swap screen and Editor\"\nwait 5");
        assert!(h.ui.swap.editor.is_some(), "the View menu");
    }

    /// A breakpoint or a step: the stop's source line opens in the
    /// centred Editor (once per stop: the user may scroll away).
    #[test]
    fn stops_open_in_the_centred_editor() {
        let dir = std::env::temp_dir().join(format!("ferrite-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ferrite-game.toml"), "name = \"t\"\ntitle = \"T\"\nsource = \"main.asm\"\n").unwrap();
        std::fs::write(dir.join("main.asm"), "  org 32768\nstart:\n  ld a,1\n  ret\n").unwrap();
        let mut h = Harness::new(UiMode::Studio);
        users_layout(&mut h);
        h.ui.open_project(&dir, &mut h.cfg).unwrap();
        passes(&mut h, "wait 5\nkey Ctrl+`\nwait 5");
        let stop = |line| zxdb::Stop {
            kind: zxdb::StopKind::Step,
            pc: 0x8000 + line as u16,
            at: Some(zxdb::SourceLoc { file: "main.asm".into(), line, col: 1, function: None }),
            mid_line: false,
        };
        h.status.source =
            Some(std::sync::Arc::new(crate::emu::SourceStatus { stop: Some(stop(3)), ..Default::default() }));
        passes(&mut h, "wait 3");
        assert_eq!(h.ui.assembler.path(), Some(dir.join("main.asm").as_path()));
        assert!(h.ui.swap.editor.is_some(), "still swapped, the Editor in the centre");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The icon is in the fonts.
    #[test]
    fn icon_in_the_fonts() {
        let ctx = egui::Context::default();
        crate::ui::style(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        assert!(ctx.fonts_mut(|f| f.has_glyphs(&egui::FontId::proportional(14.0), ICON)));
        assert!(ctx.fonts_mut(|f| f.has_glyphs(&egui::FontId::proportional(12.0), KEYS_NOTE)));
    }

    /// The band's height: the picture's aspect with the border, the
    /// largest scale for the width (whole multiples with integer scaling).
    #[test]
    fn band_height_keeps_the_aspect() {
        let mut cfg = Config::default();
        let ds = crate::video::display_settings(&cfg, zx::Model::Spectrum48k);
        let [_, _, cw, ch] = ds.crop;
        let w = 400.0;
        let h = band_height(w, 1.0, &ds);
        let expect = w * ch as f32 / (cw as f32 * ds.pixel_aspect);
        assert!((h - expect).abs() <= 1.0, "{h} {expect}");
        cfg.video.integer_scaling = true;
        let ds = crate::video::display_settings(&cfg, zx::Model::Spectrum48k);
        let w2 = cw as f32 * ds.pixel_aspect * 2.5;
        assert_eq!(band_height(w2, 1.0, &ds), 2.0 * ch as f32);
        assert_eq!(width_for(1.0, 1.0, &ds), (cw as f32 * ds.pixel_aspect).ceil());
    }
}
