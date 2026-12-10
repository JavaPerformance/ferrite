//! The Library's "My folders": the user's own folders of games beside the
//! catalogue. Folders are scanned and grouped into titles on worker
//! threads (`crate::folders`); the search box finds them by title,
//! publisher and year as you type, and Play opens the file as File > Open
//! does, so the machine is detected from it. The pane's layout is in
//! `library_layout.rs`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::RichText;

use super::layout::Card;
use super::{LibraryWindow, warn_colour};
use crate::config::{Config, LibItem};
use crate::folders::{self, FolderInfo, FolderService, LocalReply, ScanStats, ScreenJob, Title};
use crate::library as lib;
use crate::ui::Action;

/// Where the pane's titles come from (the sources column).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) enum Source {
    /// The catalogue (ZXDB: the local copy or the ZXInfo service).
    Online,
    Folders,
    Favourites,
    Recent,
}

impl Source {
    pub(super) fn id(self) -> &'static str {
        match self {
            Source::Online => "catalogue",
            Source::Folders => "folders",
            Source::Favourites => "favourites",
            Source::Recent => "recent",
        }
    }

    pub(super) fn from_id(s: &str) -> Option<Source> {
        [Source::Online, Source::Folders, Source::Favourites, Source::Recent].into_iter().find(|x| x.id() == s)
    }
}

/// The filter chips of "My folders".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct LocalFilter {
    pub m48: bool,
    pub m128: bool,
    pub tapes: bool,
    pub snapshots: bool,
    pub disks: bool,
}

impl LocalFilter {
    fn keeps(&self, t: &Title) -> bool {
        let machine = |m: &str| t.files.iter().any(|f| f.parsed.parens.iter().any(|p| p.contains(m)));
        // A file without a machine tag (TOSEC) is for the 48K.
        let on48 = t.files.iter().any(|f| {
            let p = &f.parsed.parens;
            p.iter().any(|p| p.contains("48K") || p.contains("16K")) || !p.iter().any(|p| p.contains('K') || p.contains('+'))
        });
        if (self.m48 && !on48) || (self.m128 && !machine("128K")) {
            return false;
        }
        let kinds = [(self.tapes, "Tape"), (self.snapshots, "Snapshot")];
        let any_kind = self.tapes || self.snapshots || self.disks;
        !any_kind
            || kinds.iter().any(|(on, k)| *on && t.files.iter().any(|f| f.kind() == *k))
            || (self.disks && t.files.iter().any(|f| f.kind().contains("disk")))
    }
}

/// The sort menu of "My folders".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum LocalSort {
    #[default]
    Title,
    Oldest,
    Newest,
    Publisher,
}

impl LocalSort {
    pub(super) const ALL: [LocalSort; 4] = [LocalSort::Title, LocalSort::Oldest, LocalSort::Newest, LocalSort::Publisher];

    pub(super) fn id(self) -> &'static str {
        match self {
            LocalSort::Title => "title",
            LocalSort::Oldest => "oldest",
            LocalSort::Newest => "newest",
            LocalSort::Publisher => "publisher",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            LocalSort::Title => "Title",
            LocalSort::Oldest => "Oldest first",
            LocalSort::Newest => "Newest first",
            LocalSort::Publisher => "Publisher",
        }
    }
}

/// Geometry of this source's last visible grid, also retained while its details occupy the pane.
#[derive(Clone, Copy)]
pub(super) struct GridPosition {
    pub(super) order: egui::Id,
    pub(super) cols: usize,
    pub(super) stride: f32,
    pub(super) offset: f32,
    pub(super) page_rows: usize,
    pub(super) last: usize,
}

#[derive(Default)]
struct SavedSearch {
    source: Option<Source>,
    text: String,
    items: Vec<LibItem>,
    hits: Vec<usize>,
}

#[derive(Default)]
pub(super) struct LocalState {
    svc: Option<FolderService>,
    /// None until the pane is first shown (then from the config).
    pub(super) source: Option<Source>,
    titles: Arc<Vec<Title>>,
    /// Bumped with every new set of titles.
    generation: u64,
    by_id: HashMap<String, usize>,
    /// Lower-case titles, for "Your file" on catalogue cards.
    names: HashSet<String>,
    folders: Vec<FolderInfo>,
    errors: HashMap<PathBuf, String>,
    last: HashMap<PathBuf, ScanStats>,
    /// Indexes into `titles` of the results, and what they are for.
    pub(super) hits: Vec<usize>,
    hits_for: Option<(String, LocalFilter, LocalSort, Option<usize>, u64)>,
    pub(super) random: bool,
    pub(super) filter: LocalFilter,
    pub(super) sort: LocalSort,
    /// Only this folder's titles (an index into `folders`).
    pub(super) only_folder: Option<usize>,
    /// Catalogue results: only titles also in the folders.
    pub(super) only_mine: bool,
    /// Grid columns (for the arrow keys), a card to scroll to, the offset.
    pub(super) cols: usize,
    pub(super) scroll_to: Option<usize>,
    pub(super) positions: HashMap<Source, GridPosition>,
    pub(super) pending_card: Option<(u64, usize)>,
    pub(super) folder_order: u64,
    saved_search: SavedSearch,
    /// The sources column in a narrow pane.
    pub(super) sources_open: bool,
    /// The pane's rectangle, and whether it has the keyboard (a click in
    /// it gives it, a click elsewhere takes it).
    pub(super) pane: Option<egui::Rect>,
    pub(super) focused: bool,
    /// The card the keys move (Space: details; Enter: play).
    pub(super) cursor: Option<String>,
    /// Last submitted or edited catalogue text and the time to run a local search.
    pub(super) catalogue_text: String,
    pub(super) search_at: Option<f64>,
    pub(super) filters_open: bool,
    /// When each card picture arrived (egui time), for the fade-in.
    arrived: HashMap<String, f64>,
    /// Where the folder indexes are kept (None: the data directory).
    pub(super) index_dir: Option<PathBuf>,
    /// Catalogue matching: asked and not answered yet; the titles'
    /// generation last looked at.
    matching: bool,
    match_gen: u64,
    /// Full-size screens of titles (None: the title has none).
    screens: HashMap<String, Option<(folders::preview::Source, egui::TextureHandle)>>,
    asked_covers: HashSet<String>,
    /// The worker replaces its queue when a new part of the collection is visible.
    visible_screens: Vec<String>,
    show_files: bool,
}

impl LocalState {
    pub(super) fn title(&self, id: &str) -> Option<&Title> {
        self.by_id.get(id).and_then(|&i| self.titles.get(i))
    }

    pub(super) fn title_at(&self, i: usize) -> Option<&Title> {
        self.titles.get(i)
    }

    pub(super) fn titles_len(&self) -> usize {
        self.titles.len()
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn has_title(&self, name: &str) -> bool {
        self.names.contains(&name.to_lowercase())
    }

    fn root(&self, folder: usize) -> Option<&Path> {
        self.folders.get(folder).map(|f| f.root.as_path())
    }

    /// A picture arrived now: it fades in.
    pub(super) fn arrived(&mut self, id: &str, now: f64) {
        if self.arrived.len() > 256 {
            self.arrived.retain(|_, t| now - *t < FADE);
        }
        self.arrived.insert(id.to_string(), now);
    }

    /// How far a picture has faded in (1: fully shown).
    pub(super) fn fade(&self, id: &str, now: f64) -> f32 {
        self.arrived.get(id).map_or(1.0, |t| ((now - t) / FADE).clamp(0.0, 1.0) as f32)
    }

    /// Titles near `text` when nothing matches it all: those matching
    /// most of its words (id, title), at most `n`.
    pub(super) fn near_matches(&self, text: &str, n: usize) -> Vec<(String, String)> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut out: Vec<(String, String)> = Vec::new();
        // Drop words from the end first ("dizzy magik" -> "dizzy").
        for keep in (1..words.len()).rev().chain(std::iter::once(0)) {
            let tries: Vec<String> =
                if keep == 0 { words.iter().map(|w| w.to_string()).collect() } else { vec![words[..keep].join(" ")] };
            for t in tries {
                for i in folders::search(&self.titles, &t) {
                    let x = &self.titles[i];
                    if out.len() < n && !out.iter().any(|(id, _)| *id == x.id) {
                        // The year tells titles of one name apart.
                        let label = if x.year.is_empty() { x.title.clone() } else { format!("{} ({})", x.title, x.year) };
                        out.push((x.id.clone(), label));
                    }
                }
            }
            if !out.is_empty() {
                break;
            }
        }
        out
    }
}

/// Seconds a card picture takes to fade in.
const FADE: f64 = 0.3;

fn is_local(id: &str) -> bool {
    id.starts_with("local:")
}

fn item_of_title(t: &Title) -> LibItem {
    LibItem { id: t.id.clone(), title: t.title.clone(), year: t.year_num(), publisher: t.publisher.clone() }
}

/// The card of a folder title.
pub(super) fn card_of_title(t: &Title) -> Card {
    let mut sub = t.year.clone();
    if !t.publisher.is_empty() {
        if !sub.is_empty() {
            sub += " · ";
        }
        sub += &t.publisher;
    }
    let mut badges = Vec::new();
    for m in ["48K", "128K"] {
        if t.files.iter().any(|f| f.parsed.parens.iter().any(|p| p.contains(m))) {
            badges.push(m.to_string());
        }
    }
    Card { id: t.id.clone(), title: t.title.clone(), sub, badges, local: true, refused: false }
}

/// "just now", "5 min ago", "3 h ago", "2 days ago".
fn ago(secs: u64) -> String {
    let d = folders::now_secs().saturating_sub(secs);
    match d {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", d / 60),
        3600..86_400 => format!("{} h ago", d / 3600),
        _ => format!("{} days ago", d / 86_400),
    }
}

pub(super) fn thousands(n: usize) -> String {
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

impl LibraryWindow {
    pub(super) fn folder_service(&mut self, cfg: &Config) -> &FolderService {
        if self.local.svc.is_none() {
            let waker = self.waker.clone().unwrap_or_else(|| Arc::new(|| {}));
            let dir = self.local.index_dir.clone().unwrap_or_else(folders::default_cache_dir);
            let svc = FolderService::new(dir, waker);
            // Screens go in the Library's image cache (instant next time).
            svc.set_screen_cache(self.cache_dir.clone().unwrap_or_else(lib::default_cache_dir));
            svc.set_folders(cfg.library.folders.clone());
            // The cache shows at once; the rescan reads only what changed.
            for f in &cfg.library.folders {
                svc.scan(f.clone(), true);
            }
            self.local.svc = Some(svc);
        }
        self.local.svc.as_ref().expect("just made")
    }

    /// Match the titles not looked up yet to the local catalogue (their
    /// covers and facts then show); the matches go in the folder indexes.
    pub(super) fn match_titles(&mut self) {
        if self.local.matching || self.local.match_gen == self.local.generation || !self.has_catalogue() {
            return;
        }
        self.local.match_gen = self.local.generation;
        let todo: Vec<(String, String, Option<u16>, String)> = self
            .local
            .titles
            .iter()
            .filter(|t| t.catalogue.is_none())
            .map(|t| (t.id.clone(), t.title.clone(), t.year_num(), t.publisher.clone()))
            .collect();
        if !todo.is_empty() {
            self.local.matching = true;
            self.service().match_titles(todo);
        }
    }

    /// The catalogue's answer: kept in the folder indexes.
    pub(super) fn store_matches(&mut self, matches: Vec<(String, String)>) {
        self.local.matching = false;
        if let Some(svc) = &self.local.svc
            && !matches.is_empty()
        {
            log::info!(
                "library folders: {} of {} titles matched to the catalogue",
                matches.iter().filter(|(_, z)| !z.is_empty()).count(),
                matches.len()
            );
            svc.store_matches(matches);
        }
    }

    /// The catalogue entry of a folder title (fetched on first use).
    fn matched_entry(&mut self, t: &Title) -> Option<Arc<lib::Entry>> {
        let zid = t.zxdb_id()?.to_string();
        if let Some(e) = self.entries.get(&zid).cloned() {
            if !e.covers.is_empty() && self.local.asked_covers.insert(zid.clone()) {
                self.service().covers(e.clone());
            }
            return Some(e);
        }
        if !self.errors.contains_key(&zid) && self.loading.insert(zid.clone()) {
            self.service().details(&zid);
        }
        None
    }

    /// The folders are being read.
    pub(super) fn local_busy(&self) -> bool {
        self.local.svc.as_ref().is_some_and(|s| s.busy())
    }

    /// The filter chips and sorts as the config keeps them.
    pub(super) fn load_chips(&mut self, cfg: &Config) {
        let c = &cfg.library.chips;
        self.local.filter =
            LocalFilter { m48: c.m48, m128: c.m128, tapes: c.tapes, snapshots: c.snapshots, disks: c.disks };
        self.local.sort = LocalSort::ALL.into_iter().find(|s| s.id() == c.local_sort).unwrap_or_default();
        self.local.only_mine = c.in_my_folders;
        self.query.machine = super::layout::machine_of(&c.machine);
        self.query.genre = Some(c.genre.clone()).filter(|g| zx_library::GENRE_TYPES.contains(&g.as_str()));
        self.query.only_available = c.free_only;
        self.query.sort = super::layout::sort_of(&c.sort);
        if let Some([a, b]) = c.years {
            self.years = true;
            (self.year_from, self.year_to) = (a.clamp(1980, 2030), b.clamp(1980, 2030));
        }
    }

    /// Keep the filter chips and sorts in the config.
    pub(super) fn save_chips(&self, cfg: &mut Config) {
        let f = self.local.filter;
        cfg.library.chips = crate::config::LibraryChips {
            m48: f.m48,
            m128: f.m128,
            tapes: f.tapes,
            snapshots: f.snapshots,
            disks: f.disks,
            local_sort: self.local.sort.id().into(),
            machine: super::layout::machine_id(self.query.machine).into(),
            genre: self.query.genre.clone().unwrap_or_default(),
            years: self.years.then_some([self.year_from, self.year_to]),
            free_only: self.query.only_available,
            in_my_folders: self.local.only_mine,
            sort: super::layout::sort_id(self.query.sort).into(),
        };
    }

    /// File > Game library > Add folder…: a folder the user picked.
    pub fn add_folder(&mut self, dir: PathBuf, cfg: &mut Config) {
        self.local.source = Some(Source::Folders);
        if cfg.library.add_folder(dir.clone()) {
            let roots = cfg.library.folders.clone();
            let svc = self.folder_service(cfg);
            svc.set_folders(roots);
            svc.scan(dir, true);
        }
    }

    fn remove_folder(&mut self, dir: &Path, cfg: &mut Config) {
        cfg.library.remove_folder(dir);
        let roots = cfg.library.folders.clone();
        let svc = self.folder_service(cfg);
        svc.set_folders(roots);
        svc.forget(dir);
        self.local.errors.remove(dir);
    }

    /// Replies of the folder workers (every frame).
    pub(super) fn poll_local(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let Some(svc) = &self.local.svc else { return };
        let replies = svc.poll();
        let busy = svc.busy();
        for r in replies {
            match r {
                LocalReply::Titles { titles, folders } => {
                    self.local.by_id = titles.iter().enumerate().map(|(i, t)| (t.id.clone(), i)).collect();
                    self.local.names = titles.iter().map(|t| t.title.to_lowercase()).collect();
                    self.local.titles = titles;
                    self.local.folders = folders;
                    self.local.generation += 1;
                    self.local.visible_screens.clear();
                    self.local.screens.clear();
                    self.thumbs.retain(|id, _| !is_local(id));
                    self.local.random = false;
                    if self.local.only_folder.is_some_and(|f| f >= self.local.folders.len()) {
                        self.local.only_folder = None;
                    }
                }
                LocalReply::Scanned { root, stats } => {
                    self.local.errors.remove(&root);
                    self.local.last.insert(root, stats);
                }
                LocalReply::Failed { root, error } => {
                    self.local.errors.insert(root, error);
                }
                LocalReply::Screen { id, key, image } => {
                    // A rescan can replace this title's files while the private machine is running.
                    if self.local.title(&id).and_then(|t| self.screen_job(t)).is_none_or(|job| folders::screen_key(&job) != key) {
                        continue;
                    }
                    // One texture for the card and the details: crisp
                    // pixels when enlarged, smooth when shrunk.
                    let tex = image.map(|(source, img)| {
                        (source, ctx.load_texture(format!("lib-local-{id}"), crate::imageio::to_egui(&img), SCREEN_TEXTURE))
                    });
                    if self.local.screens.len() >= 256 {
                        let keep: HashSet<_> = self.local.visible_screens.iter().map(String::as_str)
                            .chain(self.selected.as_deref()).collect();
                        self.thumbs.retain(|id, _| !is_local(id) || keep.contains(id.as_str()));
                        self.local.screens.retain(|id, _| keep.contains(id.as_str()));
                    }
                    if tex.is_some() {
                        self.local.arrived(&id, now);
                    }
                    self.thumbs.insert(id.clone(), tex.as_ref().map(|(_, tex)| tex.clone()));
                    self.local.screens.insert(id, tex);
                }
            }
        }
        if busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn screen_job(&self, t: &Title) -> Option<ScreenJob> {
        let files: Vec<(PathBuf, folders::LocalFile)> = folders::screen_candidates(t)
            .into_iter()
            .filter_map(|f| Some((self.local.root(f.folder)?.to_path_buf(), f.file.clone())))
            .collect();
        (!files.is_empty()).then(|| ScreenJob { id: t.id.clone(), files })
    }


    fn saved_items<'a>(&self, cfg: &'a Config) -> &'a [LibItem] {
        match self.source() {
            Source::Favourites => &cfg.library.favourites,
            Source::Recent => &cfg.library.recent,
            _ => &[],
        }
    }

    pub(super) fn update_saved_search(&mut self, cfg: &Config) {
        let source = self.source();
        if !matches!(source, Source::Favourites | Source::Recent) {
            return;
        }
        let query = self.query.text.trim();
        if query.is_empty() {
            return; // The normal unfiltered path indexes the source list directly.
        }
        let items = self.saved_items(cfg);
        let saved = &mut self.local.saved_search;
        if saved.source == Some(source) && saved.text == query && saved.items == items {
            return;
        }
        let terms: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
        saved.hits = items.iter().enumerate().filter_map(|(i, item)| {
            let year = item.year.map(|y| y.to_string()).unwrap_or_default();
            let text = format!("{} {} {year}", item.title, item.publisher).to_lowercase();
            terms.iter().all(|word| text.contains(word)).then_some(i)
        }).collect();
        saved.items = items.to_vec();
        saved.text = query.to_string();
        saved.source = Some(source);
    }

    pub(super) fn saved_count(&self, cfg: &Config) -> usize {
        if self.query.text.trim().is_empty() { self.saved_items(cfg).len() } else { self.local.saved_search.hits.len() }
    }

    pub(super) fn saved_item<'a>(&self, cfg: &'a Config, i: usize) -> Option<&'a LibItem> {
        let index = if self.query.text.trim().is_empty() { i } else { *self.local.saved_search.hits.get(i)? };
        self.saved_items(cfg).get(index)
    }

    /// The results of "My folders" for the search text, chips, sort and
    /// folder (kept until one of them, or the titles, change).
    pub(super) fn update_local_hits(&mut self) {
        if self.local.random {
            return;
        }
        let key = (
            self.query.text.trim().to_string(),
            self.local.filter,
            self.local.sort,
            self.local.only_folder,
            self.local.generation,
        );
        if self.local.hits_for.as_ref() == Some(&key) {
            return;
        }
        let titles = self.local.titles.clone();
        let mut hits = folders::search(&titles, &key.0);
        let (filter, only) = (key.1, key.3);
        hits.retain(|&i| {
            let t = &titles[i];
            filter.keeps(t) && only.is_none_or(|f| t.files.iter().any(|x| x.folder == f))
        });
        match key.2 {
            LocalSort::Title => {}
            LocalSort::Oldest => hits.sort_by(|&a, &b| year_order(&titles[a].year, &titles[b].year)),
            LocalSort::Newest => hits.sort_by(|&a, &b| year_order(&titles[b].year, &titles[a].year)),
            LocalSort::Publisher => {
                hits.sort_by_cached_key(|&i| (titles[i].publisher.to_lowercase(), titles[i].title.to_lowercase()))
            }
        }
        // A background rescan refreshes title metadata without resetting the reader's position.
        if !self.local.hits_for.as_ref().is_some_and(|k| (k.0.as_str(), k.1, k.2, k.3) == (key.0.as_str(), key.1, key.2, key.3)) {
            self.local.folder_order = self.local.folder_order.wrapping_add(1);
        }
        self.local.hits = hits;
        self.local.hits_for = Some(key);
    }

    /// "Surprise me" (random titles of the folders), or back to the search.
    pub(super) fn local_random(&mut self, random: bool) {
        self.local.random = random;
        self.local.hits_for = None;
        if random {
            self.local.folder_order = self.local.folder_order.wrapping_add(1);
            self.local.hits = random_titles(self.local.titles.len(), 30);
        }
    }

    /// The screens of the cards on screen (when the setting asks for them).
    pub(super) fn request_card_screens(&mut self, cfg: &Config, cards: std::ops::Range<usize>) {
        let mut visible = Vec::new();
        if cfg.library.thumbnails {
            for i in cards {
                let title = match self.source() {
                    Source::Folders => self.local.hits.get(i).and_then(|&t| self.local.title_at(t)),
                    Source::Favourites | Source::Recent => self.saved_item(cfg, i).and_then(|x| self.local.title(&x.id)),
                    Source::Online => None,
                };
                if let Some(t) = title {
                    visible.push(t.id.clone());
                }
            }
        }
        if let Some(id) = self.selected.as_ref().filter(|id| is_local(id))
            && !visible.contains(id)
        {
            visible.push(id.clone());
        }
        if visible == self.local.visible_screens {
            return;
        }
        let job = |id: &str| {
            if self.local.screens.contains_key(id) { None } else { self.screen_job(self.local.title(id)?) }
        };
        let first = self.selected.as_deref().and_then(job);
        let jobs = visible.iter().filter(|id| Some(id.as_str()) != self.selected.as_deref())
            .filter_map(|id| job(id)).collect();
        if let Some(svc) = &self.local.svc {
            svc.screens(jobs, first);
        }
        self.local.visible_screens = visible;
    }

    /// The folder rows of the sources column: name, titles, last scan,
    /// rescan and remove.
    pub(super) fn folder_rows(&mut self, ui: &mut egui::Ui, cfg: &mut Config) {
        let mut remove = None;
        let mut rescan = None;
        let mut pick = None;
        let progress = self.local.svc.as_ref().and_then(|s| s.progress());
        for root in &cfg.library.folders {
            let idx = self.local.folders.iter().position(|f| &f.root == root);
            let info = idx.map(|i| &self.local.folders[i]);
            let name = root.file_name().map_or(root.display().to_string(), |n| n.to_string_lossy().into());
            ui.horizontal(|ui| {
                let on = self.source() == Source::Folders && idx.is_some() && self.local.only_folder == idx;
                let count = info.map(|i| thousands(i.titles)).unwrap_or_default();
                // The name is cut to leave room for the two buttons.
                let room = (ui.available_width() - 56.0).max(40.0);
                let r = ui
                    .allocate_ui_with_layout(egui::vec2(room, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Button::selectable(on, format!("   {name}  {count}")).truncate())
                    })
                    .inner;
                let mut tip = root.display().to_string();
                if let Some(i) = info {
                    tip += &format!("\n{} titles, {} files; scanned {}", thousands(i.titles), thousands(i.files), ago(i.scanned));
                }
                if let Some(s) = self.local.last.get(root) {
                    tip += &format!(
                        "\nLast scan: {} files in {:.1} s; {} unchanged, {} new or changed, {} gone",
                        s.seen,
                        s.millis as f32 / 1000.0,
                        s.reused,
                        s.changed,
                        s.removed
                    );
                }
                if r.on_hover_text(tip).clicked() {
                    pick = idx;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("✖").on_hover_text("Remove from the Library (the files stay)").clicked() {
                        remove = Some(root.clone());
                    }
                    if ui.small_button("⟳").on_hover_text("Rescan: look for new, changed and removed files").clicked() {
                        rescan = Some(root.clone());
                    }
                });
            });
            let scanning = progress.as_ref().filter(|(r, _)| r == root);
            let line = match (self.local.errors.get(root), scanning, info) {
                (Some(e), _, _) => Some(RichText::new(format!("      {e}")).small().color(warn_colour(ui))),
                (_, Some((_, n)), _) => Some(RichText::new(format!("      Reading… {} files", thousands(*n))).small().weak()),
                (_, _, Some(i)) => Some(RichText::new(format!("      scanned {}", ago(i.scanned))).small().weak()),
                _ => None,
            };
            if let Some(l) = line {
                ui.label(l);
            }
        }
        if let Some(i) = pick {
            self.browse_folder(cfg, Some(i));
        }
        if let Some(r) = remove {
            self.remove_folder(&r, cfg);
            self.local.only_folder = None;
        }
        if let Some(r) = rescan {
            self.folder_service(cfg).scan(r, true);
        }
    }

    /// Select a title of the folders; false for an online id.
    pub(super) fn local_select(&mut self, id: &str) -> bool {
        if !is_local(id) {
            return false;
        }
        self.selected = Some(id.to_string());
        self.local.show_files = false;
        if !self.local.screens.contains_key(id)
            && let Some(job) = self.local.title(id).and_then(|t| self.screen_job(t))
            && let Some(svc) = &self.local.svc
        {
            svc.screen_first(job);
        }
        true
    }


    /// The footer of "My folders": counts, and that files are only read
    /// (cut to the width; where the index is kept on hover).
    pub(super) fn local_footer(&mut self, ui: &mut egui::Ui) -> bool {
        if self.local.source == Some(Source::Online) || self.local.source.is_none() {
            return false;
        }
        let files: usize = self.local.folders.iter().map(|f| f.files).sum();
        let n = self.local.folders.len();
        let text = format!(
            "{} titles · {} files in {n} folder{} · Ferrite only reads your files, never changes them",
            thousands(self.local.titles.len()),
            thousands(files),
            if n == 1 { "" } else { "s" }
        );
        let index = self.local.index_dir.clone().unwrap_or_else(folders::default_cache_dir);
        ui.add(egui::Label::new(RichText::new(text).small().weak()).truncate().show_tooltip_when_elided(false))
            .on_hover_text(format!("Index: {}", index.display()));
        true
    }

    /// The selected title of the folders; false for an online one.
    pub(super) fn local_details(&mut self, ui: &mut egui::Ui, cfg: &mut Config) -> bool {
        let Some(id) = self.selected.clone().filter(|id| is_local(id)) else { return false };
        let Some(t) = self.local.title(&id).cloned() else {
            if self.local.svc.as_ref().is_some_and(|s| s.busy()) {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Reading your folders…");
                });
            } else {
                ui.label(RichText::new("This title is not in your folders any more.").color(warn_colour(ui)));
            }
            if self.local.svc.is_none() && !cfg.library.folders.is_empty() {
                self.folder_service(cfg);
            }
            return true;
        };
        egui::ScrollArea::vertical().id_salt("lib-local-details").auto_shrink([false, false]).show(ui, |ui| {
            super::layout::clear_of_bar(ui);
            self.title_view(ui, cfg, &t);
        });
        true
    }

    fn title_view(&mut self, ui: &mut egui::Ui, cfg: &mut Config, t: &Title) {
        ui.horizontal_top(|ui| {
            super::layout::title_heading(ui, &t.title);
            let fav = cfg.library.is_favourite(&t.id);
            let star = if fav { "★" } else { "☆" };
            if ui
                .button(RichText::new(star).size(18.0))
                .on_hover_text(if fav { "Remove from favourites" } else { "Add to favourites" })
                .clicked()
            {
                cfg.library.toggle_favourite(item_of_title(t));
            }
        });
        let roots: Vec<PathBuf> = {
            let mut r: Vec<PathBuf> = Vec::new();
            for f in &t.files {
                if let Some(p) = self.local.root(f.folder)
                    && !r.iter().any(|x| x == p)
                {
                    r.push(p.to_path_buf());
                }
            }
            r
        };
        let entry = self.matched_entry(t);
        let mut show = None;
        let folders = roots.iter().map(|r| r.display().to_string()).collect::<Vec<_>>().join(", ");
        let facts = |ui: &mut egui::Ui| {
            let vw = super::layout::fact_width(ui.available_width());
            egui::Grid::new("lib-local-facts").num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
                let fact = |ui: &mut egui::Ui, k: &str, v: String| super::layout::fact_row(ui, k, v, vw);
                fact(ui, "Year", t.year.clone());
                fact(ui, "Publisher", t.publisher.clone());
                if let Some(e) = &entry {
                    // From the catalogue entry this title was matched to.
                    fact(ui, "Authors", e.authors.join(", "));
                    let genre = [&e.genre_type, &e.genre_subtype].iter().filter_map(|g| g.as_deref()).collect::<Vec<_>>();
                    fact(ui, "Genre", genre.join(": "));
                    fact(ui, "Machine", e.machine_type.clone().unwrap_or_default());
                    fact(ui, "Controls", e.controls.join(", "));
                    fact(ui, "Score", e.score.map(|s| format!("{s:.1} ({} votes)", e.votes.unwrap_or(0))).unwrap_or_default());
                }
                fact(ui, "Files", t.summary());
                fact(ui, "Folder", folders.clone());
            });
        };
        let avail = ui.available_width();
        match &entry {
            Some(e) if !e.covers.is_empty() && avail >= 520.0 => {
                ui.horizontal_top(|ui| {
                    let cover_w = (avail * 0.4).min(260.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(avail - cover_w - 12.0, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        facts,
                    );
                    self.cover_view(ui, e, 230.0);
                });
            }
            Some(e) if !e.covers.is_empty() => {
                facts(ui);
                self.cover_view(ui, e, (avail / 0.7 * 0.8).min(230.0));
            }
            _ => facts(ui),
        }
        if let Some(e) = &entry {
            super::layout::wrap_row(ui, |ui| {
                ui.label(RichText::new(format!("In the catalogue as “{}”", e.title)).small().weak())
                    .on_hover_text("Matched by title, year and publisher");
                if ui.small_button("Show it").on_hover_text("Its catalogue page: files, screens, extras").clicked() {
                    show = Some(e.id.clone());
                }
            });
        }
        if let Some(id) = show {
            self.local.source = Some(Source::Online);
            cfg.library.source = Source::Online.id().into();
            self.select(&id);
            return;
        }
        ui.separator();
        let best = t.best().clone();
        ui.horizontal(|ui| {
            let play = ui.add(
                egui::Button::new(RichText::new("▶ Play").size(18.0).strong()).min_size(egui::vec2(170.0, 38.0)),
            );
            if play.clicked() {
                self.play_local(cfg, t, &best);
            }
        });
        let mut note = format!("{} · {}", best.file.name(), best.kind());
        if let Some(m) = &best.file.member {
            note += &format!(" · in {}", best.file.rel.rsplit('/').next().unwrap_or(&best.file.rel));
            let _ = m;
        }
        note += &format!(" · {}", lib::size_text(best.file.unpacked.unwrap_or(best.file.size)));
        ui.label(RichText::new(note).small().weak());
        ui.label(RichText::new("Ferrite chooses the machine from the file, as File > Open does.").small().weak());
        ui.separator();
        // The loading screen.
        let w = ui.available_width().clamp(160.0, 540.0).min(ui.available_width());
        match self.local.screens.get(&t.id) {
            Some(Some((source, tex))) => {
                let aspect = super::layout::pixel_aspect(cfg);
                super::layout::screen_image(ui, tex, w, aspect).on_hover_text(source.label());
            }
            Some(None) => {
                // Disks and unusual tapes: a short note, not a big blank.
                let (rect, r) = ui.allocate_exact_size(egui::vec2(w, (w * 0.25).max(48.0)), egui::Sense::hover());
                ui.painter().rect_filled(rect, 3.0, ui.visuals().faint_bg_color);
                super::layout::paint_note(ui, rect, "No preview captured");
                r.on_hover_text("The background Spectrum did not reach a displayable screen during the preview");
            }
            None => {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(w, w * 0.75), egui::Sense::hover());
                ui.painter().rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
                ui.put(rect, egui::Spinner::new());
            }
        }
        ui.separator();
        ui.toggle_value(&mut self.local.show_files, format!("📁 Files ({})", t.files.len()));
        if self.local.show_files {
            self.local_files(ui, cfg, t);
        }
    }

    fn local_files(&mut self, ui: &mut egui::Ui, cfg: &mut Config, t: &Title) {
        let mut play = None;
        // Fixed columns that fit the panel: kind, name (cut with "…"; the
        // TOSEC name holds the tags), size, Play.
        let w = ui.available_width();
        let name_w = (w - 72.0 - 150.0).max(80.0);
        for (i, f) in t.files.iter().enumerate() {
            // The stripe goes behind the row: its slot is taken first.
            let stripe = ui.painter().add(egui::Shape::Noop);
            let row = ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(egui::vec2(72.0, 18.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(RichText::new(f.kind()).small().weak());
                });
                let mut name = RichText::new(f.file.name());
                if i == 0 {
                    name = name.strong();
                }
                let path = self.local.root(f.folder).map(|r| r.join(&f.file.rel)).unwrap_or_default();
                let mut tip = path.display().to_string();
                if let Some(m) = f.file.member.as_deref() {
                    tip += &format!("\n(in the zip) {m}");
                }
                let tags = f.tags();
                if !tags.is_empty() {
                    tip += &format!("\n{tags}");
                }
                if i == 0 {
                    tip += "\nPlay uses this file";
                }
                ui.allocate_ui_with_layout(
                    egui::vec2(name_w, 18.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add(egui::Label::new(name).truncate()).on_hover_text(tip);
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("▶ Play").clicked() {
                        play = Some(f.clone());
                    }
                    ui.label(RichText::new(lib::size_text(f.file.unpacked.unwrap_or(f.file.size))).small());
                });
            });
            if i % 2 == 1 {
                let fill = ui.visuals().faint_bg_color;
                ui.painter().set(stripe, egui::Shape::rect_filled(row.response.rect, 2.0, fill));
            }
        }
        if let Some(f) = play {
            self.play_local(cfg, t, &f);
        }
    }

    pub(super) fn play_local(&mut self, cfg: &mut Config, t: &Title, f: &folders::TitleFile) {
        let Some(root) = self.local.root(f.folder) else { return };
        let path = root.join(&f.file.rel);
        cfg.library.add_recent(item_of_title(t));
        self.out.push(Action::OpenLocal { path, member: f.file.member.clone().filter(|m| !m.is_empty()) });
    }
}

/// Known years first, in order ("198x" after "1989"), then unknown ones.
fn year_order(a: &str, b: &str) -> std::cmp::Ordering {
    (a.is_empty(), a).cmp(&(b.is_empty(), b))
}

/// Screens: crisp pixels enlarged (nearest-neighbour), smooth shrunk.
pub(super) const SCREEN_TEXTURE: egui::TextureOptions =
    egui::TextureOptions { minification: egui::TextureFilter::Linear, ..egui::TextureOptions::NEAREST };

/// `n` distinct indexes below `len`, at random.
fn random_titles(len: usize, n: usize) -> Vec<usize> {
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0x9E37_79B9, |d| d.as_nanos() as u64)
        | 1;
    let mut out = Vec::new();
    let mut tries = 0;
    while out.len() < n.min(len) && tries < n * 20 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let i = (seed % len as u64) as usize;
        if !out.contains(&i) {
            out.push(i);
        }
        tries += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        assert_eq!(thousands(15234), "15,234");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000_000), "1,000,000");
        let r = random_titles(10, 5);
        assert_eq!(r.len(), 5);
        assert!(r.iter().all(|&i| i < 10));
        assert!(random_titles(0, 5).is_empty());
        assert!(is_local("local:x|1987|y") && !is_local("0026600"));
        for s in [Source::Online, Source::Folders, Source::Favourites, Source::Recent] {
            assert_eq!(Source::from_id(s.id()), Some(s));
        }
        assert_eq!(Source::from_id(""), None);
        // The chips: machine and kind of file.
        let idx = folders::FolderIndex {
            files: ["A (1985)(X)(128K).tzx", "A (1985)(X).z80", "B (1986)(Y).dsk", "C (1987)(Z)(48K).tap"]
                .iter()
                .map(|n| folders::LocalFile { rel: n.to_string(), member: None, size: 1, mtime: 1, unpacked: None })
                .collect(),
            ..Default::default()
        };
        let t = folders::group(&[&idx]);
        let pick = |f: LocalFilter| t.iter().filter(|x| f.keeps(x)).map(|x| x.title.as_str()).collect::<Vec<_>>();
        assert_eq!(pick(LocalFilter::default()), ["A", "B", "C"]);
        assert_eq!(pick(LocalFilter { m128: true, ..Default::default() }), ["A"]);
        assert_eq!(pick(LocalFilter { m48: true, ..Default::default() }), ["A", "B", "C"]);
        assert_eq!(pick(LocalFilter { disks: true, ..Default::default() }), ["B"]);
        assert_eq!(pick(LocalFilter { snapshots: true, tapes: true, ..Default::default() }), ["A", "C"]);
        let c = card_of_title(&t[0]);
        assert!(c.local && c.badges == ["128K"], "{:?}", c.badges);
        // A dead service is said plainly (not a bare error).
        assert_eq!(
            super::super::server_down(502),
            "The ZXInfo service is not answering (502 Bad Gateway). Your folders and the downloaded catalogue still work."
        );
        let e = lib::LibError::Http { status: 503, url: "https://api.zxinfo.dk/v3/search".into(), retry_after: None };
        assert!(super::super::friendly(&e).starts_with("The ZXInfo service is not answering (503 Service Unavailable)."));
    }
}
