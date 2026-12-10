//! The Library pane's layout: the sources
//! on the left (my folders, the catalogue, favourites, recent), search and
//! filter chips across the top, the results as a grid of cards (or a list)
//! in the middle, and the details of the chosen title on the right (in
//! place of the results when the pane is narrow).

use std::sync::Arc;

use egui::{Color32, RichText, Sense, Vec2};

use super::local::{LocalFilter, Source};
use super::{LibraryWindow, machine_label, sort_label};
use crate::config::Config;
use zx_library::{GENRE_TYPES, MachineFilter, Sort};

/// One card of the results.
pub(super) struct Card {
    pub id: String,
    pub title: String,
    /// Year and publisher.
    pub sub: String,
    pub badges: Vec<String>,
    /// A title of the user's folders (Play opens its file).
    pub local: bool,
    /// The catalogue says it may not be downloaded.
    pub refused: bool,
}

/// The Spectrum's bright colours, for placeholders.
const SPECTRUM: [Color32; 6] = [
    Color32::from_rgb(0, 0, 215),
    Color32::from_rgb(215, 0, 0),
    Color32::from_rgb(215, 0, 215),
    Color32::from_rgb(0, 215, 0),
    Color32::from_rgb(0, 215, 215),
    Color32::from_rgb(215, 215, 0),
];

pub(super) const SEARCH_ID: &str = "lib-search";
/// The results grid: the keyboard's focus scope (arrows, Enter, Space).
pub(super) const GRID_ID: &str = "lib-grid";
/// From this width the sources and the details sit beside the results.
pub(super) const WIDE: f32 = 900.0;

/// The pixel aspect of a Spectrum screen: PAL (a little wide) or square.
pub(super) fn pixel_aspect(cfg: &Config) -> f32 {
    match cfg.video.aspect {
        crate::config::Aspect::Pal => crate::video::pal_pixel_aspect(zx::Model::Spectrum48k),
        crate::config::Aspect::Square => 1.0,
    }
}

/// A Spectrum screen (or one with its border) by its size.
pub(super) fn is_screen_size(s: Vec2) -> bool {
    (s.x == 256.0 && s.y == 192.0) || (s.x == 320.0 && s.y == 240.0)
}

/// Where to draw a picture of `img` pixels inside `area` (centred).
/// A Spectrum screen gets a whole number of device pixels per Spectrum
/// pixel when it fits at least once (crisp), the PAL aspect applied
/// across; smaller, it is shrunk smoothly. A cover keeps its aspect.
pub(super) fn picture_rect(area: egui::Rect, img: Vec2, screen: bool, aspect: f32, ppp: f32) -> egui::Rect {
    if img.x <= 0.0 || img.y <= 0.0 {
        return area;
    }
    let ax = if screen { aspect } else { 1.0 };
    let wide = img.x * ax;
    let fit = (area.width() / wide).min(area.height() / img.y);
    let scale = if screen && fit * ppp >= 1.0 { (fit * ppp).floor() / ppp } else { fit };
    let size = egui::vec2(wide * scale, img.y * scale);
    let r = egui::Rect::from_center_size(area.center(), size);
    // On whole device pixels, so the columns stay even.
    let snap = |v: f32| (v * ppp).round() / ppp;
    egui::Rect::from_min_size(egui::pos2(snap(r.min.x), snap(r.min.y)), egui::vec2(snap(size.x), snap(size.y)))
}

/// How a key moves through a grid of `n` cards in `cols` columns from
/// `cur` (None: nothing chosen yet, the first card).
pub(super) fn grid_step(cur: Option<usize>, n: usize, cols: usize, page_rows: usize, key: egui::Key) -> Option<usize> {
    if n == 0 {
        return None;
    }
    let cols = cols.max(1) as i64;
    let d = match key {
        egui::Key::ArrowRight => 1,
        egui::Key::ArrowLeft => -1,
        egui::Key::ArrowDown => cols,
        egui::Key::ArrowUp => -cols,
        egui::Key::Home => i64::MIN / 2,
        egui::Key::End => i64::MAX / 2,
        egui::Key::PageDown => cols * page_rows.max(1) as i64,
        egui::Key::PageUp => -cols * page_rows.max(1) as i64,
        _ => return None,
    };
    let Some(c) = cur else { return Some(if key == egui::Key::End { n - 1 } else { 0 }) };
    Some((c as i64).saturating_add(d).clamp(0, n as i64 - 1) as usize)
}

/// A Spectrum screen (or a picture) `w` points wide at most: crisp whole
/// pixels where it fits, the PAL aspect respected.
pub(super) fn screen_image(ui: &mut egui::Ui, tex: &egui::TextureHandle, w: f32, aspect: f32) -> egui::Response {
    let size = tex.size_vec2();
    let screen = is_screen_size(size);
    let a = if screen { aspect } else { 1.0 };
    let area = egui::vec2(w, w * size.y / (size.x * a).max(1.0));
    let (rect, r) = ui.allocate_exact_size(area, Sense::hover());
    let pic = picture_rect(rect, size, screen, aspect, ui.ctx().pixels_per_point());
    ui.painter().rect_filled(rect, 2.0, Color32::BLACK);
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    ui.painter().image(tex.id(), pic, uv, Color32::WHITE);
    r
}

/// A row that wraps, kept a button's padding inside the right edge: egui
/// decides the wrap on a button's text, so a button that only just fits
/// would otherwise run past the edge by its padding.
pub(super) fn wrap_row<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    ui.horizontal_wrapped(|ui| {
        let pad = 2.0 * ui.spacing().button_padding.x + 2.0;
        ui.set_max_width((ui.available_width() - pad).max(40.0));
        add(ui)
    })
}

/// A title as the heading of its details, wrapped onto more lines when
/// long, leaving room after it for the favourite star.
pub(super) fn title_heading(ui: &mut egui::Ui, title: &str) {
    let w = (ui.available_width() - 44.0).max(60.0);
    ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_max_width(w);
        ui.add(egui::Label::new(RichText::new(title).heading()).wrap());
    });
}

/// Keeps the contents of a scrolling column clear of its scroll bar,
/// which floats over the right edge.
pub(super) fn clear_of_bar(ui: &mut egui::Ui) {
    let bar = ui.spacing().scroll.bar_width + ui.spacing().scroll.bar_outer_margin + 2.0;
    ui.set_max_width((ui.available_width() - bar).max(40.0));
}

/// One fact of the details: the key, then the value cut with "…" to
/// `width` (the whole value on hover), so a long path or list of authors
/// never widens the panel.
pub(super) fn fact_row(ui: &mut egui::Ui, key: &str, value: String, width: f32) {
    if value.is_empty() {
        return;
    }
    ui.label(RichText::new(key).weak());
    let w = width.max(60.0);
    ui.allocate_ui_with_layout(egui::vec2(w, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_max_width(w);
        ui.add(egui::Label::new(value).truncate());
    });
    ui.end_row();
}

/// The width a fact's value has in a column `avail` wide.
pub(super) fn fact_width(avail: f32) -> f32 {
    avail - 96.0 - 12.0
}

/// A short note centred in a placeholder, wrapped to fit it.
pub(super) fn paint_note(ui: &egui::Ui, rect: egui::Rect, text: &str) {
    let c = ui.visuals().weak_text_color();
    let mut job = egui::text::LayoutJob::simple(text.to_string(), egui::FontId::proportional(12.0), c, (rect.width() - 16.0).max(40.0));
    job.halign = egui::Align::Center;
    job.wrap.max_rows = 3;
    let g = ui.painter().layout_job(job);
    let pos = egui::pos2(rect.center().x, rect.center().y - g.size().y / 2.0);
    ui.painter().galley(pos, g, c);
}

/// A label cut with "…" to the width it has; the whole text on hover.
pub(super) fn cut_label(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(egui::Label::new(text).truncate())
}

fn initials(title: &str) -> String {
    title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !matches!(w.to_ascii_lowercase().as_str(), "the" | "a" | "of" | "and"))
        .take(2)
        .filter_map(|w| w.chars().next())
        .flat_map(|c| c.to_uppercase())
        .collect()
}

/// A calm placeholder: the title's initials on dark, a Spectrum stripe in
/// the corner.
fn placeholder(ui: &egui::Ui, rect: egui::Rect, title: &str) {
    let p = ui.painter();
    p.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
    let h = title.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    let accent = SPECTRUM[(h % SPECTRUM.len() as u32) as usize];
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        initials(title),
        egui::FontId::proportional((rect.height() * 0.28).clamp(12.0, 40.0)),
        accent.gamma_multiply(0.55),
    );
    // The rainbow stripe: red, yellow, green, cyan.
    let w = (rect.width() * 0.05).max(4.0);
    let base = rect.right_bottom() - egui::vec2(w * 6.0, 0.0);
    for (i, c) in [(215, 0, 0), (215, 215, 0), (0, 215, 0), (0, 215, 215)].into_iter().enumerate() {
        let x = base.x + i as f32 * w;
        let pts = vec![
            egui::pos2(x, rect.bottom()),
            egui::pos2(x + w * 2.0, rect.bottom() - w * 2.0),
            egui::pos2(x + w * 3.0, rect.bottom() - w * 2.0),
            egui::pos2(x + w, rect.bottom()),
        ];
        p.add(egui::Shape::convex_polygon(pts, Color32::from_rgb(c.0, c.1, c.2).gamma_multiply(0.7), egui::Stroke::NONE));
    }
}

/// Text cut to `rows` lines of `width` with an ellipsis.
fn galley(ui: &egui::Ui, text: &str, size: f32, color: Color32, width: f32, rows: usize) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), egui::FontId::proportional(size), color, width);
    job.wrap.max_rows = rows;
    job.wrap.overflow_character = Some('…');
    ui.painter().layout_job(job)
}

/// ▶ Play over a card, painted (not laid out: the grid's cursor stays).
fn play_button(ui: &egui::Ui, rect: egui::Rect, id: &str) -> bool {
    let r = ui.interact(rect, ui.make_persistent_id(("lib-card-play", id)), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Play"));
    let v = ui.visuals();
    let fill = if r.hovered() { v.selection.bg_fill } else { Color32::from_black_alpha(200) };
    ui.painter().rect_filled(rect, rect.height() / 2.0, fill);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "▶ Play", egui::FontId::proportional(14.0), Color32::WHITE);
    r.clicked()
}

/// A small label on a card; nothing when it would pass `right`.
fn badge_upto(ui: &egui::Ui, at: egui::Pos2, text: &str, fill: Color32, right: f32) -> f32 {
    let g = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(10.5), Color32::WHITE);
    if at.x + g.size().x + 8.0 > right {
        return 0.0;
    }
    badge(ui, at, text, fill)
}

fn badge(ui: &egui::Ui, at: egui::Pos2, text: &str, fill: Color32) -> f32 {
    let g = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(10.5), Color32::WHITE);
    let r = egui::Rect::from_min_size(at, g.size() + egui::vec2(8.0, 3.0));
    ui.painter().rect_filled(r, 6.0, fill);
    ui.painter().galley(at + egui::vec2(4.0, 1.5), g, Color32::WHITE);
    r.width() + 4.0
}

/// The catalogue's machine chip as the config keeps it.
pub(super) fn machine_id(m: MachineFilter) -> &'static str {
    match m {
        MachineFilter::Any => "",
        MachineFilter::Spectrum48K => "48k",
        MachineFilter::Spectrum128K => "128k",
        MachineFilter::Plus3 => "plus3",
        MachineFilter::Pentagon => "pentagon",
    }
}

pub(super) fn machine_of(s: &str) -> MachineFilter {
    [MachineFilter::Spectrum48K, MachineFilter::Spectrum128K, MachineFilter::Plus3, MachineFilter::Pentagon]
        .into_iter()
        .find(|m| machine_id(*m) == s)
        .unwrap_or(MachineFilter::Any)
}

pub(super) fn sort_id(s: Sort) -> &'static str {
    match s {
        Sort::Relevance => "relevance",
        Sort::Title => "title",
        Sort::Year => "oldest",
        Sort::YearNewest => "newest",
        Sort::Score => "score",
    }
}

pub(super) fn sort_of(s: &str) -> Sort {
    [Sort::Title, Sort::Year, Sort::YearNewest, Sort::Score].into_iter().find(|x| sort_id(*x) == s).unwrap_or(Sort::Relevance)
}

/// A calm banner across the results: what happened, the detail on hover,
/// and one button. True when the button is clicked.
pub(super) fn banner(ui: &mut egui::Ui, warn: bool, text: &str, detail: Option<&str>, button: Option<&str>) -> bool {
    let tint = if warn { ui.visuals().warn_fg_color } else { ui.visuals().hyperlink_color };
    let mut clicked = false;
    egui::Frame::new().fill(tint.gamma_multiply(0.12)).inner_margin(egui::Margin::symmetric(8, 6)).corner_radius(4.0).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            wrap_row(ui, |ui| {
                let icon = if warn { "⚠" } else { "ℹ" };
                let r = ui.label(RichText::new(format!("{icon} {text}")).color(if warn { tint } else { ui.visuals().text_color() }));
                if let Some(d) = detail {
                    r.on_hover_text(d);
                }
                if let Some(b) = button {
                    clicked = ui.small_button(b).clicked();
                }
            });
        },
    );
    ui.add_space(4.0);
    clicked
}

impl LibraryWindow {
    pub(super) fn source(&self) -> Source {
        self.local.source.unwrap_or(Source::Online)
    }

    fn set_source(&mut self, cfg: &mut Config, s: Source) {
        self.local.sources_open = false;
        if self.local.source != Some(s) {
            if self.local.source == Some(Source::Online) {
                self.clear_online_artwork_queue();
                self.local.search_at = None;
            }
            self.local.pending_card = None;
            self.local.scroll_to = None;
            self.local.source = Some(s);
            cfg.library.source = s.id().to_string();
            self.selected = None;
            self.local.cursor = None;
        }
    }

    pub(super) fn browse_folder(&mut self, cfg: &mut Config, folder: Option<usize>) {
        self.set_source(cfg, Source::Folders);
        if self.local.only_folder != folder || self.local.random {
            self.local.only_folder = folder;
            self.local.random = false;
            self.local.pending_card = None;
            self.local.scroll_to = None;
            self.local.cursor = None;
            self.selected = None;
            self.update_local_hits();
        }
    }

    /// The whole pane (below the service set-up in `ui`).
    pub(super) fn layout(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        if self.local.source.is_none() {
            let s = Source::from_id(&cfg.library.source)
                .unwrap_or(if cfg.library.folders.is_empty() { Source::Online } else { Source::Folders });
            self.local.source = Some(s);
            self.query.text = cfg.library.search.clone();
            self.load_chips(cfg);
        }
        if !cfg.library.folders.is_empty() {
            self.folder_service(cfg);
        }
        self.update_local_hits();
        self.update_online_filter();
        // Everything is laid out from the width the pane has: nothing is
        // placed at a fixed spot, and nothing runs past the right edge.
        ui.set_max_width(ui.available_width());
        let wide = ui.available_width() >= WIDE;
        self.local.pane = Some(ui.max_rect());
        self.keys(ui, cfg);
        self.top_bar(ui, cfg, wide);
        ui.separator();
        egui::Panel::bottom("lib-footer").show(ui, |ui| self.footer(ui, cfg));
        if wide {
            self.local.sources_open = false;
            egui::Panel::left("lib-sources")
                .resizable(true)
                .default_size(172.0)
                .size_range(140.0..=260.0)
                .show(ui, |ui| self.sources_column(ui, cfg));
        }
        let selected = self.selected.is_some();
        if wide && selected {
            egui::Panel::right("lib-details")
                .resizable(true)
                .default_size((ui.available_width() * 0.34).clamp(280.0, 430.0))
                .size_range(250.0..=ui.available_width() * 0.55)
                .show(ui, |ui| {
                    if ui.small_button("✖").on_hover_text("Close the details (Esc)").clicked() {
                        self.selected = None;
                        self.local.focused = true;
                        ui.memory_mut(|m| m.request_focus(egui::Id::unique(GRID_ID)));
                    }
                    self.details(ui, cfg);
                });
        }
        egui::CentralPanel::default_margins().show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            if !wide && self.local.sources_open {
                // Narrow: the sources take the place of the results.
                self.sources_column(ui, cfg);
            } else if !wide && self.selected.is_some() {
                if ui.button("◀ Back to the results").clicked() {
                    self.selected = None;
                    self.local.focused = true;
                    ui.memory_mut(|m| m.request_focus(egui::Id::unique(GRID_ID)));
                }
                ui.separator();
                self.details(ui, cfg);
            } else {
                self.results(ui, cfg);
            }
        });
    }

    /// The pane is a focus scope: a click in it gives it the keys (the
    /// results grid holds them, one Tab stop), a click elsewhere takes them
    /// away; the pointer need not stay over it. `/` focuses the search;
    /// arrows (Home, End, Page Up/Down) move the focused card; Space opens
    /// its details; Enter plays it; Esc clears the search, else closes the
    /// details.
    fn keys(&mut self, ui: &egui::Ui, cfg: &mut Config) {
        self.update_saved_search(cfg);
        // The open menu owns Escape and arrow keys until it closes.
        if egui::Popup::is_any_open(ui.ctx()) {
            return;
        }
        let search = egui::Id::unique(SEARCH_ID);
        let grid = egui::Id::unique(GRID_ID);
        let (pressed, at) = ui.input(|i| (i.pointer.any_pressed(), i.pointer.interact_pos()));
        if pressed {
            self.local.focused = at.zip(self.local.pane).is_some_and(|(p, r)| r.contains(p));
        }
        let (mut focused, had_keys) = ui.memory(|m| (m.focused(), m.had_focus_last_frame(grid) || m.had_focus_last_frame(search)));
        let ours = focused.is_some_and(|f| f == grid || f == search);
        if focused.is_none() && !pressed {
            // Escape can release a Library widget during this frame. A run releases
            // it before the frame starts: an old click must not take the keys back.
            self.local.focused = had_keys && ui.input(|i| i.key_pressed(egui::Key::Escape));
        }
        let slash = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(t) if t == "/")));
        if !(self.local.focused || ours || (slash && focused.is_none() && ui.ui_contains_pointer())) {
            return;
        }
        if focused.is_none() && self.local.focused {
            ui.memory_mut(|m| m.request_focus(grid));
            focused = Some(grid);
        }
        if focused == Some(grid) {
            let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, escape: true, tab: false };
            ui.memory_mut(|m| m.set_focus_lock_filter(grid, filter));
        }
        let typing = focused == Some(search) || ui.ctx().egui_wants_keyboard_input() && focused != Some(grid);
        if slash && !typing {
            ui.memory_mut(|m| m.request_focus(search));
            // The "/" itself is not typed into the box.
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(t) if t == "/")));
            return;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            if focused == Some(search) {
                if self.query.text.is_empty() {
                    ui.memory_mut(|m| m.request_focus(grid));
                } else {
                    self.query.text.clear();
                    cfg.library.search.clear();
                }
            } else if self.local.sources_open {
                self.local.sources_open = false;
            } else if self.selected.is_some() {
                self.selected = None;
                ui.memory_mut(|m| m.request_focus(grid));
            } else if !self.query.text.is_empty() {
                self.query.text.clear();
                cfg.library.search.clear();
            }
        }
        if typing || focused.is_some_and(|f| f != grid) {
            return;
        }
        let n = self.card_count(cfg);
        if n == 0 {
            return;
        }
        let keys = [
            egui::Key::ArrowRight,
            egui::Key::ArrowLeft,
            egui::Key::ArrowDown,
            egui::Key::ArrowUp,
            egui::Key::Home,
            egui::Key::End,
            egui::Key::PageDown,
            egui::Key::PageUp,
        ];
        let key = ui.input(|i| keys.into_iter().find(|&k| i.key_pressed(k)));
        let space = ui.input(|i| i.key_pressed(egui::Key::Space));
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        if key.is_none() && !space && !enter {
            return;
        }
        let src = self.source();
        let pending = self.local.pending_card.filter(|(seq, _)| src == Source::Online && *seq == self.seq);
        let cur = pending.map(|(_, index)| index).or_else(|| {
            self.local.cursor.as_deref().and_then(|id| self.card_position(cfg, id))
        });
        let view = self.local.positions.get(&src);
        let page_rows = view.map_or(1, |v| v.page_rows);
        let first = view.map_or(0, |v| (v.offset / v.stride).floor() as usize * v.cols).min(n - 1);
        let last = view.map_or(n, |v| v.last);
        // After mouse scrolling, the first arrow picks a visible title instead of jumping back.
        let navigation = key.and_then(|k| {
            if !matches!(k, egui::Key::Home | egui::Key::End) && pending.is_none()
                && cur.is_none_or(|i| !(first..last).contains(&i))
            {
                if matches!(k, egui::Key::PageDown | egui::Key::PageUp) {
                    return grid_step(Some(first), n, self.local.cols, page_rows, k);
                }
                return Some(first);
            }
            grid_step(cur, n, self.local.cols, page_rows, k)
        });
        if let Some(next) = navigation {
            self.local.scroll_to = Some(next);
            self.local.cursor = self.card_id(cfg, next);
            self.local.pending_card = None;
            if let Some(id) = self.local.cursor.clone() {
                if self.selected.is_some() && ui.available_width() >= WIDE {
                    self.select(&id);
                }
            } else if src == Source::Online {
                self.local.pending_card = Some((self.seq, next));
                self.prepare_online_range(cfg, next..next + 1);
            }
        }
        let cursor = self.local.cursor.clone().filter(|_| cur.is_some());
        if space
            && let Some(id) = &cursor
        {
            self.select(id);
        }
        if enter
            && let Some(id) = cursor
        {
            self.select(&id);
            self.play_title(cfg, &id);
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, cfg: &mut Config, wide: bool) {
        let src = self.source();
        let installed = src == Source::Online && self.has_catalogue();
        let before = (self.query.clone(), self.years, self.year_from, self.year_to);
        let chips_before = (self.local.filter, self.local.only_mine, self.local.sort);
        let mut submit = None;
        let width = ui.available_width();
        let single_row = width >= 780.0;
        ui.horizontal(|ui| {
            if !wide {
                ui.toggle_value(&mut self.local.sources_open, "☰ Sources")
                    .on_hover_text("Folders, catalogue, favourites and recent games");
            }
            let hint = match src {
                Source::Online => "Search titles, publishers, authors…",
                Source::Folders => "Search titles, publishers, years…",
                Source::Recent => "Search recently played…",
                Source::Favourites => "Search favourites…",
            };
            let reserve = if single_row && matches!(src, Source::Folders | Source::Online) { 520.0 } else if single_row { 170.0 } else { 0.0 }
                + if src == Source::Online && !installed { 38.0 } else { 0.0 };
            let response = ui.add(egui::TextEdit::singleline(&mut self.query.text)
                .id(egui::Id::unique(SEARCH_ID)).hint_text(hint)
                .desired_width((ui.available_width() - reserve).max(68.0)));
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Search ( / )"));
            if response.changed() {
                cfg.library.search.clone_from(&self.query.text);
                self.selected = None;
                self.local.random = false;
            }
            if src == Source::Online && ((!installed && ui.button("🔍").on_hover_text("Search the catalogue").clicked())
                || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))) {
                submit = Some(false);
            }
            if single_row {
                self.browse_controls(ui, cfg, &mut submit);
            }
        });
        if !single_row {
            wrap_row(ui, |ui| self.browse_controls(ui, cfg, &mut submit));
        }
        if self.local.filters_open && matches!(src, Source::Online | Source::Folders) {
            self.filter_controls(ui, src);
        }
        let after = (self.query.clone(), self.years, self.year_from, self.year_to);
        if before != after || chips_before != (self.local.filter, self.local.only_mine, self.local.sort) {
            self.save_chips(cfg);
        }
        if src == Source::Online {
            let criteria_changed = before.0.machine != self.query.machine || before.0.genre != self.query.genre
                || before.0.only_available != self.query.only_available || before.0.sort != self.query.sort
                || before.1 != self.years || before.2 != self.year_from || before.3 != self.year_to;
            if criteria_changed && (installed || self.page.is_some()) {
                submit = Some(false);
            }
            if installed && self.local.catalogue_text != self.query.text {
                self.local.catalogue_text.clone_from(&self.query.text);
                self.local.search_at = Some(ui.input(|i| i.time) + 0.18);
            }
            if let Some(at) = self.local.search_at {
                let now = ui.input(|i| i.time);
                if now >= at {
                    if installed { submit = Some(false); }
                    self.local.search_at = None;
                } else {
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(at - now));
                }
            } else if installed && self.page.is_none() && !self.searching && self.search_error.is_none() && submit.is_none() {
                submit = Some(false);
            }
        }
        if let Some(random) = submit {
            self.selected = None;
            match src {
                Source::Online => self.search(cfg, 0, random),
                Source::Folders => self.local_random(random),
                _ => {}
            }
        }
    }

    fn filter_controls(&mut self, ui: &mut egui::Ui, src: Source) {
        wrap_row(ui, |ui| match src {
            Source::Online => {
                egui::ComboBox::from_id_salt("lib-machine").selected_text(machine_label(self.query.machine)).show_ui(
                    ui,
                    |ui| {
                        for m in [
                            MachineFilter::Any,
                            MachineFilter::Spectrum48K,
                            MachineFilter::Spectrum128K,
                            MachineFilter::Plus3,
                            MachineFilter::Pentagon,
                        ] {
                            ui.selectable_value(&mut self.query.machine, m, machine_label(m));
                        }
                    },
                );
                egui::ComboBox::from_id_salt("lib-genre")
                    .selected_text(self.query.genre.as_deref().unwrap_or("Any genre"))
                    .truncate()
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.query.genre, None, "Any genre");
                        for g in GENRE_TYPES {
                            ui.selectable_value(&mut self.query.genre, Some(g.to_string()), *g);
                        }
                    });
                ui.toggle_value(&mut self.years, "Years");
                if self.years {
                    ui.add(egui::DragValue::new(&mut self.year_from).range(1980..=2030));
                    ui.label("to");
                    ui.add(egui::DragValue::new(&mut self.year_to).range(1980..=2030));
                }
                ui.toggle_value(&mut self.query.only_available, "Free to download")
                    .on_hover_text("Only titles whose owners allow downloads");
                ui.toggle_value(&mut self.local.only_mine, "In my folders")
                    .on_hover_text("Only titles that are also in your folders");
                if (self.query.machine != MachineFilter::Any || self.query.genre.is_some() || self.years ||
                    self.query.only_available || self.local.only_mine) && ui.small_button("Clear filters").clicked() {
                    self.query.machine = MachineFilter::Any;
                    self.query.genre = None;
                    self.years = false;
                    self.query.only_available = false;
                    self.local.only_mine = false;
                }
            }
            _ => {
                let f = &mut self.local.filter;
                ui.toggle_value(&mut f.m48, "48K");
                ui.toggle_value(&mut f.m128, "128K");
                ui.separator();
                ui.toggle_value(&mut f.tapes, "Tapes");
                ui.toggle_value(&mut f.snapshots, "Snapshots");
                ui.toggle_value(&mut f.disks, "Disks");
                if *f != LocalFilter::default() && ui.small_button("✖ Clear").on_hover_text("Show everything").clicked() {
                    *f = LocalFilter::default();
                }
            }
        });
    }

    fn browse_controls(&mut self, ui: &mut egui::Ui, cfg: &mut Config, submit: &mut Option<bool>) {
        let src = self.source();
        if matches!(src, Source::Online | Source::Folders) {
            let f = self.local.filter;
            let active = if src == Source::Online {
                [self.query.machine != MachineFilter::Any, self.query.genre.is_some(), self.years,
                 self.query.only_available, self.local.only_mine].into_iter().filter(|&x| x).count()
            } else {
                [f.m48, f.m128, f.tapes, f.snapshots, f.disks].into_iter().filter(|&x| x).count()
            };
            let label = if active == 0 { "Filters".to_owned() } else { format!("Filters ({active})") };
            ui.toggle_value(&mut self.local.filters_open, label).on_hover_text("Show or hide filters");
            if src == Source::Online {
                egui::ComboBox::from_id_salt("lib-sort").selected_text(sort_label(self.query.sort)).show_ui(ui, |ui| {
                    for sort in [Sort::Relevance, Sort::Title, Sort::Year, Sort::YearNewest, Sort::Score] {
                        ui.selectable_value(&mut self.query.sort, sort, sort_label(sort));
                    }
                });
            } else {
                egui::ComboBox::from_id_salt("lib-local-sort").selected_text(self.local.sort.label()).show_ui(ui, |ui| {
                    for sort in super::local::LocalSort::ALL {
                        ui.selectable_value(&mut self.local.sort, sort, sort.label());
                    }
                });
            }
        }
        ui.selectable_value(&mut cfg.library.list_view, false, "Grid").on_hover_text("Browse screenshots");
        ui.selectable_value(&mut cfg.library.list_view, true, "List").on_hover_text("Browse compact rows");
        crate::ui::settings_menu_button(ui, "Display", |ui| {
            use crate::config::ThumbPicture;
            ui.checkbox(&mut cfg.library.thumbnails, "Show pictures");
            ui.label("Card picture");
            ui.selectable_value(&mut cfg.library.thumbnail_picture, ThumbPicture::Screen, "Loading screens");
            ui.selectable_value(&mut cfg.library.thumbnail_picture, ThumbPicture::Cover, "Covers");
            ui.label("Card size");
            ui.add(egui::Slider::new(&mut cfg.library.card_scale, 0.5..=2.0).step_by(0.25).show_value(false));
        });
        if matches!(src, Source::Online | Source::Folders) {
            let random = if src == Source::Online { self.random } else { self.local.random };
            if random {
                if ui.button("Browse all").on_hover_text("Return to the full results").clicked() {
                    *submit = Some(false);
                }
            } else if ui.button("🎲 Surprise me").on_hover_text("Browse a random selection").clicked() {
                *submit = Some(true);
            }
        }
    }

    fn sources_column(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        let src = self.source();
        egui::ScrollArea::vertical().id_salt("lib-sources-scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.label(RichText::new("MY FOLDERS").small().weak());
            let all = format!("📁 All my folders  {}", super::local::thousands(self.local.titles_len()));
            if ui
                .selectable_label(src == Source::Folders && self.local.only_folder.is_none(), all)
                .clicked()
            {
                self.browse_folder(cfg, None);
            }
            self.folder_rows(ui, cfg);
            if ui.button("➕ Add folder…").on_hover_text("A folder of games: its subfolders are included").clicked() {
                self.out.push(super::Action::LibraryAddFolder);
            }
            ui.add_space(8.0);
            ui.label(RichText::new("CATALOGUE").small().weak());
            if ui.selectable_label(src == Source::Online, "📚 Catalogue").clicked() {
                self.set_source(cfg, Source::Online);
            }
            self.catalogue_source_note(ui, cfg);
            crate::ui::settings_menu_button(ui, "Catalogue settings", |ui| {
                ui.set_width((ui.ctx().content_rect().width() - 48.0).clamp(180.0, 370.0));
                ui.checkbox(&mut cfg.library.offline, "Offline").on_hover_text("Use only files on this computer");
                self.catalogue_bar(ui, cfg);
            });
            ui.add_space(8.0);
            ui.label(RichText::new("MINE").small().weak());
            if ui
                .selectable_label(src == Source::Favourites, format!("★ Favourites  {}", cfg.library.favourites.len()))
                .clicked()
            {
                self.set_source(cfg, Source::Favourites);
            }
            if ui.selectable_label(src == Source::Recent, format!("🕘 Recent  {}", cfg.library.recent.len())).clicked() {
                self.set_source(cfg, Source::Recent);
            }
        });
    }

    fn results(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        let src = self.source();
        let browsing_remote = src == Source::Online && (self.page.is_some() || self.searching || self.search_error.is_some());
        if cfg.library.folders.is_empty() && !self.has_catalogue() && !browsing_remote
            && !matches!(src, Source::Favourites | Source::Recent)
        {
            self.request_card_screens(cfg, 0..0);
            self.first_run(ui, cfg);
            return;
        }
        self.update_saved_search(cfg);
        if src == Source::Online {
            self.catalogue_notice(ui, cfg);
            if cfg.library.offline && !self.has_catalogue() && self.search_error.is_none() {
                let text = "You're offline. Your folders and anything already downloaded still work.";
                if banner(ui, false, text, None, Some("Go online")) {
                    cfg.library.offline = false;
                }
            }
            if let Some((text, full)) = self.search_error.clone()
                && banner(ui, true, &text, Some(&full), Some("Try again"))
            {
                self.retry_online(cfg);
            }
            self.update_online_filter();
            if self.online_count() == 0 {
                self.prepare_online_range(cfg, 0..0);
            }
        }
        let n = self.card_count(cfg);
        if n == 0 {
            self.request_card_screens(cfg, 0..0);
            if src == Source::Online && self.searching {
                ui.horizontal(|ui| { ui.spinner(); ui.label("Searching…"); });
            } else if src != Source::Online || self.search_error.is_none() {
                self.no_results(ui, cfg);
            }
            return;
        }

        let aspect = pixel_aspect(cfg);
        let gap = 8.0;
        let mut bar = egui::style::ScrollStyle::solid();
        bar.kinetic.rubber_band = false;
        ui.spacing_mut().scroll = bar;
        let room = (ui.available_width() - bar.allocated_width()).max(1.0);
        let preferred_width = 256.0 * aspect * cfg.library.card_scale.clamp(0.5, 2.0) + 12.0;
        let cols = if cfg.library.list_view { 1 } else { ((room + gap) / (preferred_width + gap)).round().max(1.0) as usize };
        let card_w = ((room + gap) / cols as f32 - gap).floor().max(12.0);
        let pic_w = (card_w - 12.0).max(1.0);
        let pic = egui::vec2(pic_w, (pic_w * 192.0 / (256.0 * aspect)).round());
        let row_h = if cfg.library.list_view { 54.0 } else { pic.y + 66.0 };
        let stride = row_h + gap;
        let rows = n.div_ceil(cols);
        let order = match src {
            Source::Online => egui::Id::unique(("library-catalogue-order", self.seq, self.local.only_mine)),
            Source::Folders => egui::Id::unique(("library-folder-order", self.local.folder_order)),
            Source::Favourites | Source::Recent => egui::Id::unique(("library-saved-order", self.query.text.trim())),
        };
        let old = self.local.positions.get(&src).copied();
        self.local.cols = cols;
        let mut offset = old.map_or(0.0, |v| v.offset);
        if let Some(old) = old {
            if old.order != order {
                offset = 0.0;
                self.local.cursor = None;
                self.local.pending_card = None;
                self.local.scroll_to = None;
            } else if old.cols != cols || old.stride != stride {
                // Reflow around the same title when a dock or the inspector is resized.
                let top_row = old.offset / old.stride;
                let first = (top_row.floor() as usize).saturating_mul(old.cols);
                offset = (first / cols) as f32 * stride + top_row.fract() * stride;
                if let Some(i) = self.selected.as_deref().and_then(|id| self.card_position(cfg, id))
                    && (first..first + old.page_rows.saturating_add(1) * old.cols).contains(&i)
                {
                    self.local.scroll_to = Some(i);
                }
            }
        }

        // Paint the visible range after the scroll area has handled wheel/scrollbar input.
        let (count_rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), Sense::hover());
        let viewport_h = ui.available_height().max(1.0);
        if let Some(i) = self.local.scroll_to.take() {
            let y = (i / cols) as f32 * stride;
            if y < offset || y + row_h > offset + viewport_h {
                offset = (y - (viewport_h - row_h).max(0.0) * 0.35).max(0.0);
            }
        }

        let grid_id = egui::Id::unique(GRID_ID);
        let grid = ui.interact(ui.available_rect_before_wrap(), grid_id, Sense::FOCUSABLE);
        grid.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Grid, true, format!("Results: {n} titles")));
        let has_keys = grid.has_focus();
        let mut clicked = None;
        let mut play = None;
        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
        let scroll = egui::ScrollArea::vertical().id_salt(("lib-cards", src.id()))
            .auto_shrink([false, false]).vertical_scroll_offset(offset);
        let out = scroll.show_rows(ui, row_h, rows, |ui, range| {
            let indices = (range.start * cols).min(n)..(range.end * cols).min(n);
            if src == Source::Online {
                self.prepare_online_range(cfg, indices.clone());
            }
            for r in range {
                ui.horizontal(|ui| {
                    for i in r * cols..((r + 1) * cols).min(n) {
                        let Some(card) = self.card(cfg, i) else {
                            // Preserve a remote hit's place while its title and picture arrive.
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(card_w, row_h), Sense::hover());
                            ui.painter().rect_filled(rect, 5.0, ui.visuals().faint_bg_color);
                            continue;
                        };
                        let focus = has_keys && self.local.cursor.as_deref() == Some(&card.id);
                        let (click, p) = if cfg.library.list_view {
                            self.list_row(ui, &card, row_h, focus, aspect)
                        } else {
                            self.card_ui(ui, &card, pic, focus, aspect)
                        };
                        if click {
                            clicked = Some(card.id.clone());
                        }
                        if p {
                            play = Some(card.id);
                        }
                    }
                });
            }
            self.request_card_screens(cfg, indices);
        });

        let offset = out.state.clamped_offset().y;
        let height = out.inner_rect.height().max(1.0);
        let first = (((offset + gap) / stride).floor() as usize * cols + 1).min(n);
        let last = (((offset + height) / stride).ceil() as usize * cols).min(n);
        self.local.positions.insert(src, super::local::GridPosition {
            order, cols, stride, offset, page_rows: (height / stride).floor().max(1.0) as usize, last,
        });
        let thousands = super::local::thousands;
        let count = if n == 1 {
            "1 title".to_string()
        } else if src == Source::Online && !self.random && !self.local.only_mine && self.online_total() > n {
            format!("{}–{} of {} titles · first {} available", thousands(first), thousands(last), thousands(self.online_total()), thousands(n))
        } else {
            format!("{}–{} of {} titles", thousands(first), thousands(last), thousands(n))
        };
        let label = galley(ui, &count, 12.0, ui.visuals().text_color(), count_rect.width(), 1);
        ui.painter().galley(count_rect.left_center() - egui::vec2(0.0, label.size().y / 2.0), label, ui.visuals().text_color());

        if let Some((seq, i)) = self.local.pending_card && src == Source::Online && seq == self.seq
            && let Some(id) = self.online_id(i)
        {
            self.local.pending_card = None;
            self.local.cursor = Some(id.clone());
            if self.selected.is_some() && self.local.pane.is_some_and(|p| p.width() >= WIDE) {
                self.select(&id);
            }
        }
        if let Some(id) = play.as_ref().or(clicked.as_ref()) {
            ui.memory_mut(|m| m.request_focus(grid_id));
            self.local.focused = true;
            self.local.pending_card = None;
            self.local.cursor = Some(id.clone());
            self.select(id);
        }
        if let Some(id) = play {
            self.play_title(cfg, &id);
        }
    }

    /// Nothing to show: say why, kindly, and offer a way on.
    fn no_results(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        let src = self.source();
        let text = self.query.text.trim().to_string();
        let filtered = match src {
            Source::Online => {
                self.query.machine != MachineFilter::Any
                    || self.query.genre.is_some()
                    || self.years
                    || self.query.only_available
                    || self.local.only_mine
            }
            _ => self.local.filter != LocalFilter::default() || self.local.only_folder.is_some(),
        };
        let (head, sub) = match src {
            Source::Folders if self.local.titles_len() == 0 => {
                if self.local_busy() {
                    ("Reading your folders…", "The first look takes a moment; next time it is instant.".to_string())
                } else {
                    ("No games found in your folders yet.", "Ferrite looks for tapes, snapshots and disks, zips too.".into())
                }
            }
            Source::Online if self.page.is_none() && !self.searching => {
                ("Find a game", "Type a title and press Enter, or try Surprise me.".into())
            }
            Source::Online if self.searching => return,
            Source::Favourites if !text.is_empty() && !cfg.library.favourites.is_empty() =>
                ("No matching favourites", format!("No saved title matches “{text}”.")),
            Source::Recent if !text.is_empty() && !cfg.library.recent.is_empty() =>
                ("No matching recent games", format!("No recently played title matches “{text}”.")),
            Source::Favourites => ("No favourites yet", "Open a game and press ☆ to keep it here.".into()),
            Source::Recent => ("Nothing played yet", "Games you play show up here.".into()),
            _ if text.is_empty() => ("Nothing matches these filters.", "Try removing a filter.".into()),
            _ => ("No matches", format!("Nothing matches “{text}”. Try fewer words, or one of these:")),
        };
        ui.add_space(18.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(head).size(16.0).strong());
            ui.label(RichText::new(sub).weak());
            ui.add_space(6.0);
        });
        if matches!(src, Source::Favourites | Source::Recent) && !text.is_empty()
            && ui.button("Clear the search").clicked() {
            self.query.text.clear();
            cfg.library.search.clear();
        }
        if matches!(src, Source::Favourites | Source::Recent) || (src == Source::Online && self.page.is_none()) {
            return;
        }
        // Near matches: titles with any of the words.
        let near: Vec<(String, String)> = if src == Source::Folders && !text.is_empty() {
            self.local.near_matches(&text, 6)
        } else {
            Vec::new()
        };
        let mut pick = None;
        wrap_row(ui, |ui| {
            if !text.is_empty() && ui.button("✖ Clear the search").clicked() {
                self.query.text.clear();
                cfg.library.search.clear();
                if src == Source::Online {
                    self.page = None;
                }
            }
            if filtered && ui.button("Remove the filters").clicked() {
                self.local.filter = LocalFilter::default();
                self.local.only_folder = None;
                self.local.only_mine = false;
                self.query.machine = MachineFilter::Any;
                self.query.genre = None;
                self.query.only_available = false;
                self.years = false;
                self.save_chips(cfg);
                if src == Source::Online {
                    self.search(cfg, 0, false);
                }
            }
            if src == Source::Folders && !text.is_empty() && ui.button("Search the catalogue").clicked() {
                self.set_source(cfg, Source::Online);
                self.search(cfg, 0, false);
            }
            for (id, title) in &near {
                if ui.button(title).on_hover_text("A near match").clicked() {
                    pick = Some(id.clone());
                }
            }
        });
        if let Some(id) = pick {
            self.local.cursor = Some(id.clone());
            self.select(&id);
        }
    }

    /// The card's picture, faded in as it arrives, or the placeholder.
    fn paint_picture(&self, ui: &egui::Ui, area: egui::Rect, id: &str, title: &str, aspect: f32) {
        let Some(tex) = self.card_picture(id) else {
            placeholder(ui, area, title);
            return;
        };
        let now = ui.input(|i| i.time);
        let fade = self.local.fade(id, now);
        if fade < 1.0 {
            placeholder(ui, area, title);
            ui.ctx().request_repaint();
        } else {
            ui.painter().rect_filled(area, 3.0, Color32::BLACK);
        }
        let size = tex.size_vec2();
        let r = picture_rect(area, size, is_screen_size(size), aspect, ui.ctx().pixels_per_point());
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter().image(tex.id(), r, uv, Color32::WHITE.gamma_multiply(fade));
    }

    /// A card: the picture, the title, year and publisher, badges; on
    /// hover it lifts and shows ▶ Play. (clicked, play clicked)
    fn card_ui(&mut self, ui: &mut egui::Ui, c: &Card, pic: Vec2, focus: bool, aspect: f32) -> (bool, bool) {
        let size = egui::vec2(pic.x + 12.0, pic.y + 12.0 + 54.0);
        // Clicks, no Tab stop of its own: the grid is the Tab stop.
        let (rect, resp) = ui.allocate_exact_size(size, Sense::CLICK);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} ({})", c.title, c.sub)));
        if !ui.is_rect_visible(rect) {
            return (false, false);
        }
        let selected = self.selected.as_deref() == Some(&c.id);
        // (Over the ▶ Play button too, which sits on top of the card.)
        let hovered = ui.rect_contains_pointer(rect);
        let rect = if hovered { rect.translate(egui::vec2(0.0, -2.0)) } else { rect };
        let v = ui.visuals();
        if hovered {
            ui.painter().rect_filled(rect.translate(egui::vec2(0.0, 3.0)), 6.0, Color32::from_black_alpha(60));
        }
        let fill = if selected { v.selection.bg_fill.gamma_multiply(0.45) } else { v.faint_bg_color };
        ui.painter().rect_filled(rect, 6.0, fill);
        if hovered || selected || focus {
            let stroke = if focus {
                egui::Stroke::new(2.0, v.selection.stroke.color)
            } else if selected {
                v.selection.stroke
            } else {
                v.widgets.hovered.bg_stroke
            };
            ui.painter().rect_stroke(rect, 6.0, stroke, egui::StrokeKind::Inside);
        }
        let pic_rect = egui::Rect::from_min_size(rect.min + egui::vec2(6.0, 6.0), pic);
        self.paint_picture(ui, pic_rect, &c.id, &c.title, aspect);
        // Badges over the picture's bottom edge.
        let mut x = pic_rect.left() + 4.0;
        let y = pic_rect.bottom() - 18.0;
        let right = pic_rect.right() - 2.0;
        if c.local {
            x += badge_upto(ui, egui::pos2(x, y), "Your file", Color32::from_rgb(30, 120, 60), right);
        }
        for b in &c.badges {
            x += badge_upto(ui, egui::pos2(x, y), b, Color32::from_rgba_unmultiplied(20, 20, 40, 210), right);
        }
        if c.refused {
            badge_upto(ui, egui::pos2(x, y), "Not downloadable", Color32::from_rgb(140, 70, 20), right);
        }
        let text_w = pic.x;
        let t = galley(ui, &c.title, 13.5, v.strong_text_color(), text_w, 2);
        let th = t.size().y;
        ui.painter().galley(egui::pos2(pic_rect.left(), pic_rect.bottom() + 5.0), t, v.strong_text_color());
        let s = galley(ui, &c.sub, 11.0, v.weak_text_color(), text_w, 1);
        ui.painter().galley(egui::pos2(pic_rect.left(), pic_rect.bottom() + 7.0 + th), s, v.weak_text_color());
        let mut play = false;
        if (hovered || focus) && (c.local || !c.refused) {
            let b = egui::Rect::from_center_size(pic_rect.center(), egui::vec2(84.0, 30.0));
            play = play_button(ui, b, &c.id);
        }
        (resp.clicked() && !play, play)
    }

    /// The list view: a small picture, then the facts in columns.
    fn list_row(&mut self, ui: &mut egui::Ui, c: &Card, h: f32, focus: bool, aspect: f32) -> (bool, bool) {
        let w = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), Sense::CLICK);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, c.title.clone()));
        if !ui.is_rect_visible(rect) {
            return (false, false);
        }
        let v = ui.visuals();
        let selected = self.selected.as_deref() == Some(&c.id);
        let hovered = ui.rect_contains_pointer(rect);
        if selected {
            ui.painter().rect_filled(rect, 4.0, v.selection.bg_fill.gamma_multiply(0.45));
        } else if hovered {
            ui.painter().rect_filled(rect, 4.0, v.faint_bg_color);
        }
        if focus {
            ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(2.0, v.selection.stroke.color), egui::StrokeKind::Inside);
        }
        let pic = egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 3.0), egui::vec2(64.0, 48.0));
        self.paint_picture(ui, pic, &c.id, &c.title, aspect);
        let play_w = if (hovered || focus) && (c.local || !c.refused) { 90.0 } else { 0.0 };
        let x0 = pic.right() + 10.0;
        let room = (rect.right() - x0 - play_w - 6.0).max(40.0);
        // Title and year/publisher; the badges when there is room.
        let text_w = if room > 320.0 { room * 0.6 } else { room };
        let t = galley(ui, &c.title, 13.5, v.strong_text_color(), text_w, 1);
        ui.painter().galley(egui::pos2(x0, rect.top() + 8.0), t, v.strong_text_color());
        let s = galley(ui, &c.sub, 11.5, v.weak_text_color(), text_w, 1);
        ui.painter().galley(egui::pos2(x0, rect.top() + 28.0), s, v.weak_text_color());
        if room > 320.0 {
            let mut bx = x0 + text_w + 10.0;
            let right = x0 + room;
            if c.local {
                bx += badge_upto(ui, egui::pos2(bx, rect.top() + 18.0), "Your file", Color32::from_rgb(30, 120, 60), right);
            }
            for b in &c.badges {
                bx += badge_upto(ui, egui::pos2(bx, rect.top() + 18.0), b, Color32::from_rgba_unmultiplied(20, 20, 40, 210), right);
            }
        }
        let mut play = false;
        if play_w > 0.0 {
            let b = egui::Rect::from_min_size(egui::pos2(rect.right() - 90.0, rect.top() + 12.0), egui::vec2(80.0, 28.0));
            play = play_button(ui, b, &c.id);
        }
        (resp.clicked() && !play, play)
    }

    /// No folders and no catalogue: two friendly cards, side by side when
    /// there is room, else one above the other.
    fn first_run(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        egui::ScrollArea::vertical().id_salt("lib-first-run").auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            ui.add_space(16.0);
            ui.vertical_centered(|ui| {
                ui.heading("Welcome to the Library");
                ui.label(RichText::new("Bring your own games, or get the catalogue of everything published.").weak());
            });
            ui.add_space(12.0);
            let avail = ui.available_width() - 4.0;
            // A card's frame adds its margin (14) and stroke on each side.
            let frame = 30.0;
            let side = avail >= 2.0 * (260.0 + frame) + 12.0;
            let w = if side { ((avail - 12.0) / 2.0 - frame).min(360.0) } else { (avail - frame).min(480.0) };
            let folder_card = |this: &mut Self, ui: &mut egui::Ui| {
                egui::Frame::group(ui.style()).inner_margin(14.0).corner_radius(8.0).show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.label(RichText::new("📁 Add a folder of your games").strong().size(16.0));
                        ui.label(
                            "Ferrite finds the tapes, snapshots and disks in it (zips too), groups the versions \
                             of each game and runs visible titles silently to capture a preview.",
                        );
                        ui.add_space(6.0);
                        if ui.button(RichText::new("➕ Add a folder…").strong()).clicked() {
                            this.out.push(super::Action::LibraryAddFolder);
                        }
                    });
                });
            };
            let catalogue_card = |this: &mut Self, ui: &mut egui::Ui, cfg: &mut Config| {
                egui::Frame::group(ui.style()).inner_margin(14.0).corner_radius(8.0).show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        this.catalogue_first_run_card(ui, cfg);
                    });
                });
            };
            if side {
                ui.horizontal_top(|ui| {
                    ui.add_space(((avail - 2.0 * (w + frame) - 12.0) / 2.0).max(0.0));
                    folder_card(self, ui);
                    ui.add_space(4.0);
                    catalogue_card(self, ui, cfg);
                });
            } else {
                ui.vertical_centered(|ui| {
                    folder_card(self, ui);
                    ui.add_space(8.0);
                    catalogue_card(self, ui, cfg);
                });
            }
        });
    }

    pub(super) fn card_count(&self, cfg: &Config) -> usize {
        match self.source() {
            Source::Folders => self.local.hits.len(),
            Source::Online => self.online_count(),
            Source::Favourites | Source::Recent => self.saved_count(cfg),
        }
    }

    pub(super) fn card_id(&self, cfg: &Config, i: usize) -> Option<String> {
        match self.source() {
            Source::Folders => self.local.hits.get(i).and_then(|&t| self.local.title_at(t)).map(|t| t.id.clone()),
            Source::Online => self.online_id(i),
            Source::Favourites | Source::Recent => self.saved_item(cfg, i).map(|x| x.id.clone()),
        }
    }

    fn card_position(&self, cfg: &Config, id: &str) -> Option<usize> {
        match self.source() {
            Source::Online => self.online_position(id),
            Source::Folders => self.local.hits.iter().position(|&i| self.local.title_at(i).is_some_and(|t| t.id == id)),
            Source::Favourites | Source::Recent => (0..self.saved_count(cfg)).find(|&i| self.saved_item(cfg, i).is_some_and(|x| x.id == id)),
        }
    }

    fn card(&self, cfg: &Config, i: usize) -> Option<Card> {
        match self.source() {
            Source::Folders => self.local.hits.get(i).and_then(|&t| self.local.title_at(t)).map(super::local::card_of_title),
            Source::Online => {
                let h = self.online_hit(i)?;
                let mut badges = Vec::new();
                if let Some(m) = &h.machine_type {
                    for k in ["128K", "48K", "16K", "+3", "+2", "Pentagon"] {
                        if m.contains(k) {
                            badges.push(k.to_string());
                            break;
                        }
                    }
                }
                let mut sub = h.year.map(|y| y.to_string()).unwrap_or_default();
                if !h.publishers.is_empty() {
                    if !sub.is_empty() {
                        sub += " · ";
                    }
                    sub += &h.publishers.join(", ");
                }
                Some(Card {
                    id: h.id.clone(),
                    title: h.title.clone(),
                    sub,
                    badges,
                    local: self.local.has_title(&h.title),
                    refused: !h.is_distributable(),
                })
            }
            Source::Favourites | Source::Recent => {
                let it = self.saved_item(cfg, i)?;
                if let Some(t) = self.local.title(&it.id) {
                    return Some(super::local::card_of_title(t));
                }
                let mut sub = it.year.map(|y| y.to_string()).unwrap_or_default();
                if !it.publisher.is_empty() {
                    if !sub.is_empty() {
                        sub += " · ";
                    }
                    sub += &it.publisher;
                }
                Some(Card {
                    id: it.id.clone(),
                    title: it.title.clone(),
                    sub,
                    badges: Vec::new(),
                    local: it.id.starts_with("local:"),
                    refused: false,
                })
            }
        }
    }

    /// Play a title: a folder title opens its best file; a catalogue
    /// title plays once its details are in.
    fn play_title(&mut self, cfg: &mut Config, id: &str) {
        if id.starts_with("local:") {
            if let Some(t) = self.local.title(id).cloned() {
                let best = t.best().clone();
                self.play_local(cfg, &t, &best);
            }
        } else {
            self.play_catalogue(cfg, id);
        }
    }

    /// Keep progress, errors and first-time setup visible while browsing.
    fn catalogue_notice(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        if self.svc.as_ref().is_some_and(|svc| {
            let state = svc.catalogue_state();
            state.info.is_none() || state.job.is_some() || state.error.is_some()
        }) {
            self.catalogue_bar(ui, cfg);
        }
    }

    /// Date or progress below the Catalogue source.
    fn catalogue_source_note(&mut self, ui: &mut egui::Ui, _cfg: &Config) {
        self.zxdb_source_note(ui);
    }

    /// The first-run card of the catalogue.
    fn catalogue_first_run_card(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        self.zxdb_first_run_card(ui, cfg);
        if self.source() != Source::Online && ui.small_button("Show the catalogue source").clicked() {
            self.set_source(cfg, Source::Online);
        }
    }

    /// The picture of a card (a Spectrum screen; the catalogue may choose
    /// a cover here).
    fn card_picture(&self, id: &str) -> Option<egui::TextureHandle> {
        // A folder title matched to the catalogue shows its cover when the
        // cards show covers (once the cover is in).
        if self.image_settings.is_some_and(|(_, p)| p == crate::config::ThumbPicture::Cover)
            && let Some(zid) = self.local.title(id).and_then(|t| t.zxdb_id())
            && let Some(Ok(t)) = self.covers.get(&(zid.to_string(), super::lib::CoverSide::Front))
        {
            return Some(t.clone());
        }
        self.thumbs
            .get(id)
            .and_then(|t| t.clone())
            .or_else(|| self.screens.get(&(id.to_string(), super::ScreenKind::Loading)).and_then(|t| t.as_ref().ok().cloned()))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn initials_of_titles() {
        assert_eq!(super::initials("The Hobbit"), "H");
        assert_eq!(super::initials("Manic Miner"), "MM");
        assert_eq!(super::initials("Jet Set Willy"), "JS");
        assert_eq!(super::initials("3D Deathchase"), "3D");
    }
}
