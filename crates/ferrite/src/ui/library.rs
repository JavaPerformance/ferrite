//! File > Game library (Ctrl+L): search ZXDB through ZXInfo, look at a
//! game's details and screens, and play it with the recommended settings.
//!
//! Every network request follows a user action and runs on a worker thread
//! (`crate::library`); the window only polls for replies. Entries whose
//! files may not be distributed get a link to their web page instead.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use egui::{Color32, RichText};

use super::Action;
use layout::cut_label;
use crate::config::{Config, Joystick, LibItem};
use crate::emu::Level;
use crate::library::{
    self as lib, CATALOGUE_APPROX_MB, Entry, FileKind, Fix, GameFile, LibError, LibraryService, Need, Purpose, Query, Reply, ScreenKind,
    Waker,
};
use zx_library::{MachineFilter, Sort};

// "My folders": the user's own folders beside the online catalogue.
#[path = "library_local.rs"]
mod local;
// The pane's layout: sources, search and chips, the cards, the details.
#[path = "library_layout.rs"]
mod layout;
#[path = "library_results.rs"]
mod results;

/// A downloaded game and how to set the machine up for it.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayRequest {
    pub item: LibItem,
    pub name: String,
    pub data: Vec<u8>,
    pub model: Option<zx::Model>,
    pub joystick: Option<Joystick>,
    pub fixes: Vec<Fix>,
}

/// What Play will do, decided when it is clicked.
#[derive(Clone)]
struct Plan {
    item: LibItem,
    model: Option<zx::Model>,
    joystick: Option<Joystick>,
    fixes: Vec<Fix>,
}

struct Pending {
    id: String,
    file: String,
    size: Option<u64>,
    purpose: Purpose,
    started: Instant,
    plan: Option<Plan>,
}

const ATTRIBUTION: &str =
    "Data: ZXDB (a local copy, else via ZXInfo); files: Spectrum Computing / World of Spectrum / ZXInfo";

pub struct LibraryWindow {
    pub open: bool,
    svc: Option<LibraryService>,
    waker: Option<Waker>,
    offline: Option<bool>,
    seen_catalogue: Option<lib::CatalogueInfo>,
    query: Query,
    years: bool,
    year_from: u16,
    year_to: u16,
    seq: u64,
    searching: bool,
    random: bool,
    page: Option<results::BrowseResults>,
    /// Friendly text and the full error.
    search_error: Option<(String, String)>,
    thumbs: HashMap<String, Option<egui::TextureHandle>>,
    selected: Option<String>,
    entries: HashMap<String, Arc<Entry>>,
    loading: HashSet<String>,
    errors: HashMap<String, LibError>,
    screens: HashMap<(String, ScreenKind), Result<egui::TextureHandle, String>>,
    pending: Vec<Pending>,
    /// Instructions text per entry, and the entry whose text is shown.
    texts: HashMap<String, String>,
    show_text: Option<String>,
    /// The Instructions tab is open.
    pub text_open: bool,
    /// POKE file per entry: name, bytes, the trainers' names.
    pokes: HashMap<String, (String, Vec<u8>, Vec<String>)>,
    /// Hardware to switch on for the selected game (unticked = leave it).
    fixes: HashMap<Fix, bool>,
    show_files: bool,
    message: Option<(Level, String, Option<String>)>,
    /// Test hook (`--test-library`): search, pick the first downloadable
    /// hit and play it.
    pub autoplay: Option<String>,
    autoplay_stage: u8,
    cache_dir: Option<std::path::PathBuf>,
    /// My folders (library_local.rs).
    local: local::LocalState,
    /// Actions from deep inside the window, handed out at the end of draw.
    out: Vec<Action>,
    /// Cover scans per entry and side (decoded, scaled to COVER_MAX).
    covers: HashMap<(String, lib::CoverSide), Result<egui::TextureHandle, String>>,
    /// Entries whose cover shows its back.
    cover_flipped: HashSet<String>,
    /// The entry whose covers are open full size.
    cover_full: Option<String>,
    /// Image cache cap and card picture last given to the service.
    image_settings: Option<(u32, crate::config::ThumbPicture)>,
    /// "Remove the catalogue?" is asked.
    confirm_remove: bool,
    /// A catalogue title whose ▶ Play waits for its details.
    play_when_ready: Option<String>,
}

impl Default for LibraryWindow {
    fn default() -> Self {
        LibraryWindow {
            open: false,
            svc: None,
            waker: None,
            offline: None,
            seen_catalogue: None,
            query: Query::default(),
            years: false,
            year_from: 1982,
            year_to: 1990,
            seq: 0,
            searching: false,
            random: false,
            page: None,
            search_error: None,
            thumbs: HashMap::new(),
            selected: None,
            entries: HashMap::new(),
            loading: HashSet::new(),
            errors: HashMap::new(),
            screens: HashMap::new(),
            pending: Vec::new(),
            texts: HashMap::new(),
            show_text: None,
            text_open: false,
            pokes: HashMap::new(),
            fixes: HashMap::new(),
            show_files: false,
            message: None,
            autoplay: None,
            autoplay_stage: 0,
            cache_dir: None,
            local: local::LocalState::default(),
            out: Vec::new(),
            covers: HashMap::new(),
            cover_flipped: HashSet::new(),
            cover_full: None,
            image_settings: None,
            confirm_remove: false,
            play_when_ready: None,
        }
    }
}

fn warn_colour(ui: &egui::Ui) -> Color32 {
    ui.visuals().warn_fg_color
}

fn good_colour(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(110, 200, 120) } else { Color32::from_rgb(30, 130, 50) }
}

fn machine_label(m: MachineFilter) -> &'static str {
    match m {
        MachineFilter::Any => "Any Spectrum",
        MachineFilter::Spectrum48K => "48K",
        MachineFilter::Spectrum128K => "128K",
        MachineFilter::Plus3 => "+3 / +2A",
        MachineFilter::Pentagon => "Pentagon",
    }
}

fn sort_label(s: Sort) -> &'static str {
    match s {
        Sort::Relevance => "Best match",
        Sort::Title => "Title",
        Sort::Year => "Oldest first",
        Sort::YearNewest => "Newest first",
        Sort::Score => "Score (per page)",
    }
}

fn kind_label(k: FileKind) -> &'static str {
    match k {
        FileKind::Tape => "Tape",
        FileKind::Plus3Disk => "+3 disk",
        FileKind::TrDosDisk => "TR-DOS disk",
        FileKind::Snapshot => "Snapshot",
        FileKind::Cartridge => "Cartridge",
        FileKind::Microdrive => "Microdrive",
        FileKind::OtherMachine => "Other machine",
        FileKind::Pokes => "POKEs",
        FileKind::Instructions => "Instructions",
        FileKind::Screen => "Screen",
        FileKind::Inlay => "Cover",
        FileKind::Picture => "Picture",
        FileKind::Music => "Music",
        FileKind::Recording => "Recording",
        FileKind::Other => "Other",
    }
}

/// A server error (HTTP 5xx) said plainly: the service is down, the rest
/// of the Library is not.
fn server_down(status: u16) -> String {
    let reason = match status {
        500 => " Internal Server Error",
        502 => " Bad Gateway",
        503 => " Service Unavailable",
        504 => " Gateway Timeout",
        _ => "",
    };
    format!(
        "The ZXInfo service is not answering ({status}{reason}). Your folders and the downloaded catalogue still work."
    )
}

/// An error in words a player understands (the details go in the tooltip).
fn friendly(e: &LibError) -> String {
    match e {
        LibError::Network(m) if m.starts_with("offline") => {
            "You're offline, and this search was not made before. Your folders still work.".into()
        }
        LibError::Network(_) => "Can't reach the ZXInfo service. Your folders and the catalogue still work.".into(),
        LibError::Http { status, retry_after: Some(s), .. } => {
            format!("The service is busy ({status}); try again in {s} s.")
        }
        LibError::Http { status, .. } if *status >= 500 => server_down(*status),
        LibError::Http { status: 404, .. } | LibError::NotFound(_) => "This title isn't in the catalogue.".into(),
        e => e.to_string(),
    }
}

fn item_of(e: &Entry) -> LibItem {
    LibItem { id: e.id.clone(), title: e.title.clone(), year: e.year, publisher: e.publishers.join(", ") }
}

impl LibraryWindow {
    pub fn set_waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    fn service(&mut self) -> &LibraryService {
        let waker = self.waker.clone().unwrap_or_else(|| Arc::new(|| {}));
        let dir = self.cache_dir.clone().unwrap_or_else(lib::default_cache_dir);
        self.svc.get_or_insert_with(|| LibraryService::new(dir, waker))
    }

    /// Use another cache directory (`--library-cache`).
    pub fn set_cache_dir(&mut self, dir: std::path::PathBuf) {
        self.cache_dir = Some(dir);
    }

    /// Something is running (the UI keeps polling).
    pub fn busy(&self) -> bool {
        self.searching || !self.loading.is_empty() || !self.pending.is_empty()
    }

    fn search(&mut self, _cfg: &Config, page: u32, random: bool) {
        self.local.catalogue_text.clone_from(&self.query.text);
        self.local.search_at = None;
        self.page = None;
        self.query.page = page;
        self.query.year_from = self.years.then_some(self.year_from.min(self.year_to));
        self.query.year_to = self.years.then_some(self.year_to.max(self.year_from));
        let q = self.query.clone();
        self.seq = self.service().search(q, random);
        self.searching = true;
        self.random = random;
        self.search_error = None;
    }

    fn select(&mut self, id: &str) {
        if self.local_select(id) {
            return;
        }
        self.selected = Some(id.to_string());
        self.show_files = false;
        self.fixes.clear();
        if let Some(e) = self.entries.get(id).cloned() {
            self.request_screens(&e);
        } else if self.loading.insert(id.to_string()) {
            self.errors.remove(id);
            self.service().details(id);
        }
    }

    fn request_screens(&mut self, e: &Arc<Entry>) {
        let wanted =
            [ScreenKind::Loading, ScreenKind::Running].iter().any(|&k| !self.screens.contains_key(&(e.id.clone(), k)));
        if wanted && !e.screens.is_empty() {
            self.service().screens(e.clone());
        }
        if !e.covers.is_empty() && !self.covers.contains_key(&(e.id.clone(), lib::CoverSide::Front)) {
            self.service().covers(e.clone());
        }
    }

    fn download(&mut self, entry: &Arc<Entry>, file: &GameFile, purpose: Purpose, plan: Option<Plan>) {
        if self.pending.iter().any(|p| p.id == entry.id && p.file == file.path && p.purpose == purpose) {
            return;
        }
        self.pending.push(Pending {
            id: entry.id.clone(),
            file: file.path.clone(),
            size: file.size,
            purpose,
            started: Instant::now(),
            plan,
        });
        self.message = None;
        self.service().download(entry.clone(), file.clone(), purpose);
    }

    /// Handle replies from the workers (also while the window is closed,
    /// so a download started before closing still plays).
    fn poll(&mut self, ctx: &egui::Context, cfg: &mut Config, actions: &mut Vec<Action>) {
        let Some(svc) = &self.svc else { return };
        for reply in svc.poll() {
            match reply {
                Reply::Search { seq, query, result } if seq == self.seq => {
                    self.searching = false;
                    match result {
                        Ok(hits) => self.page = Some(results::BrowseResults::new(query, hits)),
                        Err(e) => self.search_error = Some((friendly(&e), e.to_string())),
                    }
                }
                Reply::More { seq, page, result } if seq == self.seq => {
                    let Some(p) = &mut self.page else { continue };
                    if p.pending != Some(page) { continue; }
                    self.searching = false;
                    match result {
                        Ok(hits) => p.receive(hits),
                        Err(e) => {
                            p.pending = None;
                            p.failed = Some(page);
                            self.search_error = Some((friendly(&e), e.to_string()));
                        }
                    }
                }
                Reply::Search { .. } | Reply::More { .. } => {}
                Reply::Details { id, result } => {
                    self.loading.remove(&id);
                    match result {
                        Ok(e) => {
                            self.entries.insert(id.clone(), e.clone());
                            if self.selected.as_deref() == Some(&id) {
                                self.request_screens(&e);
                            }
                            if self.play_when_ready.as_deref() == Some(&id) {
                                self.play_when_ready = None;
                                self.play_entry(cfg, &e);
                            }
                        }
                        Err(e) => {
                            if self.play_when_ready.as_deref() == Some(&id) {
                                self.play_when_ready = None;
                            }
                            self.errors.insert(id, e);
                        }
                    }
                }
                Reply::Screen { id, kind, result } => {
                    let tex = result.map(|img| {
                        ctx.load_texture(
                            format!("lib-{id}-{kind:?}"),
                            crate::imageio::to_egui(&img),
                            egui::TextureOptions::NEAREST,
                        )
                    });
                    self.screens.insert((id, kind), tex);
                }
                Reply::Cover { id, side, result } => {
                    // Scans are drawn with smooth scaling.
                    let tex = result.map(|img| {
                        ctx.load_texture(
                            format!("lib-cover-{id}-{side:?}"),
                            crate::imageio::to_egui(&img),
                            egui::TextureOptions::LINEAR,
                        )
                    });
                    self.covers.insert((id, side), tex);
                }
                Reply::Matches(m) => self.store_matches(m),
                Reply::Thumb { epoch, id, picture, image } => {
                    if picture != cfg.library.thumbnail_picture || self.svc.as_ref().is_none_or(|s| s.thumbnail_epoch() != epoch) { continue; }
                    // Screens crisp (also a cover card's fallback screen),
                    // cover scans smooth.
                    let tex = image.map(|img| {
                        let screen = layout::is_screen_size(egui::vec2(img.width as f32, img.height as f32));
                        let options = if screen { local::SCREEN_TEXTURE } else { egui::TextureOptions::LINEAR };
                        ctx.load_texture(format!("lib-thumb-{id}"), crate::imageio::to_egui(&img), options)
                    });
                    if tex.is_some() {
                        self.local.arrived(&id, ctx.input(|i| i.time));
                    }
                    self.thumbs.insert(id, tex);
                }
                Reply::Download { id, file, purpose, result } => {
                    let pos =
                        self.pending.iter().position(|p| p.id == id && p.file == file.path && p.purpose == purpose);
                    let pending = pos.map(|i| self.pending.remove(i));
                    let d = match result {
                        Ok(d) => d,
                        Err(e) => {
                            let page = match &e {
                                LibError::NotDistributable { web_page, .. } => Some(web_page.clone()),
                                _ => None,
                            };
                            let what = file.file_name().to_string();
                            let text = match &e {
                                LibError::NotDistributable { reason, .. } => reason.clone(),
                                e => friendly(e),
                            };
                            self.message = Some((Level::Error, format!("{what}: {text}"), page));
                            continue;
                        }
                    };
                    match purpose {
                        Purpose::Play => {
                            let Some(plan) = pending.and_then(|p| p.plan) else { continue };
                            cfg.library.add_recent(plan.item.clone());
                            actions.push(Action::LibraryPlay(Box::new(PlayRequest {
                                item: plan.item,
                                name: d.file_name,
                                data: d.bytes,
                                model: plan.model,
                                joystick: plan.joystick,
                                fixes: plan.fixes,
                            })));
                        }
                        Purpose::Load => actions.push(Action::LoadBytes { name: d.file_name, data: d.bytes }),
                        Purpose::Save => actions.push(Action::SaveBytes { name: d.file_name, data: d.bytes }),
                        Purpose::Pokes => {
                            let names = match zx::parse_pok(&d.bytes) {
                                Ok(t) => t.iter().map(|t| t.name.clone()).collect(),
                                Err(e) => {
                                    self.message = Some((Level::Error, format!("{}: {e}", d.file_name), None));
                                    continue;
                                }
                            };
                            self.pokes.insert(id, (d.file_name, d.bytes, names));
                        }
                        Purpose::Instructions => match lib::instructions_text(&d.file_name, &d.bytes) {
                            Some(t) => {
                                self.texts.insert(id.clone(), t);
                                self.show_text = Some(id);
                                self.text_open = true;
                            }
                            None => {
                                self.message = Some((
                                    Level::Info,
                                    format!("{} isn't plain text, so it was saved for you to open", d.file_name),
                                    None,
                                ));
                                actions.push(Action::SaveBytes { name: d.file_name, data: d.bytes });
                            }
                        },
                    }
                }
            }
        }
    }

    /// Every frame, shown or not: replies from the workers, `--test-library`.
    pub fn update(&mut self, ctx: &egui::Context, cfg: &mut Config, actions: &mut Vec<Action>) {
        if self.offline != Some(cfg.library.offline) && self.svc.is_some() {
            self.offline = Some(cfg.library.offline);
            let off = cfg.library.offline;
            self.service().set_offline(off);
            if !off {
                self.thumbs.retain(|id, tex| id.starts_with("local:") || tex.is_some());
            }
            self.clear_online_artwork_queue();
        }
        self.poll(ctx, cfg, actions);
        self.poll_local(ctx);
        self.match_titles();
        self.apply_image_settings(cfg);
        self.cover_window(ctx);
        self.run_autoplay(cfg);
        if self.busy() {
            // Replies wake the UI; this keeps the elapsed-time text moving.
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        actions.append(&mut self.out);
    }

    /// The library tab: search, results and the details of the selected
    /// title. In a narrow dock the details go below the list.
    pub fn ui(&mut self, ui: &mut egui::Ui, cfg: &mut Config, actions: &mut Vec<Action>) {
        if self.svc.is_none() {
            let off = cfg.library.offline;
            self.service().set_offline(off);
            self.offline = Some(off);
            self.service().open_catalogue();
        }
        let catalogue = self.service().catalogue_state().info;
        if catalogue != self.seen_catalogue {
            self.seen_catalogue = catalogue;
            self.seq = self.service().invalidate_search();
            self.page = None;
            self.search_error = None;
            self.searching = false;
            self.local.search_at = None;
            if self.autoplay.is_some() && self.autoplay_stage == 1 && self.seen_catalogue.is_some() {
                self.search(cfg, 0, false);
            }
        }
        self.layout(ui, cfg);
        actions.append(&mut self.out);
    }

    /// What the library knows about a title's controls ("Kempston
    /// Joystick", "Redefineable keys"...), and its instructions text.
    pub fn controls_of(&self, id: &str) -> (Vec<String>, bool) {
        let controls = self.entries.get(id).map(|e| e.controls.clone()).unwrap_or_default();
        (controls, self.texts.contains_key(id))
    }

    /// Show the instructions of a title (if they were fetched).
    pub fn show_instructions(&mut self, id: &str) -> bool {
        if self.texts.contains_key(id) {
            self.show_text = Some(id.to_string());
            self.text_open = true;
            true
        } else {
            false
        }
    }

    pub fn text_title(&self) -> String {
        match self.show_text.as_ref().and_then(|id| self.entries.get(id)) {
            Some(e) => format!("Instructions: {}", e.title),
            None => "Instructions".into(),
        }
    }

    /// Where the data comes from, and online or not; it wraps when narrow.
    fn footer(&mut self, ui: &mut egui::Ui, cfg: &Config) {
        if self.local_footer(ui) {
            return;
        }
        let dir = self.svc.as_ref().map(|s| s.cache_dir()).unwrap_or_else(lib::default_cache_dir);
        let tip = format!(
            "{ATTRIBUTION}\nCache: {}\nNetwork requests this session: {}",
            dir.display(),
            self.svc.as_ref().map_or(0, |s| s.requests_made())
        );
        layout::wrap_row(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let state = if cfg.library.offline { "Offline" } else { "Online" };
            ui.label(RichText::new(state).small().weak()).on_hover_text(tip);
            ui.label(RichText::new("· Data:").small().weak());
            ui.hyperlink_to(RichText::new("ZXDB").small(), "https://github.com/zxdb/ZXDB");
            if !self.has_catalogue() {
                ui.label(RichText::new("via").small().weak());
                ui.hyperlink_to(RichText::new("ZXInfo").small(), "https://zxinfo.dk");
            }
            ui.label(RichText::new("· Files:").small().weak());
            ui.hyperlink_to(RichText::new("Spectrum Computing").small(), "https://spectrumcomputing.co.uk");
            ui.label(RichText::new("/").small().weak());
            ui.hyperlink_to(RichText::new("World of Spectrum").small(), "https://worldofspectrum.net");
        });
    }

    fn details(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        if let Some((level, text, page)) = self.message.clone() {
            layout::wrap_row(ui, |ui| {
                let c = match level {
                    Level::Error | Level::Warning => warn_colour(ui),
                    Level::Info => ui.visuals().text_color(),
                };
                ui.label(RichText::new(text).color(c));
                if let Some(url) = page
                    && ui.button("🌐 Open web page").clicked()
                {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
                if ui.small_button("✖").clicked() {
                    self.message = None;
                }
            });
            ui.separator();
        }
        if self.local_details(ui, cfg) {
            return;
        }
        let Some(id) = self.selected.clone() else {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new("Pick a game to see it here.").weak());
            });
            return;
        };
        if self.loading.contains(&id) {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Getting the details…");
            });
            return;
        }
        if let Some(e) = self.errors.get(&id).cloned() {
            layout::banner(ui, true, &format!("The details didn't load. {}", friendly(&e)), Some(&e.to_string()), None);
            if ui.button("Try again").clicked() {
                self.select(&id);
            }
            return;
        }
        let Some(entry) = self.entries.get(&id).cloned() else { return };
        egui::ScrollArea::vertical().id_salt("lib-details").auto_shrink([false, false]).show(ui, |ui| {
            layout::clear_of_bar(ui);
            self.entry_view(ui, cfg, &entry);
        });
    }

    fn entry_view(&mut self, ui: &mut egui::Ui, cfg: &mut Config, e: &Arc<Entry>) {
        ui.horizontal_top(|ui| {
            layout::title_heading(ui, &e.title);
            let fav = cfg.library.is_favourite(&e.id);
            let star = if fav { "★" } else { "☆" };
            if ui
                .button(RichText::new(star).size(18.0))
                .on_hover_text(if fav { "Remove from favourites" } else { "Add to favourites" })
                .clicked()
            {
                cfg.library.toggle_favourite(item_of(e));
            }
        });
        // The facts, and the cover beside them (below them when narrow).
        let avail = ui.available_width();
        let facts = |ui: &mut egui::Ui| {
            let vw = layout::fact_width(ui.available_width());
            egui::Grid::new("lib-facts").num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
                let fact = |ui: &mut egui::Ui, k: &str, v: String| layout::fact_row(ui, k, v, vw);
                fact(ui, "Year", e.year.map(|y| y.to_string()).unwrap_or_default());
                fact(ui, "Publisher", e.publishers.join(", "));
                fact(ui, "Authors", e.authors.join(", "));
                let genre = [&e.genre_type, &e.genre_subtype].iter().filter_map(|g| g.as_deref()).collect::<Vec<_>>();
                fact(ui, "Genre", if genre.is_empty() { e.genre.clone().unwrap_or_default() } else { genre.join(": ") });
                fact(ui, "Machine", e.machine_type.clone().unwrap_or_default());
                fact(ui, "Players", e.players.map(|p| p.to_string()).unwrap_or_default());
                fact(ui, "Controls", e.controls.join(", "));
                fact(ui, "Hardware", e.requires_hardware.join(", "));
                fact(ui, "Language", e.language.clone().unwrap_or_default());
                fact(ui, "Score", e.score.map(|s| format!("{s:.1} ({} votes)", e.votes.unwrap_or(0))).unwrap_or_default());
                ui.label(RichText::new("Availability").weak());
                let ok = e.availability.is_distributable();
                let text = if ok { "Free to download".to_string() } else { e.availability.as_str().to_string() };
                ui.label(RichText::new(text).color(if ok { good_colour(ui) } else { warn_colour(ui) }))
                    .on_hover_text(e.availability.as_str());
                ui.end_row();
            });
        };
        if avail >= 520.0 && !e.covers.is_empty() {
            ui.horizontal_top(|ui| {
                let cover_w = (avail * 0.4).min(260.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(avail - cover_w - 12.0, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    facts,
                );
                self.cover_view(ui, e, 230.0);
            });
        } else {
            facts(ui);
            ui.add_space(6.0);
            self.cover_view(ui, e, (avail / 0.7 * 0.8).min(230.0));
        }
        ui.separator();
        self.play_section(ui, cfg, e);
        ui.separator();

        // Screens, side by side when there is room.
        let shots: Vec<_> = [ScreenKind::Loading, ScreenKind::Running]
            .into_iter()
            .filter(|k| e.screens.iter().any(|s| s.kind == *k))
            .collect();
        if !shots.is_empty() {
            ui.add_space(4.0);
            let room = ui.available_width();
            let w = ((room - 8.0) / shots.len() as f32).clamp(160.0, 540.0).min(room);
            let aspect = layout::pixel_aspect(cfg);
            layout::wrap_row(ui, |ui| {
                for k in shots {
                    match self.screens.get(&(e.id.clone(), k)) {
                        Some(Ok(t)) => {
                            layout::screen_image(ui, t, w, aspect)
                                .on_hover_text(if k == ScreenKind::Loading { "Loading screen" } else { "In game" });
                        }
                        Some(Err(err)) => {
                            // Smaller than a screen: nothing to look at.
                            let (rect, r) = ui.allocate_exact_size(egui::vec2(w, (w * 0.3).max(48.0)), egui::Sense::hover());
                            ui.painter().rect_filled(rect, 3.0, ui.visuals().faint_bg_color);
                            layout::paint_note(ui, rect, &picture_problem(err, "Screens"));
                            r.on_hover_text(err.as_str());
                        }
                        None => {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(w, w * 0.75), egui::Sense::hover());
                            ui.painter().rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
                            ui.put(rect, egui::Spinner::new());
                        }
                    }
                }
            });
        }
        for (title, text) in [("Remarks", &e.remarks), ("Known errors", &e.known_errors)] {
            if let Some(t) = text {
                egui::CollapsingHeader::new(title).id_salt(("lib", title, &e.id)).show(ui, |ui| {
                    ui.label(t.as_str());
                });
            }
        }
        ui.separator();
        self.extras(ui, e);
    }

    fn play_section(&mut self, ui: &mut egui::Ui, cfg: &mut Config, e: &Arc<Entry>) {
        if let Some(reason) = e.download_refusal() {
            ui.label(RichText::new(format!("This one can't be downloaded: {reason}.")).color(warn_colour(ui)));
            ui.label(
                RichText::new("Ferrite only downloads games whose owners allow it. Spectrum Computing may say where to find it.")
                    .small()
                    .weak(),
            );
            if ui.button(RichText::new("🌐 Open on Spectrum Computing").size(16.0)).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&e.web_page));
            }
            return;
        }
        let Some(svc) = &self.svc else { return };
        let Some(file) = svc.best_file(e).cloned() else {
            ui.label(RichText::new("There's no game file to play for this title.").weak());
            return;
        };
        let cached = svc.is_cached(&file);
        let settings = svc.recommended(e);
        let model = lib::model(&settings.model);
        let joystick = settings.joystick.as_deref().and_then(lib::joystick);
        layout::wrap_row(ui, |ui| {
            if let Some(m) = model {
                ui.checkbox(&mut cfg.library.set_model, format!("Use the {}", m.name()));
            }
            if let Some(j) = joystick {
                ui.checkbox(&mut cfg.library.set_joystick, format!("Joystick: {}", j.label()))
                    .on_hover_text("Gamepads and the arrow keys (with the fire key) drive this joystick");
            } else if !e.controls.is_empty() {
                ui.label(RichText::new("Keyboard only").weak());
            }
        });
        for n in &settings.needs {
            match lib::need(n, &settings.model) {
                Need::Fix(f) => {
                    let on = self.fixes.entry(f).or_insert(true);
                    ui.checkbox(on, f.label()).on_hover_text(format!("The game needs: {n}"));
                }
                Need::Warning(w) => {
                    ui.label(RichText::new(format!("⚠ {w}")).color(warn_colour(ui)));
                }
            }
        }
        if file.kind == FileKind::TrDosDisk && !settings.needs.iter().any(|n| n == zx_library::needs::TRDOS) {
            let on = self.fixes.entry(Fix::BetaDisk).or_insert(true);
            ui.checkbox(on, Fix::BetaDisk.label());
        }
        let busy = self
            .pending
            .iter()
            .find(|p| p.id == e.id && p.purpose == Purpose::Play)
            .map(|p| (p.file.clone(), p.size, p.started));
        ui.horizontal(|ui| {
            if let Some((file, size, started)) = &busy {
                ui.spinner();
                let size = size.map(|s| format!(" ({})", lib::size_text(s))).unwrap_or_default();
                ui.label(format!(
                    "Downloading {}{size}… {:.0} s",
                    file.rsplit('/').next().unwrap_or(file),
                    started.elapsed().as_secs_f32()
                ));
            } else {
                let label = if cached || cfg.library.offline {
                    "▶ Play".to_string()
                } else {
                    format!("▶ Play  (download {})", file.size.map(lib::size_text).unwrap_or_default())
                };
                let play = ui
                    .add(egui::Button::new(RichText::new(label).size(18.0).strong()).min_size(egui::vec2(170.0, 38.0)));
                if play.clicked() {
                    self.play_entry(cfg, e);
                }
            }
        });
        let mut note = format!("{} · {}", file.file_name(), kind_label(file.kind));
        if let Some(s) = file.size {
            note += &format!(" · {}", lib::size_text(s));
        }
        if cached {
            note += " · already downloaded";
        }
        ui.label(RichText::new(note).small().weak());
    }

    /// Play a catalogue title: its best file with the recommended machine,
    /// joystick and hardware (as the details have them ticked).
    fn play_entry(&mut self, cfg: &mut Config, e: &Arc<Entry>) {
        let Some(svc) = &self.svc else { return };
        if let Some(reason) = e.download_refusal() {
            self.message = Some((Level::Info, format!("{} can't be downloaded: {reason}.", e.title), Some(e.web_page.clone())));
            return;
        }
        let Some(file) = svc.best_file(e).cloned() else {
            self.message = Some((Level::Info, format!("There is no file to play for {}.", e.title), None));
            return;
        };
        let settings = svc.recommended(e);
        let mut fixes = Vec::new();
        for n in &settings.needs {
            if let Need::Fix(f) = lib::need(n, &settings.model)
                && *self.fixes.entry(f).or_insert(true)
            {
                fixes.push(f);
            }
        }
        if file.kind == FileKind::TrDosDisk
            && !settings.needs.iter().any(|n| n == zx_library::needs::TRDOS)
            && *self.fixes.entry(Fix::BetaDisk).or_insert(true)
        {
            fixes.push(Fix::BetaDisk);
        }
        let plan = Plan {
            item: item_of(e),
            model: lib::model(&settings.model).filter(|_| cfg.library.set_model),
            joystick: settings.joystick.as_deref().and_then(lib::joystick).filter(|_| cfg.library.set_joystick),
            fixes,
        };
        self.download(e, &file, Purpose::Play, Some(plan));
    }

    /// ▶ Play on a catalogue card: plays now when the details are in,
    /// else fetches them and plays when they arrive.
    fn play_catalogue(&mut self, cfg: &mut Config, id: &str) {
        if let Some(e) = self.entries.get(id).cloned() {
            self.play_entry(cfg, &e);
            return;
        }
        self.play_when_ready = Some(id.to_string());
        if self.loading.insert(id.to_string()) {
            self.errors.remove(id);
            self.service().details(id);
        }
    }

    fn extras(&mut self, ui: &mut egui::Ui, e: &Arc<Entry>) {
        let Some(svc) = &self.svc else { return };
        let (instructions, pokes) = (svc.instructions(e), svc.pokes(e));
        let refused = e.download_refusal().is_some();
        let mut get = None;
        layout::wrap_row(ui, |ui| {
            if let Some(f) = &instructions {
                let have = self.texts.contains_key(&e.id);
                let busy = self.pending.iter().any(|p| p.id == e.id && p.purpose == Purpose::Instructions);
                if ui.add_enabled(!refused && !busy, egui::Button::new("📄 Instructions")).clicked() {
                    if have {
                        self.show_text = Some(e.id.clone());
                        self.text_open = true;
                    } else {
                        get = Some((f.clone(), Purpose::Instructions));
                    }
                }
            }
            if let Some(f) = &pokes {
                let busy = self.pending.iter().any(|p| p.id == e.id && p.purpose == Purpose::Pokes);
                if ui
                    .add_enabled(!refused && !busy && !self.pokes.contains_key(&e.id), egui::Button::new("🔧 POKEs"))
                    .on_hover_text("Cheats (infinite lives...) from ZXDB")
                    .clicked()
                {
                    get = Some((f.clone(), Purpose::Pokes));
                }
            }
            ui.toggle_value(&mut self.show_files, format!("📁 Files ({})", e.files.len() + e.additional.len()));
            if ui.button("🌐 Spectrum Computing").on_hover_text(&e.web_page).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&e.web_page));
            }
        });
        if let Some((f, purpose)) = get {
            self.download(e, &f, purpose, None);
        }
        if let Some((name, data, names)) = self.pokes.get(&e.id).cloned() {
            egui::CollapsingHeader::new(format!("POKEs ({})", names.len()))
                .id_salt(("lib-pokes", &e.id))
                .default_open(true)
                .show(ui, |ui| {
                    for n in &names {
                        ui.label(format!("• {n}"));
                    }
                    if ui
                        .button("Load into Cheats…")
                        .on_hover_text("Load the game first: loading a program clears the cheats")
                        .clicked()
                    {
                        self.out.push(Action::LoadCheatsData { name: name.clone(), data: data.clone() });
                    }
                });
        }
        if self.show_files {
            self.files(ui, e, refused);
        }
    }

    fn files(&mut self, ui: &mut egui::Ui, e: &Arc<Entry>, refused: bool) {
        let mut get = None;
        egui::Grid::new(("lib-files", &e.id)).num_columns(4).striped(true).spacing([10.0, 4.0]).show(ui, |ui| {
            for f in e.files.iter().chain(&e.additional) {
                ui.label(RichText::new(kind_label(f.kind)).small().weak());
                let mut name = RichText::new(f.file_name());
                if self.svc.as_ref().is_some_and(|s| s.is_cached(f)) {
                    name = name.strong();
                }
                let mut tip = format!("{}\n{}", f.type_name, f.path);
                for x in [&f.origin, &f.comments, &f.language].into_iter().flatten() {
                    tip += &format!("\n{x}");
                }
                ui.label(name).on_hover_text(tip);
                ui.label(RichText::new(f.size.map(lib::size_text).unwrap_or_default()).small());
                ui.horizontal(|ui| {
                    let busy = self.pending.iter().any(|p| p.id == e.id && p.file == f.path);
                    let ok = !refused && !busy;
                    if f.kind.is_program() && ui.add_enabled(ok, egui::Button::new("Load").small()).clicked() {
                        get = Some((f.clone(), Purpose::Load));
                    }
                    if ui.add_enabled(ok, egui::Button::new("Save…").small()).clicked() {
                        get = Some((f.clone(), Purpose::Save));
                    }
                    if busy {
                        ui.spinner();
                    }
                });
                ui.end_row();
            }
        });
        if refused {
            ui.label(RichText::new("These files may not be downloaded.").small().color(warn_colour(ui)));
        }
        if let Some((f, purpose)) = get {
            self.download(e, &f, purpose, None);
        }
    }

    /// The Instructions tab.
    pub fn text_ui(&mut self, ui: &mut egui::Ui) {
        let Some(text) = self.show_text.as_ref().and_then(|id| self.texts.get(id)) else {
            ui.label(RichText::new("No instructions to show.").weak());
            return;
        };
        egui::ScrollArea::vertical().id_salt("lib-text").auto_shrink([false, false]).show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).monospace()).wrap());
        });
    }

    /// `--test-library QUERY`: search, select the first downloadable hit,
    /// play it.
    fn run_autoplay(&mut self, cfg: &mut Config) {
        let Some(q) = self.autoplay.clone() else { return };
        match self.autoplay_stage {
            0 => {
                self.open = true;
                if let Some(id) = q.strip_prefix("id:") {
                    self.select(id);
                    self.autoplay_stage = 2;
                } else {
                    self.query.text = q;
                    self.search(cfg, 0, false);
                    self.autoplay_stage = 1;
                }
            }
            1 if !self.searching => {
                let hit =
                    self.page.as_ref().and_then(results::BrowseResults::first_playable);
                match hit {
                    Some(id) => {
                        self.select(&id);
                        self.autoplay_stage = 2;
                    }
                    None => {
                        log::error!("library test: no downloadable hit ({:?})", self.search_error);
                        self.autoplay = None;
                    }
                }
            }
            2 => {
                let Some(id) = self.selected.clone() else { return };
                if let Some(e) = self.entries.get(&id).cloned() {
                    let Some(svc) = &self.svc else { return };
                    let Some(file) = svc.best_file(&e).cloned() else {
                        log::error!("library test: no program file");
                        self.autoplay = None;
                        return;
                    };
                    let s = svc.recommended(&e);
                    let plan = Plan {
                        item: item_of(&e),
                        model: lib::model(&s.model),
                        joystick: s.joystick.as_deref().and_then(lib::joystick),
                        fixes: Vec::new(),
                    };
                    log::info!("library test: playing {} ({})", e.title, file.file_name());
                    self.download(&e, &file, Purpose::Play, Some(plan));
                    self.autoplay_stage = 3;
                } else if let Some(err) = self.errors.get(&id) {
                    log::error!("library test: {err}");
                    self.autoplay = None;
                }
            }
            3 if self.pending.is_empty() => {
                if let Some((_, m, _)) = &self.message {
                    log::error!("library test: {m}");
                }
                self.autoplay = None;
            }
            _ => {}
        }
    }
}

// ------------------------------------------------------------ catalogue

/// Why a screen or cover is not shown, calmly (the detail goes in the
/// tooltip): "Screens aren't downloaded while offline".
fn picture_problem(err: &str, what: &str) -> String {
    let e = err.to_ascii_lowercase();
    if e.contains("offline") {
        format!("{what} aren't downloaded while offline")
    } else if e.contains("404") || e.contains("not found") {
        format!("{} isn't on the archive", if what == "Covers" { "This cover" } else { "This screen" })
    } else if e.contains("network") || e.contains("timed out") || e.contains("connection") {
        "Can't reach the archive right now".into()
    } else if e.contains("decode") || e.contains("format") || e.contains("image") {
        "This picture can't be shown".into()
    } else {
        "Not available right now".into()
    }
}

/// "12.3 MB".
fn mb(n: u64) -> String {
    format!("{:.1} MB", n as f64 / 1_048_576.0)
}

/// "44,896".
fn thousands(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A catalogue error in plain words.
fn catalogue_error(e: &LibError) -> String {
    match e {
        LibError::Network(m) if m.starts_with("offline") => "Offline mode is on: nothing was downloaded.".into(),
        LibError::Network(_) => "Could not reach GitHub to get the catalogue. Check the connection and try again.".into(),
        LibError::Http { status, .. } => format!("GitHub refused the catalogue download (HTTP {status}). Try again later."),
        LibError::NotFound(_) => "The catalogue file is not on GitHub any more.".into(),
        LibError::Parse(m) => format!("The catalogue could not be read: {m}"),
        LibError::Io(m) => format!("The catalogue could not be saved in the cache: {m}"),
        e => e.to_string(),
    }
}

/// The catalogue job's stage in words, and how far it is (None: unknown).
fn catalogue_stage(job: lib::CatalogueJob, phase: lib::Phase, done: u64, total: u64, titles: Option<u32>) -> (String, Option<f32>) {
    let titles = titles.map(|n| format!("{} ", thousands(n))).unwrap_or_default();
    match (job, phase) {
        // Opening one already here: read and indexed again when its index
        // is missing (no download, so no step numbers).
        (lib::CatalogueJob::Open, lib::Phase::Read) => (
            format!("Reading the {titles}titles…"),
            (total > 0).then(|| (done as f32 / total as f32).clamp(0.0, 1.0)),
        ),
        (lib::CatalogueJob::Open, lib::Phase::Index) => ("Making the search index…".into(), None),
        (lib::CatalogueJob::Open, _) => ("Opening the catalogue…".into(), None),
        (lib::CatalogueJob::Check, _) => ("Checking for a newer catalogue…".into(), None),
        (lib::CatalogueJob::Remove, _) => ("Removing the catalogue…".into(), None),
        (_, lib::Phase::Download) if total > 0 => (
            format!("Step 1 of 3 · Downloading {} / {} MB", done >> 20, total.div_ceil(1 << 20)),
            Some((done as f32 / total as f32).clamp(0.0, 1.0)),
        ),
        (_, lib::Phase::Download) => (format!("Step 1 of 3 · Downloading {} MB", done >> 20), None),
        (_, lib::Phase::Read) => (
            format!("Step 2 of 3 · Reading the {titles}titles…"),
            (total > 0).then(|| (done as f32 / total as f32).clamp(0.0, 1.0)),
        ),
        (_, lib::Phase::Index) => ("Step 3 of 3 · Making the search index…".into(), None),
    }
}

impl LibraryWindow {
    /// The local ZXDB catalogue above the results: the download (only on
    /// a click), its progress by stage with Cancel, or its date, size and
    /// counts with Check, Remove (asks first) and Clear cached images.
    fn catalogue_bar(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        let Some(svc) = self.svc.as_ref() else { return };
        let st = svc.catalogue_state();
        let offline = cfg.library.offline;
        let mut todo: Option<fn(&LibraryService)> = None;
        let mut confirm = self.confirm_remove;
        egui::Frame::new()
            .fill(ui.visuals().faint_bg_color)
            .inner_margin(egui::Margin::symmetric(8, 6))
            .corner_radius(4.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(job) = st.job {
                    let (phase, done, total) = svc.catalogue_progress();
                    let (text, frac) = catalogue_stage(job, phase, done, total, st.info.as_ref().map(|i| i.entries));
                    layout::wrap_row(ui, |ui| {
                        ui.spinner();
                        ui.label(text);
                    });
                    ui.horizontal(|ui| {
                        // (Without a measure, the spinner alone says it is working.)
                        if let Some(f) = frac {
                            let w = (ui.available_width() - 90.0).clamp(60.0, 360.0);
                            ui.add(egui::ProgressBar::new(f).desired_width(w).show_percentage());
                        }
                        if job == lib::CatalogueJob::Download
                            && ui.button("Cancel").on_hover_text("Stop; the catalogue you had stays").clicked()
                        {
                            todo = Some(LibraryService::cancel_catalogue);
                        }
                    });
                    ui.label(RichText::new("You can keep browsing your folders meanwhile.").small().weak());
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                    return;
                }
                match &st.info {
                    None => {
                        cut_label(ui, RichText::new("No catalogue yet").strong()).on_hover_text(
                            "Until you get it, search asks the ZXInfo service. With it, search and details \
                             work offline.",
                        );
                        ui.label(
                            RichText::new("Every Spectrum title, from ZXDB on GitHub. Downloaded only when you click.")
                                .small()
                                .weak(),
                        );
                        let label = format!("⬇ Get the catalogue ({CATALOGUE_APPROX_MB} MB)");
                        let r = ui.add_enabled(!offline, egui::Button::new(label));
                        let r = if offline {
                            r.on_disabled_hover_text("You're offline: go online to download")
                        } else {
                            r.on_hover_text(format!("Downloads {} once, into the cache", zx_library::CATALOGUE_URL))
                        };
                        if r.clicked() {
                            todo = Some(LibraryService::download_catalogue);
                        }
                    }
                    Some(info) => {
                        let date = info.dump_date.as_deref().unwrap_or("an unknown date");
                        cut_label(
                            ui,
                            format!(
                                "Catalogue of {date} · {} · {} titles, {} free to download",
                                mb(info.source_size),
                                thousands(info.entries),
                                thousands(info.available)
                            ),
                        )
                        .on_hover_text(format!(
                            "A copy of ZXDB (github.com/zxdb/ZXDB) on this computer: search runs on it, offline.\n\
                             Index: {} in the cache.",
                            mb(info.index_size)
                        ));
                        layout::wrap_row(ui, |ui| {
                            match &st.check {
                                Some(lib::CatalogueCheck::UpToDate) => {
                                    ui.label(RichText::new("✔ Up to date").color(good_colour(ui)));
                                }
                                Some(lib::CatalogueCheck::Newer { size }) => {
                                    let what = size.map(|s| format!(" ({})", mb(s))).unwrap_or_default();
                                    ui.label(RichText::new(format!("A newer one is out{what}")).color(warn_colour(ui)));
                                    if ui.add_enabled(!offline, egui::Button::new("⬇ Update")).clicked() {
                                        todo = Some(LibraryService::download_catalogue);
                                    }
                                }
                                None => {
                                    let r = ui.add_enabled(!offline, egui::Button::new("Check for updates"));
                                    if r.on_disabled_hover_text("You're offline").clicked() {
                                        todo = Some(LibraryService::check_catalogue);
                                    }
                                }
                            }
                            if confirm {
                                ui.label(RichText::new("Remove the catalogue?").color(warn_colour(ui)));
                                if ui.button("Remove").on_hover_text("Deletes the ZXDB copy and its index").clicked() {
                                    todo = Some(LibraryService::remove_catalogue);
                                    confirm = false;
                                }
                                if ui.button("Keep it").clicked() {
                                    confirm = false;
                                }
                            } else if ui
                                .button("Remove…")
                                .on_hover_text("Delete the catalogue from this computer (you can get it again)")
                                .clicked()
                            {
                                confirm = true;
                            }
                            let images = svc.image_cache_size();
                            if images > 0
                                && ui
                                    .button(format!("Clear cached images ({})", mb(images)))
                                    .on_hover_text(format!(
                                        "Delete the cached screens, covers and card pictures (kept up to {} MB; \
                                         the least used go first). Downloaded games stay.",
                                        cfg.library.image_cache_mb
                                    ))
                                    .clicked()
                            {
                                todo = Some(LibraryService::clear_image_cache);
                            }
                        });
                    }
                }
                if let Some(e) = &st.error {
                    ui.label(RichText::new(catalogue_error(e)).color(ui.visuals().error_fg_color))
                        .on_hover_text(e.to_string());
                }
            });
        ui.add_space(4.0);
        self.confirm_remove = confirm;
        if let Some(f) = todo {
            f(svc);
        }
    }

    /// A local catalogue is in use (search runs on it).
    fn has_catalogue(&self) -> bool {
        self.svc.as_ref().is_some_and(|s| s.catalogue_state().info.is_some())
    }
}

// ------------------------------------------------------------ covers

impl LibraryWindow {
    /// The image cache cap and the card picture, given to the service when
    /// they change. A new picture choice only refreshes visible artwork.
    fn apply_image_settings(&mut self, cfg: &Config) {
        let want = (cfg.library.image_cache_mb, cfg.library.thumbnail_picture);
        let Some(svc) = &self.svc else { return };
        if self.image_settings == Some(want) {
            return;
        }
        let changed_picture = self.image_settings.is_some_and(|(_, p)| p != want.1);
        svc.set_image_cache_mb(want.0);
        svc.set_thumbnail_picture(want.1);
        self.image_settings = Some(want);
        if changed_picture {
            self.thumbs.retain(|id, _| id.starts_with("local:"));
            self.clear_online_artwork_queue();
        }
    }

    fn cover_view(&mut self, ui: &mut egui::Ui, e: &Arc<Entry>, h: f32) {
        if e.covers.is_empty() {
            return;
        }
        let has_back = e.covers.iter().any(|c| c.side == lib::CoverSide::Back);
        let flipped = has_back && self.cover_flipped.contains(&e.id);
        let side = if flipped { lib::CoverSide::Back } else { lib::CoverSide::Front };
        let key = (e.id.clone(), side);
        ui.vertical(|ui| {
            match self.covers.get(&key) {
                Some(Ok(t)) => {
                    // Fit the room left beside the facts, keeping the aspect.
                    let s = t.size_vec2();
                    let aspect = s.x / s.y.max(1.0);
                    let w = (h * aspect).min(h * 1.6).min(ui.available_width().max(96.0));
                    let h = w / aspect;
                    let r = ui
                        .add(egui::Image::new((t.id(), egui::vec2(w, h))).sense(egui::Sense::click()))
                        .on_hover_text(if has_back { "Click to see the back" } else { "Click for full size" });
                    if r.clicked() {
                        if has_back {
                            if !self.cover_flipped.remove(&e.id) {
                                self.cover_flipped.insert(e.id.clone());
                            }
                        } else {
                            self.cover_full = Some(e.id.clone());
                        }
                    }
                }
                Some(Err(err)) => {
                    let w = (h * 0.7).min(ui.available_width());
                    let (rect, r) = ui.allocate_exact_size(egui::vec2(w, (h * 0.35).max(56.0)), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
                    layout::paint_note(ui, rect, &picture_problem(err, "Covers"));
                    r.on_hover_text(err.clone());
                }
                None => {
                    // A calm placeholder while it loads.
                    let (rect, _) = ui.allocate_exact_size(egui::vec2((h * 0.7).min(ui.available_width()), h), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
                    egui::Spinner::new().paint_at(ui, egui::Rect::from_center_size(rect.center(), egui::vec2(16.0, 16.0)));
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                }
            }
            ui.horizontal(|ui| {
                let what = if flipped { "Back cover" } else { "Cover" };
                ui.label(RichText::new(what).small().weak());
                if ui.small_button("⛶").on_hover_text("Front and back, full size").clicked() {
                    self.cover_full = Some(e.id.clone());
                }
            });
        });
    }

    /// Front and back covers full size, in a window of their own.
    fn cover_window(&mut self, ctx: &egui::Context) {
        let Some(id) = self.cover_full.clone() else { return };
        let title = self.entries.get(&id).map(|e| e.title.clone()).unwrap_or_default();
        let mut open = true;
        egui::Window::new(format!("Cover: {title}"))
            .open(&mut open)
            .default_size([900.0, 640.0])
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        for side in [lib::CoverSide::Front, lib::CoverSide::Back] {
                            if let Some(Ok(t)) = self.covers.get(&(id.clone(), side)) {
                                ui.add(egui::Image::new((t.id(), t.size_vec2())));
                            }
                        }
                    });
                });
            });
        if !open {
            self.cover_full = None;
        }
    }

    /// Under the Catalogue row of the sources column.
    fn zxdb_source_note(&mut self, ui: &mut egui::Ui) {
        let Some(svc) = self.svc.as_ref() else { return };
        let st = svc.catalogue_state();
        let text = if let Some(job) = st.job {
            let (phase, done, total) = svc.catalogue_progress();
            match (job, phase) {
                (lib::CatalogueJob::Download, lib::Phase::Download) if total > 0 => {
                    format!("Downloading {} / {} MB", done >> 20, total >> 20)
                }
                (lib::CatalogueJob::Download, lib::Phase::Download) => format!("Downloading {} MB", done >> 20),
                (lib::CatalogueJob::Download, _) => "Reading the titles…".into(),
                (lib::CatalogueJob::Open, _) => "Opening…".into(),
                (lib::CatalogueJob::Check, _) => "Checking…".into(),
                (lib::CatalogueJob::Remove, _) => "Removing…".into(),
            }
        } else {
            match &st.info {
                Some(i) => format!("ZXDB of {} · {} titles", i.dump_date.as_deref().unwrap_or("?"), thousands(i.entries)),
                None => "Get the catalogue".into(),
            }
        };
        ui.label(RichText::new(format!("   {text}")).small().weak());
    }

    /// The catalogue's first-run card: what it is, and the download button.
    fn zxdb_first_run_card(&mut self, ui: &mut egui::Ui, cfg: &Config) {
        ui.label(RichText::new("📚 Get the catalogue").strong().size(16.0));
        ui.label(
            "Every Spectrum title ever published, from ZXDB on GitHub. It's downloaded only when you click, \
             and then search works offline.",
        );
        ui.add_space(6.0);
        // Getting or opening it: the stage and the bar, in place of the button.
        if let Some(svc) = &self.svc
            && let Some(job) = svc.catalogue_state().job
        {
            let (phase, done, total) = svc.catalogue_progress();
            let (text, frac) = catalogue_stage(job, phase, done, total, None);
            layout::wrap_row(ui, |ui| {
                ui.spinner();
                ui.label(text);
            });
            if let Some(f) = frac {
                ui.add(egui::ProgressBar::new(f).desired_width(ui.available_width().min(300.0)).show_percentage());
            }
            if job == lib::CatalogueJob::Download && ui.button("Cancel").clicked() {
                svc.cancel_catalogue();
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            return;
        }
        let busy = self.svc.as_ref().is_some_and(|s| s.catalogue_state().job.is_some());
        let r = ui.add_enabled(
            !cfg.library.offline && !busy,
            egui::Button::new(format!("⬇ Get the catalogue ({CATALOGUE_APPROX_MB} MB)")),
        );
        let r = if cfg.library.offline { r.on_disabled_hover_text("Offline mode is on") } else { r };
        if r.clicked() {
            self.service().download_catalogue();
        }
    }
}

#[cfg(test)]
mod pane_tests {
    //! The pane drawn headless at the widths the user works at: nothing
    //! overlaps, nothing runs past the pane; the keyboard works without
    //! the pointer; the filter chips are remembered.

    use super::*;
    use std::path::PathBuf;
    use std::time::Duration;

    struct Pane {
        ctx: egui::Context,
        win: LibraryWindow,
        cfg: Config,
        dir: PathBuf,
        time: f64,
        actions: Vec<Action>,
        /// The right edge of everything the last frame laid out (widgets
        /// without text too, such as sliders).
        used: f32,
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ferrite-pane-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A 48K snapshot whose screen is a pattern.
    fn sna(fill: u8) -> Vec<u8> {
        let mut d = vec![0u8; 27];
        d.extend((0..6912).map(|i| if i < 6144 { fill ^ (i as u8) } else { 0x47 }));
        d.resize(27 + 49152, 0);
        d
    }

    impl Pane {
        fn new(name: &str, folders: bool) -> Pane {
            let dir = temp(name);
            let ctx = egui::Context::default();
            ctx.set_visuals(egui::Visuals::dark());
            crate::ui::style(&ctx);
            let mut win = LibraryWindow::default();
            win.set_cache_dir(dir.join("cache"));
            win.local.index_dir = Some(dir.join("index"));
            let mut cfg = Config::default();
            cfg.library.offline = true;
            if folders {
                let games = dir.join("games");
                std::fs::create_dir_all(&games).unwrap();
                // Invented titles, with long names and publishers.
                for (i, n) in [
                    "Alpha Attack (1984)(Pixel One).sna",
                    "Beta Blaster in the Caverns of the Very Long Title (1985)(A Publisher With A Long Name Ltd).sna",
                    "Gamma Run (1986)(Pixel One)(128K).sna",
                    "Delta Force Ten (1987)(Budget Soft).sna",
                    "Epsilon (1988)(Pixel One).dsk",
                    "Zeta Quest (1989)(Zed).sna",
                    "Eta (1990)(Zed)(48K).sna",
                ]
                .iter()
                .enumerate()
                {
                    std::fs::write(games.join(n), sna(i as u8 * 37)).unwrap();
                }
                cfg.library.folders = vec![games];
            }
            Pane { ctx, win, cfg, dir, time: 0.0, actions: Vec::new(), used: 0.0 }
        }

        /// A frame with the pane `width` wide in a wider window, placed as
        /// the dock places a tab (a child with its own rectangle and clip).
        fn frame(&mut self, width: f32, events: Vec<egui::Event>) -> egui::FullOutput {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width + 300.0, 720.0))),
                events,
                time: Some(self.time),
                ..Default::default()
            };
            self.time += 1.0 / 60.0;
            let ctx = self.ctx.clone();
            let (win, cfg, actions, used) = (&mut self.win, &mut self.cfg, &mut self.actions, &mut self.used);
            let mut out = ctx.run_ui(raw, |ui| {
                win.update(&ctx, cfg, actions);
                let pane = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 720.0));
                let mut child = ui.new_child(
                    egui::UiBuilder::new().max_rect(pane).layout(egui::Layout::top_down(egui::Align::Min)),
                );
                child.set_clip_rect(pane);
                win.ui(&mut child, cfg, actions);
                *used = child.min_rect().right();
            });
            out.textures_delta.clear();
            out
        }

        /// Widgets laid out past the pane's right side.
        fn overflow(&self, width: f32, state: &str) -> Option<String> {
            (self.used > width + 0.5)
                .then(|| format!("{state} @ {width}: the widgets reach {:.0}, past the pane", self.used))
        }

        /// Frames until the folders are read and their screens are in.
        fn settle(&mut self, width: f32) {
            for _ in 0..400 {
                self.frame(width, Vec::new());
                if self.win.local.titles_len() > 0 && !self.win.local_busy() && self.win.thumbs.len() >= 5 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            for _ in 0..30 {
                self.frame(width, Vec::new());
            }
        }

        fn key(&mut self, width: f32, key: egui::Key) {
            let ev = |pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(width, vec![ev(true)]);
            self.frame(width, vec![ev(false)]);
        }
    }

    impl Drop for Pane {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Every visible text of a frame: (text, its whole rectangle, the part
    /// shown).
    fn texts(out: &egui::FullOutput) -> Vec<(String, egui::Rect, egui::Rect)> {
        fn walk(shape: &egui::Shape, clip: egui::Rect, out: &mut Vec<(String, egui::Rect, egui::Rect)>) {
            match shape {
                egui::Shape::Text(t) => {
                    // Row by row: a label wrapped into a row of other
                    // widgets starts its first row after them.
                    let text = t.galley.text().trim().to_string();
                    for r in t.galley.rows.iter().filter(|r| !r.row.glyphs.is_empty()) {
                        let whole = r.rect_without_leading_space().translate(t.pos.to_vec2());
                        let shown = whole.intersect(clip);
                        if shown.is_positive() && t.opacity_factor > 0.05 && !text.is_empty() {
                            out.push((text.clone(), whole, shown));
                        }
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
                _ => {}
            }
        }
        let mut v = Vec::new();
        for s in &out.shapes {
            walk(&s.shape, s.clip_rect, &mut v);
        }
        v
    }

    /// No text runs past the pane's sides, and no two texts overlap.
    fn check(out: &egui::FullOutput, width: f32, state: &str) -> Vec<String> {
        let t = texts(out);
        let mut bad = Vec::new();
        for (s, whole, _) in &t {
            if whole.left() < -0.5 || whole.right() > width + 0.5 {
                bad.push(format!("{state} @ {width}: \"{s}\" runs past the pane ({:.0}..{:.0})", whole.left(), whole.right()));
            }
        }
        for i in 0..t.len() {
            for j in i + 1..t.len() {
                let (a, b) = (t[i].2.shrink(1.5), t[j].2.shrink(1.5));
                if a.is_positive() && b.is_positive() && a.intersects(b) {
                    bad.push(format!("{state} @ {width}: \"{}\" overlaps \"{}\"", t[i].0, t[j].0));
                }
            }
        }
        bad
    }

    const WIDTHS: [f32; 5] = [320.0, 400.0, 560.0, 800.0, 1200.0];

    #[test]
    fn no_overlap_at_any_width() {
        let mut bad = Vec::new();
        // First run: no folders, no catalogue.
        let mut p = Pane::new("first-run", false);
        for w in WIDTHS {
            for _ in 0..4 {
                p.frame(w, Vec::new());
            }
            let out = p.frame(w, Vec::new());
            bad.extend(check(&out, w, "first run"));
            bad.extend(p.overflow(w, "first run"));
            assert!(texts(&out).iter().any(|t| t.0.contains("Add a folder")), "the first-run cards show");
        }
        drop(p);
        // Folders: the grid, the list, no results, the details, the
        // sources, the catalogue without a catalogue (offline).
        let mut p = Pane::new("folders", true);
        p.settle(800.0);
        assert!(p.win.local.titles_len() >= 7, "{}", p.win.local.titles_len());
        let first = p.win.card_id(&p.cfg, 0).unwrap();
        for w in WIDTHS {
            let mut shot = |p: &mut Pane, state: &str| {
                for _ in 0..4 {
                    p.frame(w, Vec::new());
                }
                let out = p.frame(w, Vec::new());
                bad.extend(check(&out, w, state));
                bad.extend(p.overflow(w, state));
            };
            p.win.selected = None;
            p.cfg.library.list_view = false;
            shot(&mut p, "grid");
            p.cfg.library.list_view = true;
            shot(&mut p, "list");
            p.cfg.library.list_view = false;
            p.win.query.text = "nothing like this".into();
            shot(&mut p, "no results");
            p.win.query.text.clear();
            p.win.select(&first);
            shot(&mut p, "details");
            p.win.selected = None;
            if w < layout::WIDE {
                p.win.local.sources_open = true;
                shot(&mut p, "sources");
                p.win.local.sources_open = false;
            }
            p.win.local.source = Some(local::Source::Online);
            shot(&mut p, "catalogue offline");
            p.win.local.source = Some(local::Source::Folders);
        }
        assert!(bad.is_empty(), "{} problems:\n{}", bad.len(), bad.join("\n"));
    }

    #[test]
    fn wheel_scrolls_the_library_past_twenty_titles_without_selecting_a_game() {
        let w = 640.0;
        let mut p = Pane::new("library-wheel", false);
        let games = p.dir.join("games");
        std::fs::create_dir_all(&games).unwrap();
        for i in 0..96 {
            std::fs::write(games.join(format!("Library game {i:02}.sna")), []).unwrap();
        }
        p.cfg.library.folders = vec![games];
        p.cfg.library.thumbnails = false;
        let cards = |out: &egui::FullOutput| {
            texts(out).into_iter().filter_map(|(title, _, rect)| {
                title.strip_prefix("Library game ")?.parse::<usize>().ok().map(|index| (index, rect))
            }).collect::<Vec<_>>()
        };
        let mut first = Vec::new();
        for _ in 0..200 {
            first = cards(&p.frame(w, vec![]));
            if first.iter().any(|(index, _)| *index == 0) { break; }
            std::thread::sleep(Duration::from_millis(5));
        }
        let pointer = first.iter().find(|(index, _)| *index == 0).expect("first result").1.center();
        p.frame(w, vec![egui::Event::PointerMoved(pointer)]);
        for _ in 0..15 {
            p.frame(w, vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -180.0),
                source: egui::MouseWheelSource::Wheel,
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        let mut visible = Vec::new();
        for _ in 0..40 {
            visible = cards(&p.frame(w, vec![]));
        }
        assert!(visible.iter().any(|(index, _)| *index > 20), "{visible:?}");
        assert!(visible.iter().all(|(index, _)| *index != 0));
        assert!(p.win.selected.is_none());
    }

    #[test]
    fn keyboard_without_the_pointer() {
        let w = 1200.0;
        let mut p = Pane::new("keys", true);
        p.settle(w);
        let n = p.win.card_count(&p.cfg);
        assert!(n >= 7);
        let cols = p.win.local.cols;
        assert!(cols >= 2, "{cols}");
        let id = |p: &Pane, i: usize| p.win.card_id(&p.cfg, i);
        // A click in the pane earlier gave it the keys; the pointer is gone.
        let grid = egui::Id::unique(layout::GRID_ID);
        p.ctx.memory_mut(|m| m.request_focus(grid));
        p.key(w, egui::Key::ArrowRight);
        assert_eq!(p.win.local.cursor, id(&p, 0), "the first arrow focuses the first card");
        assert!(p.ctx.memory(|m| m.has_focus(egui::Id::unique(layout::GRID_ID))), "the grid holds the keys");
        p.key(w, egui::Key::ArrowRight);
        assert_eq!(p.win.local.cursor, id(&p, 1));
        p.key(w, egui::Key::ArrowDown);
        assert_eq!(p.win.local.cursor, id(&p, (1 + cols).min(n - 1)));
        p.key(w, egui::Key::ArrowUp);
        assert_eq!(p.win.local.cursor, id(&p, 1));
        assert!(p.ctx.memory(|m| m.has_focus(egui::Id::unique(layout::GRID_ID))), "arrows do not move focus away");
        p.key(w, egui::Key::End);
        assert_eq!(p.win.local.cursor, id(&p, n - 1));
        p.key(w, egui::Key::Home);
        assert_eq!(p.win.local.cursor, id(&p, 0));
        assert_eq!(p.win.selected, None, "arrows alone do not open the details");
        p.key(w, egui::Key::Space);
        assert_eq!(p.win.selected, id(&p, 0), "Space opens the details");
        p.key(w, egui::Key::ArrowRight);
        assert_eq!(p.win.selected, id(&p, 1), "wide, open details follow the focused card");
        p.actions.clear();
        p.key(w, egui::Key::Enter);
        let path = p.actions.iter().find_map(|a| match a {
            Action::OpenLocal { path, member: None } => Some(path),
            _ => None,
        }).expect("Enter plays the selected local file");
        let mut machine = zx::Machine::new(zx::Model::Spectrum48k);
        let info = machine.load_file(path.to_str().unwrap(), &std::fs::read(path).unwrap()).unwrap();
        // The launching grid stays visible. Its old click must not reclaim the keyboard.
        p.win.local.focused = true;
        let mut studio = super::super::Ui::new();
        studio.focus.set(&p.ctx, crate::ui::focus::Owner::Tool);
        studio.media_loaded(&p.ctx, info.kind);
        assert!(studio.focus.spectrum_has_keys());
        p.frame(w, Vec::new());
        assert!(p.ctx.memory(|m| m.focused().is_none()), "the Library reclaimed focus after Play");
        p.ctx.memory_mut(|m| m.request_focus(grid));
        p.key(w, egui::Key::Escape);
        assert_eq!(p.win.selected, None, "Esc closes the details");
        // `/` focuses the search (and is not typed into it); Esc gives the
        // keys back to the grid.
        p.frame(w, vec![egui::Event::Text("/".into())]);
        p.frame(w, Vec::new());
        assert!(p.ctx.memory(|m| m.has_focus(egui::Id::unique(layout::SEARCH_ID))));
        assert_eq!(p.win.query.text, "");
        p.frame(w, vec![egui::Event::Text("gam".into())]);
        assert_eq!(p.win.query.text, "gam");
        p.key(w, egui::Key::Escape);
        assert_eq!(p.win.query.text, "", "Esc clears the search");
        p.key(w, egui::Key::Escape);
        assert!(p.ctx.memory(|m| m.has_focus(egui::Id::unique(layout::GRID_ID))));
        // A click elsewhere takes the keys away.
        p.win.local.pane = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(10.0, 10.0)));
        p.win.local.focused = false;
        let before = p.win.local.cursor.clone();
        p.ctx.memory_mut(|m| m.surrender_focus(egui::Id::unique(layout::GRID_ID)));
        p.key(w, egui::Key::ArrowRight);
        assert_eq!(p.win.local.cursor, before, "keys stay with what has focus");
    }

    #[test]
    fn grid_steps() {
        use egui::Key::*;
        let s = |cur, n, cols, key| layout::grid_step(cur, n, cols, 3, key);
        assert_eq!(s(None, 10, 4, ArrowDown), Some(0));
        assert_eq!(s(Some(0), 10, 4, ArrowRight), Some(1));
        assert_eq!(s(Some(0), 10, 4, ArrowLeft), Some(0));
        assert_eq!(s(Some(1), 10, 4, ArrowDown), Some(5));
        assert_eq!(s(Some(8), 10, 4, ArrowDown), Some(9));
        assert_eq!(s(Some(5), 10, 4, ArrowUp), Some(1));
        assert_eq!(s(Some(5), 10, 4, Home), Some(0));
        assert_eq!(s(Some(5), 10, 4, End), Some(9));
        assert_eq!(s(Some(0), 10, 1, PageDown), Some(3));
        assert_eq!(s(Some(3), 0, 4, ArrowDown), None);
        assert_eq!(s(Some(3), 10, 4, Enter), None);
    }

    #[test]
    fn chips_are_remembered() {
        let mut p = Pane::new("chips", false);
        p.frame(800.0, Vec::new());
        p.win.local.filter.m128 = true;
        p.win.local.filter.tapes = true;
        p.win.local.sort = local::LocalSort::Newest;
        p.win.query.machine = MachineFilter::Plus3;
        p.win.query.genre = Some(zx_library::GENRE_TYPES[0].to_string());
        p.win.query.only_available = true;
        p.win.query.sort = Sort::YearNewest;
        p.win.local.only_mine = true;
        (p.win.years, p.win.year_from, p.win.year_to) = (true, 1984, 1987);
        p.win.save_chips(&mut p.cfg);
        // Through the config file and a new window (a restart).
        let text = toml::to_string_pretty(&p.cfg).unwrap();
        assert!(text.contains("[library.chips]"), "{text}");
        let cfg: Config = toml::from_str(&text).unwrap();
        let mut q = Pane::new("chips-2", false);
        q.cfg = cfg;
        q.frame(800.0, Vec::new());
        let w = &q.win;
        assert_eq!(w.local.filter, local::LocalFilter { m128: true, tapes: true, ..Default::default() });
        assert_eq!(w.local.sort, local::LocalSort::Newest);
        assert_eq!(w.query.machine, MachineFilter::Plus3);
        assert_eq!(w.query.genre.as_deref(), Some(zx_library::GENRE_TYPES[0]));
        assert!(w.query.only_available && w.local.only_mine);
        assert_eq!(w.query.sort, Sort::YearNewest);
        assert_eq!((w.years, w.year_from, w.year_to), (true, 1984, 1987));
        // An old config (no chips) loads with every chip off.
        let old: Config = toml::from_str("[library]\nsearch = \"x\"\n").unwrap();
        assert_eq!(old.library.chips, crate::config::LibraryChips::default());
    }

    #[test]
    fn friendly_picture_errors() {
        let e = "network error: offline: https://zxinfo.dk/media/pub/sinclair/screens/load/h/scr/X.scr not fetched";
        assert_eq!(picture_problem(e, "Screens"), "Screens aren't downloaded while offline");
        assert_eq!(picture_problem("HTTP 404 Not Found", "Covers"), "This cover isn't on the archive");
        assert!(!picture_problem("network error: connection refused", "Screens").contains("http"));
    }

    #[test]
    fn crisp_screens() {
        let area = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(600.0, 400.0));
        let scr = egui::vec2(256.0, 192.0);
        // Square pixels: twice, whole pixels.
        let r = layout::picture_rect(area, scr, true, 1.0, 1.0);
        assert_eq!(r.size(), egui::vec2(512.0, 384.0));
        // PAL: the same height, a little wider.
        let r = layout::picture_rect(area, scr, true, 1.0536, 1.0);
        assert_eq!(r.height(), 384.0);
        assert!((r.width() - 539.0).abs() < 1.0, "{}", r.width());
        // HiDPI (2 points per pixel): 2.5 points is 5 device pixels.
        let r = layout::picture_rect(area, scr, true, 1.0, 2.0);
        assert_eq!(r.height(), 192.0 * 2.0);
        let small = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 150.0));
        // Smaller than 1:1: shrunk to fit (smooth), keeping the aspect.
        let r = layout::picture_rect(small, scr, true, 1.0, 1.0);
        assert_eq!(r.size(), egui::vec2(200.0, 150.0));
        // A cover keeps its own aspect, never stretched to the card.
        let r = layout::picture_rect(small, egui::vec2(100.0, 150.0), false, 1.0536, 1.0);
        assert_eq!(r.size(), egui::vec2(100.0, 150.0));
    }
}
