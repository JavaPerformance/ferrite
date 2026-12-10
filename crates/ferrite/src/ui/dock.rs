//! The studio's docks: tab strips at the left, right and bottom of the
//! picture. Every tool is a tab; tabs are dragged between the docks and
//! reordered, closed (✕, middle click) and opened again from the menus.
//! A dock is resized by its inner edge and folds to a slim rail (its ⏴ /
//! ⏵ / ⏷ button, or a double-click on the edge); clicking a tab on the
//! rail opens it again.
//!
//! The layout itself (`LayoutCfg`: tabs per dock, the active one, sizes,
//! open or folded, the mode) lives in the settings and is saved with them.

use std::collections::HashMap;

use egui::{Align2, Color32, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};

use crate::config::{DockSide, LayoutCfg, TabId, UiMode};

/// Height of a tab strip (points).
pub const STRIP: f32 = 28.0;
/// Height of the Spectrum picture's strip while it is folded.
pub const PICTURE_STRIP: f32 = 34.0;
/// The bottom dock's share of the window at most (unless the picture is
/// folded: then all of it but the strip).
const BOTTOM_SHARE: f32 = 0.70;
/// The bottom dock's "full height" button (on / back).
pub const FULL_HEIGHT_ON: &str = "⏫";
pub const FULL_HEIGHT_OFF: &str = "⏬";
/// Width of a folded side dock.
const RAIL: f32 = 30.0;
/// Space between the dock's edge and a tab's contents.
const MARGIN: f32 = 8.0;

/// What the docks know about a tab.
pub struct TabInfo {
    pub title: &'static str,
    pub icon: &'static str,
    /// Where it opens the first time.
    pub home: DockSide,
    /// Form-like contents that scroll as a whole (the others size
    /// themselves to the dock and scroll inside).
    pub scroll: bool,
    /// Reopened at start when it was open at exit.
    pub restore: bool,
}

impl TabId {
    pub const MUSIC_VIEWS: [TabId; 12] = [
        Self::Tracker, Self::PianoRoll, Self::Piano, Self::Machines, Self::Scopes, Self::Samples,
        Self::Ornaments, Self::BeeperEffects, Self::MusicExport, Self::Cues, Self::Composer, Self::SignalMonitors,
    ];
    pub const GRAPHICS_VIEWS: [TabId; 5] = [Self::ImageConverter, Self::Sprites, Self::AssetEditor, Self::Tiles, Self::Font];

    pub fn is_creative_view(self) -> bool { Self::MUSIC_VIEWS.contains(&self) || Self::GRAPHICS_VIEWS.contains(&self) }

    pub fn all() -> impl Iterator<Item = TabId> {
        Self::TOOLS.into_iter().chain(Self::MUSIC_VIEWS).chain(Self::GRAPHICS_VIEWS)
    }

    const TOOLS: [TabId; 37] = [
        TabId::Project,
        TabId::Output,
        TabId::Library,
        TabId::Instructions,
        TabId::Designer,
        TabId::Assembler,
        TabId::Controls,
        TabId::Debugger,
        TabId::Memory,
        TabId::Trace,
        TabId::Profiler,
        TabId::Graphics,
        TabId::SoundChip,
        TabId::Budget,
        TabId::Source,
        TabId::Studio,
        TabId::Export,
        TabId::SpriteImport,
        TabId::Music,
        TabId::Tape,
        TabId::Cheats,
        TabId::Netplay,
        TabId::Divmmc,
        TabId::Beta,
        TabId::If1,
        TabId::Printer,
        TabId::Stats,
        TabId::Keys,
        TabId::Messages,
        TabId::About,
        TabId::Hardware,
        TabId::History,
        TabId::Learn,
        TabId::ThreeWays,
        TabId::Settings,
        TabId::Playtest,
        TabId::MemBudget,
    ];

    pub fn info(self) -> TabInfo {
        use DockSide::{Bottom, Left, Right};
        let t = |title, icon, home, scroll, restore| TabInfo { title, icon, home, scroll, restore };
        match self {
            TabId::Project => t("Project", "📁", Left, true, true),
            TabId::Output => t("Build output", "📋", Bottom, true, true),
            TabId::Library => t("Library", "📚", Bottom, false, true),
            TabId::Instructions => t("Instructions", "📄", Right, false, false),
            TabId::Designer => t("AI designer", "✨", Right, false, true),
            TabId::Assembler => t("Editor", "📝", Right, false, true),
            TabId::Controls => t("Controls", "🎮", Left, true, true),
            TabId::Debugger => t("Debugger", "🐞", Bottom, false, true),
            TabId::Memory => t("Memory", "💾", Bottom, false, true),
            TabId::Trace => t("Trace", "📜", Bottom, false, true),
            TabId::Profiler => t("Profiler", "⏱", Bottom, false, true),
            TabId::Graphics => t("Memory graphics", "🔍", Right, true, true),
            TabId::SoundChip => t("AY registers", "🔊", Bottom, true, true),
            TabId::Budget => t("Frame budget", "📊", Bottom, true, true),
            TabId::Source => t("Source", "📄", Bottom, false, true),
            TabId::Studio => t("Graphics workspace", "🎨", Bottom, false, true),
            TabId::Export => t("Export", "📤", Right, true, false),
            TabId::SpriteImport => t("Import sprites", "📥", Right, true, false),
            TabId::Music => t("Music workspace", "🎵", Bottom, false, true),
            TabId::Tracker => t("Tracker", "🎹", Bottom, false, true),
            TabId::PianoRoll => t("Piano roll", "♫", Bottom, false, true),
            TabId::Piano => t("Piano", "🎹", Bottom, false, true),
            TabId::Machines => t("Machines", "🔊", Right, false, true),
            TabId::Scopes => t("Scopes", "📊", Right, false, true),
            TabId::Samples => t("Samples", "♫", Bottom, false, true),
            TabId::Ornaments => t("Ornaments", "♫", Bottom, false, true),
            TabId::BeeperEffects => t("Beeper effects", "🔊", Bottom, false, true),
            TabId::MusicExport => t("Music export", "📝", Right, false, true),
            TabId::Cues => t("Cues", "♫", Left, false, true),
            TabId::Composer => t("Co-composer", "♫", Right, true, true),
            TabId::SignalMonitors => t("Signal monitors", "📊", Right, true, true),
            TabId::ImageConverter => t("Image converter", "🖼", Bottom, false, true),
            TabId::Sprites => t("Sprites", "👾", Bottom, false, true),
            TabId::AssetEditor => t("Asset editor", "🎨", Bottom, false, true),
            TabId::Tiles => t("Tiles", "🗺", Bottom, false, true),
            TabId::Font => t("Font", "🔤", Bottom, false, true),
            TabId::Tape => t("Tape", "📼", Left, true, true),
            TabId::Cheats => t("Cheats", "🎯", Left, true, true),
            TabId::Netplay => t("Netplay", "🌐", Left, true, false),
            TabId::Divmmc => t("DivMMC", "💽", Left, true, true),
            TabId::Beta => t("Beta 128", "💿", Left, true, true),
            TabId::If1 => t("Interface 1", "🔌", Left, true, true),
            TabId::Printer => t("Printer", "🖶", Right, true, true),
            TabId::Stats => t("Statistics", "📈", Bottom, true, true),
            TabId::Keys => t("Keyboard shortcuts", "⌨", Left, true, true),
            TabId::Messages => t("Messages", "💬", Bottom, false, false),
            TabId::About => t("Help", "ℹ", Right, true, false),
            TabId::Hardware => t("Hardware", "🔧", Left, true, true),
            TabId::History => t("Time travel", "⏪", Bottom, true, true),
            TabId::Learn => t("Learn", "🎓", Left, false, true),
            TabId::ThreeWays => t("One line, three ways", "⚖", Bottom, false, true),
            TabId::Settings => t("Settings", "⚙", Right, false, false),
            TabId::Playtest => t("Playtest", "👾", Bottom, false, true),
            TabId::MemBudget => t("Memory budget", "🗺", Bottom, false, true),
            TabId::Unknown => t("?", "?", Left, true, false),
        }
    }

    /// Built into this binary (the library and the AI designer are cargo
    /// features).
    pub fn available(self) -> bool {
        match self {
            TabId::Library | TabId::Instructions => cfg!(feature = "library"),
            TabId::Designer => cfg!(feature = "ai"),
            t => t != TabId::Unknown,
        }
    }
}

impl LayoutCfg {
    /// Put `tab` into `side` before the tab at `index` (at the end when
    /// `None` or past the end), moving it if it is elsewhere, and make it
    /// the dock's active tab.
    pub fn place(&mut self, tab: TabId, side: DockSide, index: Option<usize>) {
        let mut index = index;
        if let Some(from) = self.side_of(tab) {
            let d = self.dock_mut(from);
            let at = d.tabs.iter().position(|t| *t == tab).expect("tab in its dock");
            d.tabs.remove(at);
            // Later in the same dock: the gap it leaves shifts the target.
            if from == side
                && let Some(i) = index.as_mut()
                && *i > at
            {
                *i -= 1;
            }
            if d.active == Some(tab) {
                d.active = d.tabs.get(at.min(d.tabs.len().saturating_sub(1))).copied();
            }
        }
        let d = self.dock_mut(side);
        let i = index.unwrap_or(d.tabs.len()).min(d.tabs.len());
        d.tabs.insert(i, tab);
        d.active = Some(tab);
    }

    /// Take `tab` out of its dock; the neighbour becomes active.
    pub fn remove(&mut self, tab: TabId) -> Option<DockSide> {
        let side = self.side_of(tab)?;
        let d = self.dock_mut(side);
        let at = d.tabs.iter().position(|t| *t == tab)?;
        d.tabs.remove(at);
        if d.active == Some(tab) {
            d.active = d.tabs.get(at.min(d.tabs.len().saturating_sub(1))).copied();
        }
        Some(side)
    }

    /// Show `tab`: its dock unfolds and it becomes the active tab.
    pub fn focus(&mut self, tab: TabId) {
        if let Some(side) = self.side_of(tab) {
            let d = self.dock_mut(side);
            d.active = Some(tab);
            d.expanded = true;
        }
    }

    /// The tab is on screen: studio mode, its dock open, the active tab.
    pub fn visible(&self, tab: TabId) -> bool {
        if self.mode == UiMode::Studio && let Some(workspace) = self.workspace_tab() {
            return tab == workspace;
        }
        // U1.3: swapped, the Editor is in the centre.
        if tab == TabId::Assembler && self.swap.as_ref().is_some_and(|s| !s.suspended) && self.side_of(tab).is_some() {
            return self.mode == UiMode::Studio;
        }
        self.mode == UiMode::Studio
            && self.side_of(tab).is_some_and(|s| {
                let d = self.dock(s);
                d.expanded && d.active == Some(tab)
            })
    }
}

/// Requests for the docks from outside the frame's drawing (keys, menus,
/// the app): applied at the start of the next frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Open the tab if needed and show it (studio mode).
    Focus(TabId),
    /// Show it, or close it when it is the visible tab.
    Toggle(TabId),
    Close(TabId),
    /// Into another dock (and show it).
    Move(TabId, DockSide),
    Mode(UiMode),
    ToggleMode,
    ResetLayout,
}

/// A place a dragged tab can be dropped.
struct DropTarget {
    side: DockSide,
    rect: Rect,
    /// The tab strip and its tabs (an insertion point between them).
    strip: Option<Rect>,
    chips: Vec<(TabId, Rect)>,
}

#[derive(Default)]
pub struct DockState {
    /// Bumped by Reset layout: new panel ids, so egui forgets the sizes it
    /// remembered and the layout's own sizes apply again.
    pub generation: u32,
    drag: Option<TabId>,
    targets: Vec<DropTarget>,
    /// The dock each tab was last in: a closed tab reopens there.
    homes: HashMap<TabId, DockSide>,
    /// This frame's dock rectangles (open or folded), for the keyboard
    /// focus model and UI scripts.
    rects: Vec<(DockSide, Rect)>,
    /// U1.3 (`swap.rs`): the top of the left dock is left to the Spectrum's
    /// picture: its height for the dock's width (set before the docks are
    /// shown; the left dock is shown then even without tabs).
    pub band: Option<Box<dyn Fn(f32) -> f32>>,
    /// The band the picture got this frame.
    pub band_rect: Option<Rect>,
}

/// The dock's view of the tabs' owner.
pub trait Tabs {
    fn title(&self, tab: TabId) -> String;
    /// Something in the tab waits for the user (a dot on the tab).
    fn attention(&self, tab: TabId) -> bool;
    fn show(&mut self, tab: TabId, ui: &mut Ui);
}

/// What happened in the docks this frame.
#[derive(Debug, Default)]
pub struct Events {
    pub closed: Vec<TabId>,
    pub help: Option<TabId>,
    pub selected: Option<TabId>,
}

impl DockState {
    pub fn home(&self, tab: TabId) -> DockSide {
        self.homes.get(&tab).copied().unwrap_or(tab.info().home)
    }

    pub fn remember(&mut self, tab: TabId, side: DockSide) {
        self.homes.insert(tab, side);
    }

    /// Start of a frame: forget last frame's drop targets.
    pub fn begin(&mut self) {
        self.targets.clear();
        self.rects.clear();
        self.band_rect = None;
    }

    /// The docks on screen this frame (after they were shown).
    pub fn rects(&self) -> &[(DockSide, Rect)] {
        &self.rects
    }

    /// One dock (a side panel of `root`): the tab strip and the active
    /// tab, or the folded rail. Nothing when it has no tabs. `window` is
    /// the window's rectangle: no dock takes more than its share of it, so
    /// the picture keeps room in a small window.
    pub fn show(
        &mut self,
        root: &mut Ui,
        window: Rect,
        layout: &mut LayoutCfg,
        side: DockSide,
        tabs: &mut dyn Tabs,
    ) -> Events {
        let mut ev = Events::default();
        let band = side == DockSide::Left && self.band.is_some();
        if layout.dock(side).tabs.is_empty() && !band {
            return ev;
        }
        let avail = root.available_rect_before_wrap();
        let generation = self.generation;
        // The picture folded: the bottom dock takes the full height.
        let tall = side == DockSide::Bottom && layout.picture_folded && layout.bottom.expanded;
        let max = match side {
            DockSide::Bottom if tall => avail.height() - PICTURE_STRIP,
            DockSide::Bottom => (window.height() * BOTTOM_SHARE).min(avail.height() - 120.0),
            // (Holding the picture, the left dock may take more: U1.3.)
            _ => (window.width() * if band { 0.45 } else { 0.32 }).min(avail.width() - 200.0),
        }
        .max(150.0);
        // Automatic: a side dock takes 22 % of the window, at least 260 pt.
        let auto = layout.dock(side).size == crate::config::AUTO_SIZE;
        let size = if auto {
            match side {
                DockSide::Bottom => 280.0,
                _ => (window.width() * 0.22).max(260.0),
            }
        } else {
            layout.dock(side).size
        }
        .min(max);
        let size = if tall { max } else { size };
        // (The picture's band is not painted over: `expanded` fills the rest.)
        let fill = if band { Color32::TRANSPARENT } else { root.visuals().panel_fill };
        let frame = egui::Frame::new().fill(fill).inner_margin(0.0);
        // (Its own panel while tall: the usual one keeps its size.)
        let id = ("ferrite-dock", side, generation, tall);
        let rail_id = ("ferrite-rail", side, generation);
        let (expanded_panel, rail) = match side {
            DockSide::Left => (egui::Panel::left(id), egui::Panel::left(rail_id).exact_size(RAIL)),
            DockSide::Right => (egui::Panel::right(id), egui::Panel::right(rail_id).exact_size(RAIL)),
            DockSide::Bottom => (egui::Panel::bottom(id), egui::Panel::bottom(rail_id).exact_size(STRIP)),
        };
        let expanded_panel = if tall {
            expanded_panel.resizable(false).exact_size(max).frame(frame)
        } else {
            expanded_panel.resizable(true).default_size(size).size_range(140.0..=max).frame(frame)
        };
        let rail = rail.resizable(true).frame(frame);
        let mut expanded = layout.dock(side).expanded;
        let was_expanded = expanded;
        let r = egui::Panel::show_switched(root, &mut expanded, rail, expanded_panel, |ui, open| {
            if open {
                self.expanded(ui, layout, side, tabs, &mut ev);
            } else {
                self.folded(ui, layout, side, tabs, &mut ev);
            }
            open
        });
        self.rects.push((side, r.response.rect));
        // A click in the contents may have unfolded or folded it too.
        let d = layout.dock_mut(side);
        if expanded != was_expanded {
            d.expanded = expanded;
        }
        // The user's last size is kept (not the full height, nor a size
        // the window's limit cut down).
        if r.inner && d.expanded && !tall {
            let s = match side {
                DockSide::Bottom => r.response.rect.height(),
                _ => r.response.rect.width(),
            }
            .round();
            // (An automatic size stays automatic until the user drags.)
            if s > RAIL + 20.0 && (s - size).abs() >= 1.0 && (s - d.size).abs() >= 1.0 && s < max - 0.5 {
                d.size = s;
            }
        }
        ev
    }

    fn expanded(&mut self, ui: &mut Ui, layout: &mut LayoutCfg, side: DockSide, tabs: &mut dyn Tabs, ev: &mut Events) {
        let panel = ui.max_rect();
        let mut full = panel;
        if side == DockSide::Left
            && let Some(height) = &self.band
        {
            // U1.3: the picture at the top, the tabs below it.
            let h = height(panel.width()).min(panel.height() * 0.7).round();
            let band = Rect::from_min_size(panel.min, vec2(panel.width(), h));
            self.band_rect = Some(band);
            full.min.y = band.max.y;
            ui.painter().rect_filled(full, 0.0, ui.visuals().panel_fill);
            if layout.dock(side).tabs.is_empty() {
                ui.expand_to_include_rect(panel);
                return;
            }
        }
        let (strip, chips) = self.strip(ui, layout, side, tabs, ev, full, true);
        let body = Rect::from_min_max(pos2(full.min.x, strip.max.y), full.max);
        self.targets.push(DropTarget { side, rect: full, strip: Some(strip), chips });
        if let Some(t) = layout.dock(side).active {
            let inner = body.shrink2(vec2(MARGIN, MARGIN * 0.75));
            let mut child = ui.new_child(
                UiBuilder::new()
                    .scope_id(Id::unique(("ferrite-tab", t)))
                    .max_rect(inner)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            child.set_clip_rect(body.intersect(ui.clip_rect()));
            if t.info().scroll {
                egui::ScrollArea::vertical()
                    .id_salt(("tab-scroll", t))
                    .auto_shrink([false, false])
                    .show(&mut child, |ui| tabs.show(t, ui));
            } else {
                tabs.show(t, &mut child);
            }
        }
        // The panel keeps its size whatever the contents measure.
        ui.allocate_rect(Rect::from_min_max(strip.max.min(full.max), full.max), Sense::hover());
        ui.expand_to_include_rect(panel);
    }

    /// The folded dock: a column of tab icons at the side, the tab strip
    /// alone at the bottom.
    fn folded(&mut self, ui: &mut Ui, layout: &mut LayoutCfg, side: DockSide, tabs: &mut dyn Tabs, ev: &mut Events) {
        let full = ui.max_rect();
        if side == DockSide::Bottom {
            let (strip, chips) = self.strip(ui, layout, side, tabs, ev, full, false);
            self.targets.push(DropTarget { side, rect: full, strip: Some(strip), chips });
            ui.expand_to_include_rect(full);
            return;
        }
        let painter = ui.painter().clone();
        painter.rect_filled(full, 0.0, strip_fill(ui));
        let mut y = full.min.y + 2.0;
        let unfold = if side == DockSide::Left { "⏵" } else { "⏴" };
        let r = icon_button(
            ui,
            Rect::from_min_size(pos2(full.min.x + 2.0, y), vec2(RAIL - 4.0, 24.0)),
            unfold,
            false,
            "Unfold this dock",
        );
        if r.on_hover_text("Unfold this dock").clicked() {
            layout.dock_mut(side).expanded = true;
        }
        y += 28.0;
        let list = layout.dock(side).tabs.clone();
        let active = layout.dock(side).active;
        let mut chips = Vec::new();
        for t in list {
            let rect = Rect::from_min_size(pos2(full.min.x + 2.0, y), vec2(RAIL - 4.0, 26.0));
            let title = tabs.title(t);
            let r = icon_button(ui, rect, t.info().icon, Some(t) == active, &title);
            if tabs.attention(t) {
                attention_dot(ui, rect.right_top() + vec2(-5.0, 5.0));
            }
            if r.on_hover_text(format!("{title}\n{}", super::help::tasks::for_tab(t).tip)).clicked() {
                layout.focus(t);
                ev.selected = Some(t);
            }
            chips.push((t, rect));
            y += 28.0;
        }
        self.targets.push(DropTarget { side, rect: full, strip: None, chips });
        ui.expand_to_include_rect(full);
    }

    /// The tab strip along the top of a dock: tabs (wrapping onto more
    /// rows when they do not fit; inactive ones shrink to their icon
    /// first) and the fold button. Returns its rectangle and the tabs'.
    #[allow(clippy::too_many_arguments)]
    fn strip(
        &mut self,
        ui: &mut Ui,
        layout: &mut LayoutCfg,
        side: DockSide,
        tabs: &mut dyn Tabs,
        ev: &mut Events,
        full: Rect,
        expanded: bool,
    ) -> (Rect, Vec<(TabId, Rect)>) {
        let list = layout.dock(side).tabs.clone();
        let active = layout.dock(side).active.filter(|_| expanded);
        let font = FontId::proportional(13.0);
        let pad = 9.0;
        let close_w = 16.0;
        let button_w = 26.0;
        let buttons = if side == DockSide::Bottom && expanded { 2.0 } else { 1.0 };
        let avail = (full.width() - buttons * button_w - 4.0).max(40.0);
        let labels: Vec<(TabId, String)> =
            list.iter().map(|t| (*t, format!("{}  {}", t.info().icon, tabs.title(*t)))).collect();
        let width_of =
            |ui: &Ui, text: &str| ui.painter().layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE).size().x;
        let natural: Vec<f32> = labels
            .iter()
            .map(|(t, l)| width_of(ui, l) + 2.0 * pad + if Some(*t) == active { close_w } else { 0.0 })
            .collect();
        let compact = natural.iter().sum::<f32>() > avail;
        let widths: Vec<f32> = labels
            .iter()
            .zip(&natural)
            .map(|((t, _), w)| if compact && Some(*t) != active { width_of(ui, t.info().icon) + 2.0 * pad } else { *w })
            .collect();
        // Rows.
        let mut rects = Vec::new();
        let (mut x, mut y) = (full.min.x, full.min.y);
        for w in &widths {
            if x > full.min.x && x + w > full.min.x + avail {
                x = full.min.x;
                y += STRIP;
            }
            rects.push(Rect::from_min_size(pos2(x, y), vec2(*w, STRIP)));
            x += w;
        }
        let strip = Rect::from_min_max(full.min, pos2(full.max.x, y + STRIP));
        let painter = ui.painter().clone();
        painter.rect_filled(strip, 0.0, strip_fill(ui));
        painter.hline(
            strip.x_range(),
            strip.max.y - 0.5,
            Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
        );

        let mut chips = Vec::new();
        let accent = ui.visuals().selection.bg_fill;
        for (((t, label), rect), compact_chip) in
            labels.iter().zip(&rects).zip(widths.iter().zip(&natural).map(|(w, n)| w < n))
        {
            let t = *t;
            let id = Id::unique(("ferrite-dock-tab", t));
            let resp = ui.interact(*rect, id, Sense::click_and_drag());
            let is_active = Some(t) == active;
            // U1-12: a tab a screen reader can name (painted, so egui
            // does not know its text otherwise).
            let title = tabs.title(t);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, is_active, &title));
            let hovered = resp.hovered() || self.drag == Some(t);
            if is_active {
                painter.rect_filled(rect.shrink2(vec2(0.0, 0.0)), 0.0, ui.visuals().panel_fill);
                painter.hline(rect.x_range(), rect.min.y + 1.0, Stroke::new(2.0, accent));
            } else if hovered {
                painter.rect_filled(*rect, 0.0, ui.visuals().widgets.hovered.weak_bg_fill.gamma_multiply(0.6));
            }
            painter.vline(
                rect.max.x - 0.5,
                rect.y_range().shrink(6.0),
                Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
            );
            let color = if is_active {
                ui.visuals().strong_text_color()
            } else if hovered {
                ui.visuals().text_color()
            } else {
                ui.visuals().weak_text_color()
            };
            let text = if compact_chip { t.info().icon.to_string() } else { label.clone() };
            painter.text(pos2(rect.min.x + pad, rect.center().y), Align2::LEFT_CENTER, text, font.clone(), color);
            if tabs.attention(t) {
                attention_dot(ui, pos2(rect.min.x + 5.0, rect.min.y + 6.0));
            }
            // The close button of the active tab.
            let mut over_close = false;
            if is_active {
                let c = Rect::from_center_size(
                    pos2(rect.max.x - pad - close_w / 2.0 + 4.0, rect.center().y),
                    vec2(16.0, 16.0),
                );
                let cr = ui.interact(c, id.with("close"), Sense::click());
                over_close = ui.rect_contains_pointer(c);
                let label = if t == TabId::Project { "Hide Project panel".into() } else { format!("Close {title}") };
                cr.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
                let x_color = if cr.hovered() {
                    painter.rect_filled(c, 3.0, ui.visuals().widgets.hovered.bg_fill);
                    ui.visuals().strong_text_color()
                } else {
                    ui.visuals().weak_text_color()
                };
                painter.text(c.center(), Align2::CENTER_CENTER, "🗙", FontId::proportional(10.0), x_color);
                let tip = if t == TabId::Project {
                    "Hide the Project panel. To close the game project, choose File → Close project."
                } else {
                    "Close (middle click)"
                };
                if cr.on_hover_text(tip).clicked() {
                    ev.closed.push(t);
                }
            }
            if !over_close {
                resp.clone().on_hover_text(format!("{title}\n{}", super::help::tasks::for_tab(t).tip));
            }
            if resp.clicked() {
                layout.focus(t);
                ev.selected = Some(t);
            }
            if resp.middle_clicked() {
                ev.closed.push(t);
            }
            if resp.drag_started() {
                self.drag = Some(t);
            }
            resp.context_menu(|ui| {
                if ui.button("Help for this panel").clicked() {
                    ev.help = Some(t);
                    ui.close();
                }
                for (s, label) in [
                    (DockSide::Left, "Move to the left dock"),
                    (DockSide::Right, "Move to the right dock"),
                    (DockSide::Bottom, "Move to the bottom dock"),
                ] {
                    if s != side && ui.button(label).clicked() {
                        layout.place(t, s, None);
                        layout.dock_mut(s).expanded = true;
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("Close").clicked() {
                    ev.closed.push(t);
                    ui.close();
                }
            });
            chips.push((t, *rect));
        }
        // Fold / unfold.
        let b = Rect::from_min_size(pos2(full.max.x - button_w - 2.0, full.min.y + 2.0), vec2(button_w, STRIP - 4.0));
        let (icon, tip) = match (side, expanded) {
            (DockSide::Left, _) => ("⏴", "Fold this dock (double-click its edge)"),
            (DockSide::Right, _) => ("⏵", "Fold this dock (double-click its edge)"),
            (DockSide::Bottom, true) => ("⏷", "Fold this dock (double-click its edge)"),
            (DockSide::Bottom, false) => ("⏶", "Unfold this dock"),
        };
        if icon_button(ui, b, icon, false, tip).on_hover_text(tip).clicked() {
            let d = layout.dock_mut(side);
            d.expanded = !expanded;
        }
        // The bottom dock: the full height (the picture folds to a strip).
        if side == DockSide::Bottom && expanded {
            let b = b.translate(vec2(-button_w, 0.0));
            let (icon, tip) = if layout.picture_folded {
                (FULL_HEIGHT_OFF, "Back to the picture above this dock")
            } else {
                (FULL_HEIGHT_ON, "The full height for this dock (the Spectrum picture folds to a strip)")
            };
            if icon_button(ui, b, icon, layout.picture_folded, tip).on_hover_text(tip).clicked() {
                layout.picture_folded = !layout.picture_folded;
            }
        }
        (strip, chips)
    }

    /// After the docks: follow a dragged tab, show where it would land and
    /// drop it there. `central` is the picture's area (empty docks get a
    /// drop zone at its edges).
    pub fn finish(&mut self, ctx: &egui::Context, layout: &mut LayoutCfg, central: Rect) {
        let Some(tab) = self.drag else { return };
        let pointer = ctx.pointer_latest_pos();
        // Empty docks: a band along the central area's edge.
        for side in DockSide::ALL {
            let d = layout.dock(side);
            if d.tabs.is_empty() || d.tabs == [tab] {
                let band = 56.0;
                let rect = match side {
                    DockSide::Left => Rect::from_min_max(central.min, pos2(central.min.x + band, central.max.y)),
                    DockSide::Right => Rect::from_min_max(pos2(central.max.x - band, central.min.y), central.max),
                    DockSide::Bottom => Rect::from_min_max(pos2(central.min.x, central.max.y - band), central.max),
                };
                self.targets.retain(|t| t.side != side);
                self.targets.push(DropTarget { side, rect, strip: None, chips: Vec::new() });
            }
        }
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("ferrite-dock-drag")));
        let accent = ctx.global_style().visuals.selection.bg_fill;
        let hit = pointer.and_then(|p| self.targets.iter().find(|t| t.rect.contains(p)).map(|t| (t, p)));
        let mut drop = None;
        if let Some((target, p)) = hit {
            match target.strip.filter(|s| s.contains(p)) {
                Some(strip) => {
                    // Before the first tab whose middle is right of the pointer
                    // (on the pointer's row).
                    let row = |r: &Rect| ((r.min.y - strip.min.y) / STRIP).floor();
                    let prow = ((p.y - strip.min.y) / STRIP).floor();
                    let index = target
                        .chips
                        .iter()
                        .position(|(_, r)| row(r) > prow || (row(r) == prow && r.center().x > p.x))
                        .unwrap_or(target.chips.len());
                    let x = target.chips.get(index).map_or_else(
                        || target.chips.last().map_or(strip.min.x + 2.0, |(_, r)| r.max.x),
                        |(_, r)| r.min.x,
                    );
                    let y0 = target.chips.get(index).or(target.chips.last()).map_or(strip.min.y, |(_, r)| r.min.y);
                    painter.rect_filled(
                        Rect::from_min_size(pos2(x - 1.5, y0 + 3.0), vec2(3.0, STRIP - 6.0)),
                        1.0,
                        accent,
                    );
                    drop = Some((target.side, Some(index)));
                }
                None => {
                    painter.rect_filled(target.rect, 4.0, accent.gamma_multiply(0.18));
                    painter.rect_stroke(target.rect, 4.0, Stroke::new(1.5, accent), StrokeKind::Inside);
                    drop = Some((target.side, None));
                }
            }
        }
        if let Some(p) = pointer {
            let text = format!("{}  {}", tab.info().icon, tab.info().title);
            let galley = painter.layout_no_wrap(
                text,
                FontId::proportional(13.0),
                ctx.global_style().visuals.strong_text_color(),
            );
            let r = Rect::from_min_size(p + vec2(12.0, 8.0), galley.size() + vec2(16.0, 8.0));
            painter.rect_filled(r, 4.0, ctx.global_style().visuals.window_fill);
            painter.rect_stroke(r, 4.0, Stroke::new(1.0, accent), StrokeKind::Inside);
            painter.galley(r.min + vec2(8.0, 4.0), galley, Color32::WHITE);
        }
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        let (released, escape) = ctx.input(|i| (!i.pointer.primary_down(), i.key_pressed(egui::Key::Escape)));
        if escape {
            self.drag = None;
        } else if released {
            self.drag = None;
            if let Some((side, index)) = drop {
                layout.place(tab, side, index);
                layout.dock_mut(side).expanded = true;
                self.remember(tab, side);
            }
        }
        ctx.request_repaint();
    }

    /// Reset layout: forget where tabs were and the panel sizes egui keeps.
    pub fn reset(&mut self) {
        *self = DockState { generation: self.generation + 1, ..DockState::default() };
    }
}

fn strip_fill(ui: &Ui) -> Color32 {
    let v = ui.visuals();
    if v.dark_mode { v.extreme_bg_color.lerp_to_gamma(v.panel_fill, 0.45) } else { v.faint_bg_color }
}

/// A painted icon button; `label` is what a screen reader says (U1-12).
fn icon_button(ui: &mut Ui, rect: Rect, icon: &str, selected: bool, label: &str) -> egui::Response {
    let id = ui.scope_id().with(("ferrite-icon-button", rect.min.x as i32, rect.min.y as i32));
    let r = ui.interact(rect, id, Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    let v = ui.visuals();
    if selected {
        ui.painter().rect_filled(rect, 4.0, v.selection.bg_fill.gamma_multiply(0.5));
    } else if r.hovered() {
        ui.painter().rect_filled(rect, 4.0, v.widgets.hovered.weak_bg_fill);
    }
    let color = if selected || r.hovered() { v.strong_text_color() } else { v.text_color() };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, FontId::proportional(14.0), color);
    r
}

/// The "needs you" mark on a tab (an AI approval waiting...).
pub fn attention_dot(ui: &Ui, at: Pos2) {
    let t = ui.input(|i| i.time) as f32;
    let a = 0.65 + 0.35 * (t * 4.0).sin();
    ui.painter().circle_filled(at, 3.5, Color32::from_rgb(255, 170, 60).gamma_multiply(a));
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn place_move_reorder_and_remove() {
        let mut l = LayoutCfg::default();
        assert_eq!(l.left.tabs, [TabId::Project]);
        assert_eq!(l.bottom.tabs, [TabId::Output, TabId::Debugger, TabId::Library]);
        // Into another dock, before its first tab.
        l.place(TabId::Library, DockSide::Right, Some(0));
        assert_eq!(l.bottom.tabs, [TabId::Output, TabId::Debugger]);
        assert_eq!(l.right.tabs, [TabId::Library, TabId::Designer, TabId::Assembler]);
        assert_eq!(l.right.active, Some(TabId::Library));
        // Reorder: the first to the end (index past it, in the same dock).
        l.place(TabId::Library, DockSide::Right, Some(3));
        assert_eq!(l.right.tabs, [TabId::Designer, TabId::Assembler, TabId::Library]);
        l.place(TabId::Library, DockSide::Right, Some(1));
        assert_eq!(l.right.tabs, [TabId::Designer, TabId::Library, TabId::Assembler]);
        // A new tab at the end of a dock.
        l.place(TabId::Memory, DockSide::Bottom, None);
        assert_eq!(l.bottom.tabs.last(), Some(&TabId::Memory));
        assert_eq!(l.bottom.active, Some(TabId::Memory));
        // Removing the active tab activates its neighbour.
        assert_eq!(l.remove(TabId::Memory), Some(DockSide::Bottom));
        assert_eq!(l.bottom.active, Some(TabId::Debugger));
        assert_eq!(l.remove(TabId::Memory), None);
        // Focus unfolds the dock.
        assert!(!l.bottom.expanded);
        l.focus(TabId::Output);
        assert!(l.bottom.expanded && l.bottom.active == Some(TabId::Output));
        assert!(!l.visible(TabId::Output), "play mode shows no tabs");
        l.mode = UiMode::Studio;
        assert!(l.visible(TabId::Output) && !l.visible(TabId::Debugger));
    }

    /// The layout is saved with the settings and comes back the same;
    /// tabs a newer version wrote are dropped, not fatal.
    #[test]
    fn layout_persists_in_the_settings() {
        let mut cfg = Config::default();
        let l = &mut cfg.ui.layout;
        l.mode = UiMode::Studio;
        l.place(TabId::Debugger, DockSide::Left, Some(1));
        l.place(TabId::Music, DockSide::Bottom, None);
        l.right.size = 512.0;
        l.bottom.expanded = true;
        l.left.expanded = false;
        cfg.add_recent_project(std::path::Path::new("/nonexistent/game/ferrite-game.toml"));
        let text = toml::to_string_pretty(&cfg).unwrap();
        assert!(text.contains("[ui.layout.left]"), "{text}");
        let mut back: Config = toml::from_str(&text).unwrap();
        back.sanitize();
        assert_eq!(back.ui.layout, cfg.ui.layout);
        assert_eq!(back.ui.recent_projects, cfg.ui.recent_projects);

        let text = text.replace("\"music\"", "\"holodeck\"");
        let mut newer: Config = toml::from_str(&text).unwrap();
        newer.sanitize();
        assert!(!newer.ui.layout.bottom.tabs.contains(&TabId::Unknown));
        assert_eq!(newer.ui.layout.bottom.tabs, [TabId::Output, TabId::Library]);
        assert_eq!(newer.ui.layout.bottom.active, Some(TabId::Output), "the active tab was the unknown one");

        // Old settings files without a layout get the default one.
        let old: Config = toml::from_str("[ui]\nquick_slot = 2\n").unwrap();
        assert_eq!(old.ui.layout, LayoutCfg::default());
        // Sizes out of range are clamped.
        let mut odd = LayoutCfg::default();
        odd.left.size = 1e9;
        odd.right.size = f32::NAN;
        odd.left.tabs.push(TabId::Project);
        odd.sanitize();
        assert_eq!(odd.left.size, 2000.0);
        assert_eq!(odd.right.size, 320.0);
        assert_eq!(odd.left.tabs, [TabId::Project], "duplicates go");
        // The automatic size stays automatic.
        let mut auto = LayoutCfg::default();
        auto.sanitize();
        assert_eq!(auto.left.size, crate::config::AUTO_SIZE);
    }

    #[test]
    fn every_tab_has_a_title_and_a_home() {
        for t in TabId::all() {
            let i = t.info();
            assert!(!i.title.is_empty() && !i.icon.is_empty() && i.title != "?");
        }
        let mut seen = std::collections::HashSet::new();
        assert!(TabId::all().all(|t| seen.insert(t)));
    }

    /// The bottom dock: at most 70 % of the window; the full height (but
    /// the picture's strip) with the picture folded; its own height is
    /// kept for when it unfolds (U1, decided by the user).
    #[test]
    fn bottom_dock_full_height() {
        use crate::script::Harness;
        let mut h = Harness::new(crate::config::UiMode::Studio);
        h.cfg.ui.layout.bottom.expanded = true;
        h.cfg.ui.layout.bottom.size = 5000.0;
        let _ = h.run("wait 3\n", 10);
        let bottom = |h: &Harness| h.ui.dock.rects().iter().find(|r| r.0 == DockSide::Bottom).unwrap().1;
        let window = h.size.1;
        let b = bottom(&h).height();
        assert!(b <= window * 0.70 + 1.0 && b > window * 0.55, "{b} of {window}");
        let mut h = Harness::new(crate::config::UiMode::Studio);
        h.cfg.ui.layout.bottom.expanded = true;
        h.cfg.ui.layout.bottom.size = 300.0;
        let _ = h.run("wait 3\n", 10);
        h.cfg.ui.layout.picture_folded = true;
        let _ = h.run("wait 3\n", 10);
        let central = h.ui.central.unwrap();
        assert!((central.height() - PICTURE_STRIP).abs() < 1.5, "{central:?}");
        assert!(bottom(&h).height() > window * 0.8);
        let failures = h.run("wait 2\nexpect text \"⏬ Show the Spectrum picture\"\nclick \"⏬ Show the Spectrum picture\"\nwait 3\n", 20);
        assert!(failures.is_empty(), "{failures:?}");
        assert!(!h.cfg.ui.layout.picture_folded);
        assert_eq!(h.cfg.ui.layout.bottom.size, 300.0, "its own height kept");
        assert!((bottom(&h).height() - 300.0).abs() < 2.0, "{}", bottom(&h).height());
    }

    /// Every icon the docks, the status bar and the menus draw is in the
    /// fonts (F23: the printer's 🖨 was not, and showed as a box).
    #[test]
    fn icons_are_in_the_fonts() {
        let ctx = egui::Context::default();
        crate::ui::style(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        let font = egui::FontId::proportional(14.0);
        let mut missing = Vec::new();
        let mut check = |what: &str, s: &str| {
            if !ctx.fonts_mut(|f| f.has_glyphs(&font, s)) {
                missing.push(format!("{what}: {s}"));
            }
        };
        for t in TabId::all() {
            check(t.info().title, t.info().icon);
        }
        for (what, s) in crate::ui::ICONS {
            check(what, s);
        }
        // The debugger's breakpoint marks (monospace).
        let mono = egui::FontId::monospace(13.0);
        if !ctx.fonts_mut(|f| f.has_glyphs(&mono, "●○")) {
            missing.push("debugger marks: ●○ (monospace)".into());
        }
        assert!(missing.is_empty(), "not in the fonts: {missing:?}");
    }

    #[test]
    fn creative_tabs_move_independently_and_reopen_together() {
        let mut h = crate::script::Harness::new(UiMode::Studio);
        let errors = h.run(r#"
            wait 3
            menu "Tools > Music > Tracker"
            menu "Tools > Music > Scopes"
            expect visible tracker
            expect visible scopes
            menu "Tools > Graphics > Sprites"
            rclick "👾  Sprites"
            wait 3
            click "Move to the left dock"
            wait 3
            menu "Tools > Graphics > Tiles"
            expect visible sprites
            expect visible tiles
            expect visible scopes
        "#, 200);
        assert!(errors.is_empty(), "{errors:?}");
        let layout = &h.cfg.ui.layout;
        assert_eq!(layout.workspace_tab(), None);
        assert_eq!(layout.side_of(TabId::Sprites), Some(DockSide::Left));
        assert_eq!(layout.side_of(TabId::Tiles), Some(DockSide::Bottom));
        let mut saved: LayoutCfg = toml::from_str(&toml::to_string(layout).unwrap()).unwrap();
        let mut reopened = crate::script::Harness::new(UiMode::Studio);
        reopened.ui.restore_layout(&mut saved);
        reopened.cfg.ui.layout = saved;
        let errors = reopened.run("wait 3
expect visible sprites
expect visible tiles
expect visible scopes", 12);
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn every_creative_view_opens_in_the_normal_docks() {
        let mut h = crate::script::Harness::new(UiMode::Studio);
        for view in TabId::MUSIC_VIEWS.into_iter().chain(TabId::GRAPHICS_VIEWS) {
            h.ui.open_tab(view);
            assert!(h.run("wait 2", 6).is_empty());
            assert!(h.cfg.ui.layout.visible(view), "{view:?}");
            assert_eq!(h.cfg.ui.layout.workspace_tab(), None);
        }
    }

    #[test]
    fn saved_group_tabs_migrate_without_moving_individually_placed_views() {
        let mut layout = LayoutCfg::default();
        layout.place(TabId::Music, DockSide::Right, Some(0));
        layout.place(TabId::Studio, DockSide::Right, None);
        layout.place(TabId::ImageConverter, DockSide::Left, Some(0));
        layout.focus(TabId::Music);
        crate::ui::Ui::new().restore_layout(&mut layout);
        assert_eq!(layout.right.tabs[0], TabId::Tracker);
        assert_eq!(layout.right.active, Some(TabId::Tracker));
        assert_eq!(layout.left.tabs[0], TabId::ImageConverter);
        assert_eq!(layout.side_of(TabId::Music), None);
        assert_eq!(layout.side_of(TabId::Studio), None);
    }

    /// U1-12: the painted widgets have names a screen reader can say: the
    /// dock tabs and buttons, the drawn keyboard, the tracker's grid and
    /// rows.
    #[test]
    fn screen_reader_labels() {
        use crate::script::Harness;
        use egui::Role;
        let mut h = Harness::new(crate::config::UiMode::Studio);
        h.ctx.enable_accesskit();
        h.ui.open_tab(TabId::Controls);
        h.ui.open_tab(TabId::Tracker);
        let failures = h.run("wait 4\n", 10);
        assert!(failures.is_empty(), "{failures:?}");
        let has = |role: Role, text: &str| h.access.iter().any(|(r, l)| *r == role && l.contains(text));
        let all = format!("{:?}", h.access);
        assert!(has(Role::Tab, "Controls"), "{all}");
        assert!(has(Role::Tab, "Tracker"), "{all}");
        assert!(has(Role::Button, "Close Controls"), "{all}");
        assert!(has(Role::Button, "Fold this dock"), "{all}");
        assert!(has(Role::Image, "Spectrum keyboard: no keys held"), "{all}");
        assert!(has(Role::Grid, "Pattern grid: row 0"), "{all}");
        assert!(has(Role::Row, "Row 0 "), "{all}");
    }

    #[test]
    fn keyboard_in_words() {
        let mut keys = [0u8; 8];
        keys[2] = 1; // Q
        keys[7] = 1; // SPACE
        assert_eq!(
            crate::ui::controls::keyboard_text(0b0000_1100, &keys),
            "Spectrum keyboard: held Q, SPACE; the game reads Q-T, 1-5"
        );
    }
}
