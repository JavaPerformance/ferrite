//! The language service in the Editor (U7.3b): a [`CodeProvider`] backed
//! by a worker thread that owns the `zx_lang::Project`s (one per project
//! folder; `Project` is not `Send`, so it is made on the worker and only
//! plain data crosses the channels).
//!
//! * The Editor calls [`LangService::sync`] for every tab each frame (cheap:
//!   it compares the text's version). A changed text goes to the worker
//!   150 ms after the last change (`set_text` + `check`), at once when a
//!   request needs it (hover, completion, F12, rename).
//! * Every answer carries the document's version; one for an older text
//!   than the tab has is dropped ([`LangService::apply`]). Diagnostics and
//!   line costs of the last check stay on screen while typing, their lines
//!   moved with the edits, until the next check replaces them.
//! * Nothing on the UI thread waits: requests are sent, answers are read
//!   with `try_recv`, and the worker asks egui for a repaint when it has
//!   sent one.
//! * The project of a file: the open game project when the file is in its
//!   folder or a sibling of it (the Kit's `../kit`), else the file's own
//!   folder; an untitled tab is a file of an empty project.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use egui::Color32;
use zx_lang as zl;

use super::buffer::{self, Buffer, Edit};
use super::{CodeEvent, CodeProvider, CodeState, DecoStyle, Decoration, GutterCell, GutterColumn, Pos, Popup, PopupItem, PopupKind};
use crate::ui::theme;

/// A changed text goes to the worker this long after the last change.
pub const DEBOUNCE: Duration = Duration::from_millis(150);
/// An asm line from this many T-states is hot (twice as many: very hot).
pub const HOT_ASM: u32 = 20;
/// A compiled (C, BASIC) line from this many T-states is hot.
pub const HOT_LINE: u32 = 150;
/// The longest detail a completion item shows.
const DETAIL_CHARS: usize = 44;

/// The Editor's language settings (Settings > Studio, the toolbar).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LangSettings {
    /// The T-states and bytes columns in the gutter.
    pub tstates: bool,
    /// S6: the bytes column alone (with `tstates` it is there anyway).
    pub bytes: bool,
    /// Completion opens by itself after `.`, `->` and two letters.
    pub auto_complete: bool,
}

impl Default for LangSettings {
    fn default() -> Self {
        LangSettings { tstates: false, bytes: false, auto_complete: true }
    }
}

/// An error or warning of a document, in the tab's lines (0-based) and
/// character columns.
#[derive(Clone, Debug, PartialEq)]
pub struct Diag {
    pub line: usize,
    pub col: usize,
    pub end_line: usize,
    pub end_col: usize,
    pub error: bool,
    pub message: String,
    /// `c`, `basic`, `asm`, `contract`, `build`, ...
    pub source: &'static str,
}

impl Diag {
    fn from(d: &zl::Diagnostic) -> Diag {
        Diag {
            line: d.span.start.line as usize,
            col: d.span.start.col as usize,
            end_line: d.span.end.line as usize,
            end_col: d.span.end.col as usize,
            error: d.severity == zl::Severity::Error,
            message: match &d.code {
                Some(c) => format!("{} [{c}]", d.message),
                None => d.message.clone(),
            },
            source: d.source,
        }
    }

    /// "✖ message (c)": the squiggle's tooltip.
    pub fn text(&self) -> String {
        format!("{} {} ({})", if self.error { "✖" } else { "⚠" }, self.message, self.source)
    }
}

/// A place in a file (F12, Shift+F12): 0-based line, character columns.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub path: PathBuf,
    pub line: usize,
    pub col: usize,
    pub end_col: usize,
    /// The line's text (the list of references shows it).
    pub line_text: String,
    /// The file's text when it is not on disk (a generated binding).
    pub generated: Option<String>,
}

/// One edit of a rename, in the text the worker had (the tab's, or the
/// file's when it is not open).
#[derive(Clone, Debug, PartialEq)]
pub struct RenameEdit {
    pub path: PathBuf,
    /// Bytes in the whole text.
    pub start: usize,
    pub end: usize,
    /// 0-based line, and the edit's byte column in it.
    pub line: usize,
    pub col: usize,
    pub old: String,
    pub new: String,
    pub line_text: String,
}

/// An answer for the Editor itself (it opens tabs, lists, dialogs).
#[derive(Clone, Debug, PartialEq)]
pub enum Nav {
    Definition { doc: u64, places: Vec<Place> },
    References { doc: u64, name: String, places: Vec<Place> },
    Rename { doc: u64, seq: u64, result: Result<Vec<RenameEdit>, String> },
    Symbols { doc: u64, version: u64, symbols: Vec<zl::Symbol> },
    /// U7.4: the quick fixes asked for (Ctrl+., the lightbulb) at a line.
    Actions { doc: u64, version: u64, line: usize, fixes: Vec<Fix> },
}

/// A quick fix (U7.4): its title and its edits in the texts the worker
/// had (as a rename's).
#[derive(Clone, Debug, PartialEq)]
pub struct Fix {
    pub title: String,
    pub preferred: bool,
    pub edits: Vec<RenameEdit>,
}

/// Latencies measured on the UI side (ms), for the tests and the report.
#[derive(Clone, Copy, Debug, Default)]
pub struct LangStats {
    /// From the last keystroke to its check's squiggles (with the debounce).
    pub keystroke_to_diags: f64,
    /// The worker's time for the last check.
    pub check_ms: f64,
    /// From the request to the popup being ready.
    pub hover_ms: f64,
    pub completion_ms: f64,
    pub build_ms: f64,
}

// ------------------------------------------------------------ protocol

enum Req {
    Text { root: PathBuf, path: String, text: String },
    Saved { root: PathBuf, path: String, reload: bool },
    Check { doc: u64, root: PathBuf, path: String, version: u64, costs: bool },
    Build { root: PathBuf, docs: Vec<(u64, String, u64)> },
    Hover { doc: u64, root: PathBuf, path: String, pos: zl::Pos, version: u64, seq: u64 },
    Complete { doc: u64, root: PathBuf, path: String, pos: zl::Pos, version: u64, seq: u64 },
    Definition { doc: u64, root: PathBuf, path: String, pos: zl::Pos },
    References { doc: u64, root: PathBuf, path: String, pos: zl::Pos, name: String },
    Rename { doc: u64, root: PathBuf, path: String, pos: zl::Pos, new_name: String, seq: u64 },
    Symbols { doc: u64, root: PathBuf, path: String, version: u64 },
    Signature { doc: u64, root: PathBuf, path: String, pos: zl::Pos, version: u64, seq: u64 },
    Actions { doc: u64, root: PathBuf, path: String, pos: zl::Pos, version: u64, explicit: bool },
    Quit,
}

enum Resp {
    Checked { doc: u64, version: u64, diags: Vec<zl::Diagnostic>, costs: Option<(Vec<zl::LineCost>, zl::FileBytes)>, millis: f64 },
    Costs { doc: u64, version: u64, costs: Vec<zl::LineCost>, bytes: zl::FileBytes },
    Built { root: PathBuf, ok: bool, summary: String, diags: Vec<zl::Diagnostic>, versions: Vec<(u64, u64)>, millis: f64 },
    Hover { doc: u64, version: u64, seq: u64, hover: Option<zl::Hover> },
    Complete { doc: u64, version: u64, seq: u64, list: zl::Completions },
    Signature { doc: u64, version: u64, seq: u64, sig: Option<zl::SignatureHelp> },
    Actions { doc: u64, version: u64, line: usize, explicit: bool, fixes: Vec<Fix> },
    Nav(Nav),
}

impl Req {
    /// A later request that makes this one useless (the worker skips it).
    fn superseded_by(&self, later: &Req) -> bool {
        match (self, later) {
            (Req::Check { doc: a, .. }, Req::Check { doc: b, .. })
            | (Req::Hover { doc: a, .. }, Req::Hover { doc: b, .. })
            | (Req::Complete { doc: a, .. }, Req::Complete { doc: b, .. })
            | (Req::Rename { doc: a, .. }, Req::Rename { doc: b, .. })
            | (Req::Symbols { doc: a, .. }, Req::Symbols { doc: b, .. })
            | (Req::Signature { doc: a, .. }, Req::Signature { doc: b, .. }) => a == b,
            (Req::Actions { doc: a, explicit: false, .. }, Req::Actions { doc: b, .. }) => a == b,
            (Req::Build { root: a, .. }, Req::Build { root: b, .. }) => a == b,
            _ => false,
        }
    }
}

// ------------------------------------------------------------ paths

/// `path` relative to `root`, with `..` for a sibling folder (the Kit).
pub fn relative(root: &Path, path: &Path) -> Option<String> {
    let clean = |p: &Path| -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for c in p.components() {
            match c {
                Component::ParentDir => {
                    v.pop();
                }
                Component::CurDir => {}
                Component::Normal(s) => v.push(s.to_string_lossy().into_owned()),
                Component::RootDir | Component::Prefix(_) => v.push(String::from("/")),
            }
        }
        v
    };
    let (r, p) = (clean(root), clean(path));
    let common = r.iter().zip(&p).take_while(|(a, b)| a == b).count();
    if common == 0 && !r.is_empty() {
        return None;
    }
    let mut out: Vec<String> = std::iter::repeat_n("..".to_string(), r.len() - common).collect();
    out.extend(p[common..].iter().cloned());
    Some(out.join("/"))
}

/// A project path back to a file path.
pub fn absolute(root: &Path, rel: &str) -> PathBuf {
    let mut out = root.to_path_buf();
    for part in rel.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            p => out.push(p),
        }
    }
    out
}

/// The project folder for a file: the open game project when the file is
/// in it or in a folder beside it, else the file's folder.
pub fn root_for(path: &Path, project: Option<&Path>) -> PathBuf {
    if let Some(p) = project {
        let parent = p.parent().unwrap_or(p);
        if path.starts_with(p) || (parent.parent().is_some() && path.starts_with(parent)) {
            return p.to_path_buf();
        }
    }
    path.parent().map(Path::to_path_buf).unwrap_or_default()
}

// ------------------------------------------------------------ the worker

fn open_project(root: &Path) -> zl::Project {
    if root.as_os_str().is_empty() {
        // Untitled tabs: an empty project of their own.
        return zl::Project::with_files(
            Box::new(|p| Err(std::io::Error::new(std::io::ErrorKind::NotFound, p.to_string()))),
            Box::new(|_| Ok(Vec::new())),
        );
    }
    zl::Project::open(root)
}

fn places(p: &zl::Project, root: &Path, locs: &[zl::Location]) -> Vec<Place> {
    let mut texts: HashMap<String, Option<String>> = HashMap::new();
    locs.iter()
        .map(|l| {
            let text = texts.entry(l.path.clone()).or_insert_with(|| p.text(&l.path)).clone();
            let path = absolute(root, &l.path);
            let line = l.span.start.line as usize;
            let line_text = text.as_deref().and_then(|t| t.lines().nth(line)).unwrap_or("").to_string();
            let end_col = if l.span.end.line == l.span.start.line { l.span.end.col as usize } else { line_text.chars().count() };
            let generated = if path.exists() { None } else { text.clone() };
            Place { path, line, col: l.span.start.col as usize, end_col, line_text, generated }
        })
        .collect()
}

fn rename_edits(p: &zl::Project, root: &Path, edits: &[zl::TextEdit]) -> Vec<RenameEdit> {
    let mut texts: HashMap<String, String> = HashMap::new();
    let mut out: Vec<RenameEdit> = edits
        .iter()
        .filter_map(|e| {
            let t = texts.entry(e.path.clone()).or_insert_with(|| p.text(&e.path).unwrap_or_default());
            let (a, b) = (e.span.start_offset, e.span.end_offset);
            let old = t.get(a..b)?.to_string();
            let ls = t[..a].rfind('\n').map_or(0, |i| i + 1);
            let le = t[b..].find('\n').map_or(t.len(), |i| b + i);
            Some(RenameEdit {
                path: absolute(root, &e.path),
                start: a,
                end: b,
                line: e.span.start.line as usize,
                col: a - ls,
                old,
                new: e.new_text.clone(),
                line_text: t[ls..le].trim_end_matches('\r').to_string(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path).then(a.start.cmp(&b.start)));
    out.dedup_by(|a, b| a.path == b.path && a.start == b.start);
    out
}

fn worker(rx: Receiver<Req>, tx: Sender<Resp>, ctx: Option<egui::Context>) {
    let mut projects: HashMap<PathBuf, zl::Project> = HashMap::new();
    let send = |r: Resp| {
        let ok = tx.send(r).is_ok();
        if let Some(c) = &ctx {
            c.request_repaint();
        }
        ok
    };
    loop {
        let Ok(first) = rx.recv() else { return };
        let mut batch = vec![first];
        while let Ok(r) = rx.try_recv() {
            batch.push(r);
        }
        let n = batch.len();
        let skip: Vec<bool> = (0..n).map(|i| (i + 1..n).any(|j| batch[i].superseded_by(&batch[j]))).collect();
        for (r, skip) in batch.into_iter().zip(skip) {
            if skip {
                continue;
            }
            let ok = match r {
                Req::Quit => return,
                Req::Text { root, path, text } => {
                    projects.entry(root.clone()).or_insert_with(|| open_project(&root)).set_text(&path, &text);
                    true
                }
                Req::Saved { root, path, reload } => {
                    let p = projects.entry(root.clone()).or_insert_with(|| open_project(&root));
                    p.clear_text(&path);
                    if reload {
                        p.reload();
                    }
                    true
                }
                Req::Check { doc, root, path, version, costs } => {
                    let p = projects.entry(root.clone()).or_insert_with(|| open_project(&root));
                    let t0 = Instant::now();
                    let diags = p.check(&path);
                    let millis = t0.elapsed().as_secs_f64() * 1000.0;
                    let costs = costs.then(|| (p.line_costs(&path), p.file_bytes(&path)));
                    send(Resp::Checked { doc, version, diags, costs, millis })
                }
                Req::Build { root, docs } => {
                    let p = projects.entry(root.clone()).or_insert_with(|| open_project(&root));
                    let t0 = Instant::now();
                    let b = p.build();
                    let millis = t0.elapsed().as_secs_f64() * 1000.0;
                    let versions = docs.iter().map(|(d, _, v)| (*d, *v)).collect();
                    let ok = send(Resp::Built { root: root.clone(), ok: b.ok, summary: b.summary, diags: b.diagnostics, versions, millis });
                    for (doc, path, version) in docs {
                        let costs = p.line_costs(&path);
                        let bytes = p.file_bytes(&path);
                        send(Resp::Costs { doc, version, costs, bytes });
                    }
                    ok
                }
                Req::Hover { doc, root, path, pos, version, seq } => {
                    let p = projects.entry(root.clone()).or_insert_with(|| open_project(&root));
                    let hover = p.hover(&path, pos);
                    send(Resp::Hover { doc, version, seq, hover })
                }
                Req::Complete { doc, root, path, pos, version, seq } => {
                    let p = projects.entry(root.clone()).or_insert_with(|| open_project(&root));
                    let list = p.complete(&path, pos);
                    send(Resp::Complete { doc, version, seq, list })
                }
                Req::Definition { doc, root, path, pos } => {
                    let p = projects.entry(root.clone()).or_insert_with(|| open_project(&root));
                    let locs = p.definition(&path, pos);
                    let places = places(p, &root, &locs);
                    send(Resp::Nav(Nav::Definition { doc, places }))
                }
                Req::References { doc, root, path, pos, name } => {
                    let p = projects.entry(root.clone()).or_insert_with(|| open_project(&root));
                    let locs = p.references(&path, pos);
                    let places = places(p, &root, &locs);
                    send(Resp::Nav(Nav::References { doc, name, places }))
                }
                Req::Rename { doc, root, path, pos, new_name, seq } => {
                    let p = projects.entry(root.clone()).or_insert_with(|| open_project(&root));
                    let result = p.rename(&path, pos, &new_name).map(|e| rename_edits(p, &root, &e));
                    send(Resp::Nav(Nav::Rename { doc, seq, result }))
                }
                Req::Symbols { doc, root, path, version } => {
                    let p = projects.entry(root.clone()).or_insert_with(|| open_project(&root));
                    let symbols = p.symbols(&path);
                    send(Resp::Nav(Nav::Symbols { doc, version, symbols }))
                }
                Req::Signature { doc, root, path, pos, version, seq } => {
                    let p = projects.entry(root.clone()).or_insert_with(|| open_project(&root));
                    let sig = p.signature_help(&path, pos);
                    send(Resp::Signature { doc, version, seq, sig })
                }
                Req::Actions { doc, root, path, pos, version, explicit } => {
                    let p = projects.entry(root.clone()).or_insert_with(|| open_project(&root));
                    let fixes = p
                        .code_actions(&path, pos)
                        .into_iter()
                        .map(|a| Fix { title: a.title, preferred: a.preferred, edits: rename_edits(p, &root, &a.edits) })
                        .filter(|f| !f.edits.is_empty())
                        .collect();
                    send(Resp::Actions { doc, version, line: pos.line as usize, explicit, fixes })
                }
            };
            if !ok {
                return;
            }
        }
    }
}

// ------------------------------------------------------------ the provider

/// A request whose answer is awaited.
#[derive(Clone, Copy, Debug)]
struct Pending {
    seq: u64,
    version: u64,
    /// Hover: the word's start; completion: the caret.
    at: Pos,
    /// Hover: the character column hovered.
    col: usize,
    sent: Instant,
}

/// What the service knows about one tab.
struct DocState {
    path: Option<PathBuf>,
    project: Option<PathBuf>,
    root: PathBuf,
    /// The project path (`main.c`, `../kit/sprites.asm`).
    rel: String,
    lang: zl::Lang,
    /// The text's version the worker has.
    sent: Option<u64>,
    /// The tab's version at the last sync.
    seen: u64,
    changed_at: Option<Instant>,
    dirty: bool,
    /// The worker has this tab's text (not the file's).
    overlay: bool,
    /// The last check's diagnostics and line costs (lines moved with edits).
    diags: Vec<Diag>,
    /// The text's version they are for (none before the first check).
    diags_version: Option<u64>,
    /// The last build's diagnostics while the text is the one built.
    build_diags: Vec<Diag>,
    build_version: Option<u64>,
    costs: HashMap<usize, zl::LineCost>,
    /// S6: C and BASIC lines' bytes (every byte of a function on a line)
    /// and the functions' sizes (lines moved with edits).
    bytes: HashMap<usize, u32>,
    functions: Vec<zl::FunctionSize>,
    /// The version line costs were asked for (the T-states column).
    costs_asked: Option<u64>,
    /// The text's non-blank lines: (version, count), for the flood guard.
    nonblank: (u64, usize),
    hover: Option<Pending>,
    complete: Option<Pending>,
    /// A completion list is up or asked for: typing on asks again.
    completing: bool,
    /// The last list: its line, where it starts, its items.
    last_list: Option<(usize, Pos, Vec<PopupItem>)>,
    /// Signature help asked for (U7.4): (seq, version).
    signature: Option<(u64, u64)>,
    /// The quick fixes of the caret's line were asked for: (version, line).
    bulb_asked: Option<(u64, usize)>,
    /// The line with quick fixes (the lightbulb): (version, line).
    bulb: Option<(u64, usize)>,
}

impl DocState {
    fn supported(&self) -> bool {
        self.lang != zl::Lang::Other
    }

    /// S6: a build's bytes of this file (C and BASIC).
    fn set_bytes(&mut self, b: zl::FileBytes) {
        self.bytes = b.lines.into_iter().map(|(l, n)| (l as usize, n)).collect();
        self.functions = b.functions;
    }

    /// The file's bytes: compiled (C, BASIC) or assembled (asm).
    fn file_bytes(&self) -> u32 {
        if self.lang == zl::Lang::Asm { self.costs.values().map(|c| c.bytes).sum() } else { self.bytes.values().sum() }
    }
}

/// The flood guard (U7.3c): errors on at least this many lines, and on
/// more than half of the text's non-blank lines, are probably a check in
/// the wrong language; only the first [`FLOOD_SHOWN`] are marked.
pub const FLOOD_LINES: usize = 15;
pub const FLOOD_SHOWN: usize = 5;

/// The diagnostics flood the text (see [`FLOOD_LINES`]).
pub fn flooded(diags: &[Diag], nonblank: usize) -> bool {
    let mut lines: Vec<usize> = diags.iter().filter(|d| d.error).map(|d| d.line).collect();
    lines.sort_unstable();
    lines.dedup();
    lines.len() >= FLOOD_LINES && lines.len() * 2 > nonblank
}

/// The end of the C and BASIC frontends' "kit.h is generated by the
/// project build: run zxc build ..." (a lone file).
const GENERATED: &str = " is generated by the project build: run zxc build on the folder with ferrite-game.toml";

/// An untitled text has no game project, so no generated `kit.h` or
/// `asm.h` (U7.3c): their errors become one that says so, on the first.
fn untitled_headers(diags: &mut Vec<Diag>) {
    let names: Vec<String> = diags
        .iter()
        .filter(|d| d.error)
        .filter_map(|d| d.message.strip_suffix(GENERATED).map(|h| h.rsplit(' ').next().unwrap_or(h).to_string()))
        .collect();
    let Some(first) = diags.iter().position(|d| d.error && d.message.ends_with(GENERATED)) else { return };
    let mut d = diags[first].clone();
    d.message = format!(
        "{}: an untitled text has no game project, so the generated header{} can't be read. \
         Save it in the game's folder (beside ferrite-game.toml) to check it with {}",
        names.join(", "),
        if names.len() == 1 { "" } else { "s" },
        if names.len() == 1 { "it" } else { "them" }
    );
    diags.retain(|x| !(x.error && x.message.ends_with(GENERATED)));
    diags.insert(first.min(diags.len()), d);
}

/// The Editor's language service (see the module's doc).
pub struct LangService {
    tx: Option<Sender<Req>>,
    rx: Option<Receiver<Resp>>,
    ctx: Option<egui::Context>,
    docs: HashMap<u64, DocState>,
    pub settings: LangSettings,
    seq: u64,
    hover_ready: Option<(u64, u64, u64, Popup)>,
    complete_ready: Option<(u64, u64, u64, Option<Popup>)>,
    /// U7.4: signature help that arrived: (tab, version, the popup or none).
    signature_ready: Option<(u64, u64, Option<Popup>)>,
    nav: Vec<Nav>,
    /// The last build of each project: (ok, summary).
    pub builds: HashMap<PathBuf, (bool, String)>,
    pub stats: LangStats,
    build_sent: Option<Instant>,
    /// A worker is running (it started on the first request).
    pub started: bool,
}

impl Default for LangService {
    fn default() -> Self {
        LangService::new()
    }
}

impl Drop for LangService {
    fn drop(&mut self) {
        // The worker ends with the channel (it is not waited for: a build
        // in progress would hold the UI).
        if let Some(tx) = &self.tx {
            let _ = tx.send(Req::Quit);
        }
    }
}

fn zpos(buf: &Buffer, p: Pos) -> zl::Pos {
    zl::Pos::new(p.line as u32, buf.char_col(p) as u32)
}

fn is_word(c: char) -> bool {
    buffer::is_word(c)
}

/// The text before the caret is in a comment or a string (no automatic
/// completion there).
fn in_comment(lang: zl::Lang, before: &str) -> bool {
    let b = before.as_bytes();
    let mut quote: Option<u8> = None;
    for (i, &c) in b.iter().enumerate() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        let comment = match lang {
            zl::Lang::Asm => c == b';',
            zl::Lang::Manifest => c == b'#',
            zl::Lang::C => c == b'/' && matches!(b.get(i + 1), Some(b'/' | b'*')),
            zl::Lang::Basic => c == b'\'',
            zl::Lang::Other => false,
        };
        if comment {
            return true;
        }
        if c == b'"' || (lang == zl::Lang::C && c == b'\'') {
            quote = Some(c);
        }
    }
    if lang == zl::Lang::Basic {
        let t = before.trim_start().to_ascii_uppercase();
        if t.starts_with("REM ") || t.contains(": REM ") {
            return true;
        }
    }
    quote.is_some()
}

/// Items of the last list that still match `prefix` (as zx-lang filters:
/// the prefix anywhere, case ignored; prefix matches first).
fn refilter(items: &[PopupItem], prefix: &str) -> Vec<PopupItem> {
    let p = prefix.to_ascii_lowercase();
    let mut v: Vec<(u8, usize, &PopupItem)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, it)| {
            let l = it.label.to_ascii_lowercase();
            let m = if it.label.starts_with(prefix) {
                0
            } else if l.starts_with(&p) {
                1
            } else if l.contains(&p) {
                2
            } else {
                return None;
            };
            Some((m, i, it))
        })
        .collect();
    v.sort_by_key(|x| (x.0, x.1));
    v.into_iter().map(|x| x.2.clone()).collect()
}

fn shorten(s: &str, n: usize) -> String {
    let s = s.lines().next().unwrap_or("").trim();
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n - 1).collect::<String>()) }
}

/// Lines of diagnostics and costs after an edit: on or before its first
/// line they stay, inside the lines it replaced they go, after it they
/// move by the lines it added or removed.
fn moved(line: usize, e: &Edit) -> Option<usize> {
    if line <= e.start.line {
        Some(line)
    } else if line <= e.old_end.line {
        None
    } else {
        Some((line as isize + e.new_end.line as isize - e.old_end.line as isize).max(0) as usize)
    }
}

impl LangService {
    pub fn new() -> LangService {
        LangService {
            tx: None,
            rx: None,
            ctx: None,
            docs: HashMap::new(),
            settings: LangSettings::default(),
            seq: 0,
            hover_ready: None,
            complete_ready: None,
            signature_ready: None,
            nav: Vec::new(),
            builds: HashMap::new(),
            stats: LangStats::default(),
            build_sent: None,
            started: false,
        }
    }

    /// egui's context: the worker asks it for a repaint after each answer.
    pub fn set_ctx(&mut self, ctx: &egui::Context) {
        if self.ctx.is_none() {
            self.ctx = Some(ctx.clone());
        }
    }

    fn send(&mut self, r: Req) {
        if self.tx.is_none() {
            let (tx, rx) = channel();
            let (btx, brx) = channel();
            let ctx = self.ctx.clone();
            let spawned = std::thread::Builder::new().name("ferrite-lang".into()).spawn(move || worker(rx, btx, ctx));
            if spawned.is_err() {
                return;
            }
            self.tx = Some(tx);
            self.rx = Some(brx);
            self.started = true;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(r);
        }
    }

    /// A tab, each frame: its file, the game project, an untitled text's
    /// language (U7.3c; a file's comes from its name), its text and
    /// whether it has unsaved changes. Sends the text (debounced) and a
    /// check; a save clears the unsaved text in the worker and builds the
    /// project. A new file, project or language starts over: the old
    /// diagnostics go and the text is checked again.
    pub fn sync(&mut self, doc: u64, path: Option<&Path>, project: Option<&Path>, lang: zl::Lang, buf: &Buffer, dirty: bool) {
        let now = Instant::now();
        let fresh = match self.docs.get(&doc) {
            Some(d) => d.path.as_deref() != path || d.project.as_deref() != project || (path.is_none() && d.lang != lang),
            None => true,
        };
        if fresh {
            // The worker forgets the old untitled name's text.
            if let Some(old) = self.docs.get(&doc)
                && old.path.is_none()
                && old.overlay
            {
                let (root, path) = (old.root.clone(), old.rel.clone());
                self.send(Req::Saved { root, path, reload: false });
            }
            let (root, rel) = match path {
                Some(p) => {
                    let root = root_for(p, project);
                    let rel = relative(&root, p).unwrap_or_else(|| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                    (root, zx_pack::include::normalise(&rel))
                }
                None => {
                    let ext = match lang {
                        zl::Lang::Asm => "asm",
                        zl::Lang::C => "c",
                        zl::Lang::Basic => "bas",
                        // (Text: no checks.)
                        _ => "txt",
                    };
                    (PathBuf::new(), format!("untitled-{doc}.{ext}"))
                }
            };
            let lang = zl::Lang::of(&rel);
            self.docs.insert(
                doc,
                DocState {
                    path: path.map(Path::to_path_buf),
                    project: project.map(Path::to_path_buf),
                    root,
                    rel,
                    lang,
                    sent: None,
                    seen: buf.version(),
                    changed_at: None,
                    dirty,
                    overlay: false,
                    diags: Vec::new(),
                    diags_version: None,
                    build_diags: Vec::new(),
                    build_version: None,
                    costs: HashMap::new(),
                    bytes: HashMap::new(),
                    functions: Vec::new(),
                    costs_asked: None,
                    nonblank: (u64::MAX, 0),
                    hover: None,
                    complete: None,
                    completing: false,
                    last_list: None,
                    signature: None,
                    bulb_asked: None,
                    bulb: None,
                },
            );
        }
        let costs = self.settings.tstates || self.settings.bytes;
        let Some(d) = self.docs.get_mut(&doc) else { return };
        if !d.supported() {
            return;
        }
        if d.seen != buf.version() {
            d.seen = buf.version();
            d.changed_at = Some(now);
        }
        if d.nonblank.0 != buf.version() {
            d.nonblank = (buf.version(), (0..buf.line_count()).filter(|&l| !buf.line(l).trim().is_empty()).count());
        }
        let saved = d.dirty && !dirty && d.path.is_some();
        d.dirty = dirty;
        let due = match d.sent {
            None => true,
            Some(v) => v != buf.version() && d.changed_at.is_none_or(|t| now.duration_since(t) >= DEBOUNCE),
        };
        if due {
            let (root, rel, version) = (d.root.clone(), d.rel.clone(), buf.version());
            d.sent = Some(version);
            if costs {
                d.costs_asked = Some(version);
            }
            // An untouched file needs no overlay: the worker reads it.
            if dirty || path.is_none() || d.overlay {
                d.overlay = true;
                self.send(Req::Text { root: root.clone(), path: rel.clone(), text: buf.text().to_string() });
            }
            self.send(Req::Check { doc, root, path: rel, version, costs });
        } else if d.sent != Some(buf.version()) {
            if let Some(ctx) = &self.ctx {
                ctx.request_repaint_after(DEBOUNCE);
            }
        } else if costs && d.costs_asked != d.sent {
            // The T-states column just came on: the costs of this text.
            let (root, rel, version) = (d.root.clone(), d.rel.clone(), buf.version());
            d.costs_asked = Some(version);
            self.send(Req::Check { doc, root, path: rel, version, costs: true });
        }
        if saved {
            let d = self.docs.get_mut(&doc).expect("synced");
            d.overlay = false;
            let (root, rel) = (d.root.clone(), d.rel.clone());
            let reload = d.lang == zl::Lang::Asm;
            self.send(Req::Saved { root: root.clone(), path: rel, reload });
            self.build(&root);
        }
    }

    /// The text of a tab goes to the worker now (before a request that
    /// needs it).
    fn flush(&mut self, doc: u64, buf: &Buffer) {
        let Some(d) = self.docs.get_mut(&doc) else { return };
        if d.sent == Some(buf.version()) {
            return;
        }
        let (root, rel, version, costs) = (d.root.clone(), d.rel.clone(), buf.version(), self.settings.tstates || self.settings.bytes);
        d.sent = Some(version);
        d.overlay = true;
        if costs {
            d.costs_asked = Some(version);
        }
        self.send(Req::Text { root: root.clone(), path: rel.clone(), text: buf.text().to_string() });
        self.send(Req::Check { doc, root, path: rel, version, costs });
    }

    /// Every tab's text now (before references and rename, which read the
    /// whole project).
    pub fn flush_all<'a>(&mut self, bufs: impl Iterator<Item = (u64, &'a Buffer)>) {
        for (doc, buf) in bufs {
            self.flush(doc, buf);
        }
    }

    /// A tab closed: the worker reads its file again.
    pub fn close(&mut self, doc: u64) {
        if let Some(d) = self.docs.remove(&doc)
            && d.supported()
            && (d.path.is_some() || d.overlay)
        {
            self.send(Req::Saved { root: d.root, path: d.rel, reload: false });
        }
    }

    /// Build the project of `root` (after a save or the studio's build):
    /// its diagnostics, and the C and BASIC line costs.
    pub fn build(&mut self, root: &Path) {
        if root.as_os_str().is_empty() || !root.join(zx_pack::include::MANIFEST).exists() {
            return;
        }
        let docs: Vec<(u64, String, u64)> =
            self.docs.iter().filter(|(_, d)| d.root == root && d.supported()).map(|(id, d)| (*id, d.rel.clone(), d.sent.unwrap_or(d.seen))).collect();
        self.build_sent = Some(Instant::now());
        self.send(Req::Build { root: root.to_path_buf(), docs });
    }

    /// The studio is building the game project: build it here too (once a
    /// second at most).
    pub fn studio_built(&mut self, root: &Path) {
        if self.build_sent.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.build(root);
        }
    }

    /// Read the worker's answers.
    pub fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        let answers: Vec<Resp> = rx.try_iter().collect();
        let now = Instant::now();
        for r in answers {
            match r {
                Resp::Checked { doc, version, diags, costs, millis } => {
                    let Some(d) = self.docs.get_mut(&doc) else { continue };
                    if d.diags_version.is_some_and(|dv| version < dv) || d.sent.is_some_and(|s| s != version) {
                        // An older text's (a newer check is on its way).
                        continue;
                    }
                    d.diags = diags.iter().filter(|x| x.path == d.rel).map(Diag::from).collect();
                    if d.path.is_none() {
                        untitled_headers(&mut d.diags);
                    }
                    d.diags_version = Some(version);
                    if let Some((c, b)) = costs {
                        d.costs = c.into_iter().map(|c| (c.line as usize, c)).collect();
                        d.set_bytes(b);
                    }
                    self.stats.check_ms = millis;
                    if d.seen == version
                        && let Some(t) = d.changed_at.take()
                    {
                        self.stats.keystroke_to_diags = now.duration_since(t).as_secs_f64() * 1000.0;
                    }
                }
                Resp::Costs { doc, version, costs, bytes } => {
                    let Some(d) = self.docs.get_mut(&doc) else { continue };
                    if d.seen == version || d.sent == Some(version) {
                        d.costs = costs.into_iter().map(|c| (c.line as usize, c)).collect();
                        d.set_bytes(bytes);
                    }
                }
                Resp::Built { root, ok, summary, diags, versions, millis } => {
                    self.stats.build_ms = millis;
                    self.builds.insert(root.clone(), (ok, summary));
                    for (doc, version) in versions {
                        let Some(d) = self.docs.get_mut(&doc) else { continue };
                        d.build_diags = diags.iter().filter(|x| x.path == d.rel).map(Diag::from).collect();
                        d.build_version = Some(version);
                    }
                }
                Resp::Hover { doc, version, seq, hover } => {
                    let Some(d) = self.docs.get_mut(&doc) else { continue };
                    let Some(p) = d.hover.filter(|p| p.seq == seq && p.version == version) else { continue };
                    d.hover = None;
                    self.stats.hover_ms = now.duration_since(p.sent).as_secs_f64() * 1000.0;
                    // Nothing known there but a diagnostic: the popup shows
                    // it alone (the view puts the decorations' text first).
                    let on_diag = || {
                        let at = |x: &Diag| x.line == p.at.line && x.col <= p.col && p.col <= x.end_col.max(x.col + 1);
                        d.diags.iter().any(at) || (d.build_version == Some(version) && d.build_diags.iter().any(at))
                    };
                    let text = match hover {
                        Some(h) => Some(h.text()),
                        None if on_diag() => Some(String::new()),
                        None => None,
                    };
                    if let Some(text) = text {
                        let popup = Popup { kind: PopupKind::Hover, at: p.at, text, items: Vec::new(), selected: 0, from: p.at, emphasis: None };
                        self.hover_ready = Some((doc, seq, version, popup));
                    }
                }
                Resp::Complete { doc, version, seq, list } => {
                    let Some(d) = self.docs.get_mut(&doc) else { continue };
                    let Some(p) = d.complete.filter(|p| p.seq == seq && p.version == version) else { continue };
                    d.complete = None;
                    self.stats.completion_ms = now.duration_since(p.sent).as_secs_f64() * 1000.0;
                    let items: Vec<PopupItem> = list
                        .items
                        .iter()
                        .map(|c| PopupItem { label: c.label.clone(), detail: shorten(&c.detail, DETAIL_CHARS), insert: c.insert.clone() })
                        .collect();
                    let from = Pos::new(list.replace.start.line as usize, list.replace.start.col as usize);
                    // (Character column; `apply` turns it into the line's byte.)
                    let popup = (!items.is_empty()).then(|| Popup {
                        kind: PopupKind::Completion,
                        at: from,
                        text: String::new(),
                        items: items.clone(),
                        selected: 0,
                        from,
                        emphasis: None,
                    });
                    d.last_list = Some((p.at.line, from, items));
                    self.complete_ready = Some((doc, seq, version, popup));
                }
                Resp::Signature { doc, version, seq, sig } => {
                    let Some(d) = self.docs.get_mut(&doc) else { continue };
                    if d.signature != Some((seq, version)) {
                        continue;
                    }
                    d.signature = None;
                    let popup = sig.map(|s| {
                        let mut text = s.label.clone();
                        for l in &s.lines {
                            text.push('\n');
                            text.push_str(l);
                        }
                        let at = Pos::new(s.callee.start.line as usize, s.callee.start.col as usize);
                        let emphasis = s.active.and_then(|a| s.params.get(a).copied());
                        Popup { kind: PopupKind::Signature, at, text, items: Vec::new(), selected: 0, from: at, emphasis }
                    });
                    self.signature_ready = Some((doc, version, popup));
                }
                Resp::Actions { doc, version, line, explicit, fixes } => {
                    let Some(d) = self.docs.get_mut(&doc) else { continue };
                    if !explicit {
                        d.bulb = (!fixes.is_empty()).then_some((version, line));
                        continue;
                    }
                    self.nav.push(Nav::Actions { doc, version, line, fixes });
                }
                Resp::Nav(n) => self.nav.push(n),
            }
        }
    }

    /// Read the answers and put a hover or completion popup that arrived
    /// for this tab into its view (dropped when the text changed since).
    pub fn apply(&mut self, doc: u64, st: &mut CodeState) {
        self.poll();
        if let Some((sd, version, popup)) = self.signature_ready.take() {
            if sd == doc && version == st.buf.version() {
                st.signature = popup.map(|mut p| {
                    // (Character column; the view wants the line's byte.)
                    p.at = Pos::new(p.at.line, st.buf.col_of_char(p.at.line, p.at.col));
                    p.from = p.at;
                    p
                });
            } else if sd != doc {
                self.signature_ready = Some((sd, version, popup));
            }
        }
        // The lightbulb: the caret's line asked about once its text is
        // checked (the fixes come from the diagnostics).
        let caret = st.caret().line;
        let version = st.buf.version();
        let ask = self.docs.get(&doc).is_some_and(|d| {
            d.supported() && d.diags_version == Some(version) && d.bulb_asked != Some((version, caret)) && d.sent == Some(version)
        });
        if ask && let Some(d) = self.docs.get_mut(&doc) {
            d.bulb_asked = Some((version, caret));
            let (root, path) = (d.root.clone(), d.rel.clone());
            let pos = zl::Pos::new(caret as u32, 0);
            self.send(Req::Actions { doc, root, path, pos, version, explicit: false });
        }
        let completion_up = st.popup.as_ref().is_some_and(|p| p.kind == PopupKind::Completion);
        if let Some(d) = self.docs.get_mut(&doc)
            && !completion_up
            && d.complete.is_none()
        {
            d.completing = false;
        }
        if let Some((pd, _, version, popup)) = self.hover_ready.take()
            && pd == doc
            && version == st.buf.version()
            && !completion_up
        {
            st.popup = Some(popup);
        }
        if let Some((pd, _, version, popup)) = self.complete_ready.take()
            && pd == doc
            && version == st.buf.version()
        {
            let caret = st.caret();
            match popup {
                Some(mut p) => {
                    let line = p.from.line;
                    p.from = Pos::new(line, st.buf.col_of_char(line, p.from.col));
                    p.at = p.from;
                    if let Some(l) = self.docs.get_mut(&doc).and_then(|d| d.last_list.as_mut()) {
                        l.1 = p.from;
                    }
                    if caret.line == line && caret.col >= p.from.col {
                        st.popup = Some(p);
                    }
                }
                None => {
                    if completion_up {
                        st.popup = None;
                    }
                }
            }
        }
    }

    /// Answers for the Editor (definitions, references, rename, symbols).
    pub fn take_nav(&mut self) -> Vec<Nav> {
        self.poll();
        std::mem::take(&mut self.nav)
    }

    /// Ask for completion at `p` (Ctrl+Space, typing): the last list
    /// filtered at once when it still fits, the worker's answer after.
    fn complete_at(&mut self, doc: u64, buf: &Buffer, p: Pos) -> Option<Popup> {
        self.flush(doc, buf);
        let seq = self.seq + 1;
        let d = self.docs.get_mut(&doc)?;
        if !d.supported() {
            return None;
        }
        d.completing = true;
        let version = buf.version();
        if d.complete.is_none_or(|x| x.version != version || x.at != p) {
            self.seq = seq;
            d.complete = Some(Pending { seq, version, at: p, col: 0, sent: Instant::now() });
            let (root, path) = (d.root.clone(), d.rel.clone());
            let pos = zpos(buf, p);
            self.send(Req::Complete { doc, root, path, pos, version, seq });
        }
        let d = self.docs.get(&doc)?;
        let (line, from, items) = d.last_list.as_ref()?;
        let l = buf.line(p.line);
        if *line != p.line || from.col > p.col || p.col > l.len() || !l.is_char_boundary(from.col) {
            return None;
        }
        let prefix = &l[from.col..p.col];
        if !prefix.chars().all(is_word) {
            return None;
        }
        let items = refilter(items, prefix);
        (!items.is_empty()).then(|| Popup { kind: PopupKind::Completion, at: *from, text: String::new(), items, selected: 0, from: *from, emphasis: None })
    }

    /// Should typing this edit open the completion list?
    fn auto_trigger(&self, doc: u64, buf: &Buffer, edits: &[Edit]) -> Option<Pos> {
        let d = self.docs.get(&doc)?;
        let [e] = edits else { return None };
        if !e.old_text.is_empty() || e.new_text.chars().count() != 1 || e.new_end.line != e.start.line {
            return None;
        }
        let c = e.new_text.chars().next()?;
        let caret = e.new_end;
        let l = buf.line(caret.line);
        let before = l.get(..caret.col)?;
        if in_comment(d.lang, before) {
            return None;
        }
        let prev = before[..before.len() - c.len_utf8()].chars().next_back();
        let go = match c {
            '.' => d.lang != zl::Lang::Manifest && !prev.is_some_and(|p| p.is_ascii_digit()),
            '>' => d.lang == zl::Lang::C && prev == Some('-'),
            c if is_word(c) => {
                let word: Vec<char> = before.chars().rev().take_while(|&x| is_word(x)).collect();
                let starts_with_digit = word.last().is_some_and(|x| x.is_ascii_digit());
                !starts_with_digit && (d.completing || word.len() == 2)
            }
            _ => false,
        };
        go.then_some(caret)
    }

    // ---- For the Editor ----

    /// The language service covers this tab (asm, C, BASIC, the manifest).
    pub fn covers(&self, doc: u64) -> bool {
        self.docs.get(&doc).is_some_and(DocState::supported)
    }

    /// The diagnostics shown for a tab: the last check's, and the last
    /// build's while the text is the one built.
    pub fn diagnostics(&self, doc: u64, version: u64) -> Vec<Diag> {
        let Some(d) = self.docs.get(&doc) else { return Vec::new() };
        let mut v = d.diags.clone();
        if d.build_version == Some(version) {
            for b in &d.build_diags {
                if !v.iter().any(|x| x.line == b.line && x.message == b.message) {
                    v.push(b.clone());
                }
            }
        }
        v.sort_by_key(|x| (x.line, x.col));
        v
    }

    /// The tab's errors flood its text (U7.3c): only the first few are
    /// marked.
    pub fn flood(&self, doc: u64, version: u64) -> bool {
        self.docs.get(&doc).is_some_and(|d| flooded(&self.diagnostics(doc, version), d.nonblank.1))
    }

    /// (errors, warnings) of a tab.
    pub fn problems(&self, doc: u64, version: u64) -> (usize, usize) {
        let v = self.diagnostics(doc, version);
        let e = v.iter().filter(|d| d.error).count();
        (e, v.len() - e)
    }

    /// The line costs of a tab (0-based line).
    #[allow(dead_code)] // (tests)
    pub fn cost(&self, doc: u64, line: usize) -> Option<&zl::LineCost> {
        self.docs.get(&doc).and_then(|d| d.costs.get(&line))
    }

    /// S6: a tab's bytes per line (C and BASIC) and its functions' sizes,
    /// from the last build.
    #[allow(dead_code)] // (tests)
    pub fn bytes_of(&self, doc: u64) -> Option<(&HashMap<usize, u32>, &[zl::FunctionSize])> {
        self.docs.get(&doc).map(|d| (&d.bytes, d.functions.as_slice()))
    }


    /// The text has been checked at this version (tests wait for it).
    #[allow(dead_code)] // (tests)
    pub fn checked(&self, doc: u64, version: u64) -> bool {
        self.docs.get(&doc).is_some_and(|d| d.diags_version == Some(version) && d.sent == Some(version))
    }

    fn place_req(&mut self, doc: u64, buf: &Buffer, p: Pos) -> Option<(PathBuf, String, zl::Pos)> {
        self.flush(doc, buf);
        let d = self.docs.get(&doc).filter(|d| d.supported())?;
        Some((d.root.clone(), d.rel.clone(), zpos(buf, p)))
    }

    /// F12: the answer comes as [`Nav::Definition`].
    pub fn goto_definition(&mut self, doc: u64, buf: &Buffer, p: Pos) -> bool {
        let Some((root, path, pos)) = self.place_req(doc, buf, p) else { return false };
        self.send(Req::Definition { doc, root, path, pos });
        true
    }

    /// Shift+F12: the answer comes as [`Nav::References`].
    pub fn find_references(&mut self, doc: u64, buf: &Buffer, p: Pos) -> bool {
        let (a, b) = buf.word_at(p);
        let name = buf.slice(a, b);
        let Some((root, path, pos)) = self.place_req(doc, buf, p) else { return false };
        self.send(Req::References { doc, root, path, pos, name });
        true
    }

    /// F2's preview: the answer comes as [`Nav::Rename`] with this number.
    pub fn rename(&mut self, doc: u64, buf: &Buffer, p: Pos, new_name: &str) -> Option<u64> {
        let (root, path, pos) = self.place_req(doc, buf, p)?;
        self.seq += 1;
        let seq = self.seq;
        self.send(Req::Rename { doc, root, path, pos, new_name: new_name.to_string(), seq });
        Some(seq)
    }

    /// Ctrl+Shift+O: the answer comes as [`Nav::Symbols`].
    pub fn symbols(&mut self, doc: u64, buf: &Buffer) -> bool {
        self.flush(doc, buf);
        let Some(d) = self.docs.get(&doc).filter(|d| d.supported()) else { return false };
        let (root, path, version) = (d.root.clone(), d.rel.clone(), buf.version());
        self.send(Req::Symbols { doc, root, path, version });
        true
    }
}

fn cost_text(c: &zl::LineCost) -> String {
    if c.t == 0 {
        return String::new();
    }
    let t = if c.t == c.t_not { format!("{}", c.t) } else { format!("{}/{}", c.t, c.t_not) };
    if c.contended.is_some() { format!("{t}*") } else { t }
}

fn cost_tip(c: &zl::LineCost, asm: bool) -> String {
    let mut s = if c.text.is_empty() { String::new() } else { format!("{}\n", c.text) };
    if c.t > 0 {
        if c.t == c.t_not {
            s.push_str(&format!("{} T-states", c.t));
        } else {
            s.push_str(&format!("{} T-states taken, {} not taken", c.t, c.t_not));
        }
    }
    if c.bytes > 0 {
        s.push_str(&format!("{}{} byte{}", if c.t > 0 { ", " } else { "" }, c.bytes, if c.bytes == 1 { "" } else { "s" }));
    }
    if let Some((a, b)) = c.contended {
        s.push_str(&format!("\n* In contended memory ($4000-$7FFF): {a}-{b} T-states with the ULA's delays"));
    }
    let hot = if asm { HOT_ASM } else { HOT_LINE };
    if c.t >= hot {
        s.push_str(&format!("\nHot: {} T-states or more{}", hot, if asm { " for one instruction" } else { " on this line" }));
    }
    if !asm {
        s.push_str("\n(From the last build: every instruction of the line once.)");
    }
    s
}

impl CodeProvider for LangService {
    fn decorations(&mut self, doc: u64, buf: &Buffer, lines: std::ops::Range<usize>, out: &mut Vec<Decoration>) {
        let Some(d) = self.docs.get(&doc) else { return };
        let mut push = |x: &Diag| {
            if x.end_line < lines.start || x.line >= lines.end || x.line >= buf.line_count() {
                return;
            }
            let l = buf.line(x.line);
            let mut a = buf.col_of_char(x.line, x.col);
            let end_line = x.end_line.min(buf.line_count() - 1).max(x.line);
            let mut b = buf.col_of_char(end_line, x.end_col);
            if end_line == x.line && b <= a {
                // An empty span: the character there (or the one before).
                if a < l.len() {
                    b = buffer::next_char(l, a);
                } else if a > 0 {
                    a = buffer::prev_char(l, a);
                    b = l.len();
                }
            }
            out.push(Decoration {
                start: Pos::new(x.line, a),
                end: Pos::new(end_line, b),
                style: DecoStyle::Squiggle,
                color: if x.error { theme::ERROR } else { theme::WARN },
                tooltip: Some(x.text()),
            });
        };
        if self.flood(doc, buf.version()) {
            // (Wrong language, probably: the first few, not a squiggle a word.)
            self.diagnostics(doc, buf.version()).iter().take(FLOOD_SHOWN).for_each(&mut push);
            return;
        }
        d.diags.iter().for_each(&mut push);
        if d.build_version == Some(buf.version()) {
            for b in d.build_diags.iter().filter(|b| !d.diags.iter().any(|x| x.line == b.line && x.message == b.message)) {
                push(b);
            }
        }
    }

    fn lightbulb(&self, doc: u64) -> Option<usize> {
        let d = self.docs.get(&doc)?;
        d.bulb.filter(|(v, _)| *v == d.seen).map(|(_, l)| l)
    }

    fn gutter_columns(&self, doc: u64) -> Vec<GutterColumn> {
        let Some(d) = self.docs.get(&doc).filter(|d| matches!(d.lang, zl::Lang::Asm | zl::Lang::C | zl::Lang::Basic)) else { return Vec::new() };
        let mut v = Vec::new();
        if self.settings.tstates {
            v.push(GutterColumn { name: "T-states (taken/not taken; * contended memory)".into(), chars: 6 });
        }
        if self.settings.tstates || self.settings.bytes {
            v.push(GutterColumn { name: format!("Bytes (this file: {} bytes{})", d.file_bytes(), if d.lang == zl::Lang::Asm { "" } else { " compiled" }), chars: 4 });
        }
        v
    }

    fn gutter_cell(&mut self, doc: u64, _buf: &Buffer, column: usize, line: usize) -> Option<GutterCell> {
        let d = self.docs.get(&doc)?;
        // (Without the T-states column the bytes column is the first.)
        let column = if self.settings.tstates { column } else { column + 1 };
        if column == 1 && d.lang != zl::Lang::Asm {
            // S6: C and BASIC: every byte of a function on a line.
            let n = d.bytes.get(&line).copied().unwrap_or(0);
            let f = d.functions.iter().find(|f| f.line as usize == line);
            if n == 0 && f.is_none() {
                return None;
            }
            let mut tip = format!("line {}: {n} bytes", line + 1);
            if let Some(c) = d.costs.get(&line)
                && c.bytes != n
            {
                tip += &format!(" ({} in its statements, {} the function's entry and exit)", c.bytes, n - c.bytes.min(n));
            }
            for f in d.functions.iter().filter(|f| f.line as usize == line) {
                let bank = f.bank.map_or(String::new(), |b| format!(", in bank {b}"));
                tip += &format!("\nfunction {}: {} bytes at ${:04X}{bank} (lines {}-{})", f.name, f.bytes, f.addr, f.line + 1, f.last + 1);
            }
            tip += &format!("\nthis file: {} bytes in {} functions", d.file_bytes(), d.functions.len());
            let color = f.map(|_| theme::ACCENT);
            return Some(GutterCell { text: if n > 0 { n.to_string() } else { String::new() }, color, tooltip: Some(tip) });
        }
        let c = d.costs.get(&line)?;
        let asm = d.lang == zl::Lang::Asm;
        let hot = if asm { HOT_ASM } else { HOT_LINE };
        let color = if c.t >= hot * 2 {
            Some(theme::ERROR)
        } else if c.t >= hot {
            Some(theme::WARN)
        } else {
            None
        };
        let text = match column {
            0 => cost_text(c),
            _ if c.bytes > 0 => c.bytes.to_string(),
            _ => String::new(),
        };
        (!text.is_empty()).then(|| GutterCell { text, color: if column == 0 { color } else { None }, tooltip: Some(cost_tip(c, asm)) })
    }

    fn event(&mut self, doc: u64, buf: &Buffer, e: &CodeEvent) -> Option<Popup> {
        if !self.covers(doc) {
            return None;
        }
        match e {
            CodeEvent::Changed(edits) => {
                if let Some(d) = self.docs.get_mut(&doc) {
                    d.changed_at = Some(Instant::now());
                    for e in edits {
                        if e.new_end.line == e.old_end.line && e.start.line == e.old_end.line {
                            continue;
                        }
                        d.diags.retain_mut(|x| match (moved(x.line, e), moved(x.end_line, e)) {
                            (Some(a), Some(b)) => {
                                x.line = a;
                                x.end_line = b.max(a);
                                true
                            }
                            _ => false,
                        });
                        d.costs = std::mem::take(&mut d.costs).into_iter().filter_map(|(l, c)| moved(l, e).map(|m| (m, c))).collect();
                        d.bytes = std::mem::take(&mut d.bytes).into_iter().filter_map(|(l, c)| moved(l, e).map(|m| (m, c))).collect();
                        d.functions.retain_mut(|f| match (moved(f.line as usize, e), moved(f.last as usize, e)) {
                            (Some(a), Some(b)) => {
                                f.line = a as u32;
                                f.last = b.max(a) as u32;
                                true
                            }
                            _ => false,
                        });
                    }
                }
                if self.settings.auto_complete
                    && let Some(at) = self.auto_trigger(doc, buf, edits)
                {
                    return self.complete_at(doc, buf, at);
                }
                None
            }
            CodeEvent::Hovered(p) => {
                self.flush(doc, buf);
                let (a, _) = buf.word_at(*p);
                let pos = zpos(buf, *p);
                self.seq += 1;
                let seq = self.seq;
                let version = buf.version();
                let d = self.docs.get_mut(&doc)?;
                d.hover = Some(Pending { seq, version, at: a, col: pos.col as usize, sent: Instant::now() });
                let (root, path) = (d.root.clone(), d.rel.clone());
                self.send(Req::Hover { doc, root, path, pos, version, seq });
                None
            }
            CodeEvent::CompletionRequested(p) => self.complete_at(doc, buf, *p),
            CodeEvent::CursorMoved(_) => None,
            CodeEvent::SignatureRequested(p) => {
                self.flush(doc, buf);
                self.seq += 1;
                let seq = self.seq;
                let version = buf.version();
                let pos = zpos(buf, *p);
                let d = self.docs.get_mut(&doc)?;
                if !d.supported() {
                    return None;
                }
                d.signature = Some((seq, version));
                let (root, path) = (d.root.clone(), d.rel.clone());
                self.send(Req::Signature { doc, root, path, pos, version, seq });
                None
            }
            CodeEvent::ActionsRequested(p) => {
                self.flush(doc, buf);
                let version = buf.version();
                let pos = zpos(buf, *p);
                let d = self.docs.get_mut(&doc)?;
                if !d.supported() {
                    return None;
                }
                let (root, path) = (d.root.clone(), d.rel.clone());
                self.send(Req::Actions { doc, root, path, pos, version, explicit: true });
                None
            }
        }
    }
}

/// The colour of the problems count in the status line.
pub fn problems_color(errors: usize, warnings: usize) -> Color32 {
    if errors > 0 {
        theme::ERROR
    } else if warnings > 0 {
        theme::WARN
    } else {
        theme::TEXT_WEAK
    }
}

#[cfg(test)]
pub(crate) mod tests {
    //! The service on copies of the real games (`games/` is never
    //! written): squiggles at the right span after a deliberate error,
    //! hover of a Kit routine, completion after `->`, the T-states column,
    //! and no frame waiting for the worker.

    use super::*;
    use crate::ui::code::CodeView;

    pub(crate) fn games() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games")
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let n = e.file_name();
            let (src, dst) = (e.path(), to.join(&n));
            if src.is_dir() {
                // (Build outputs and the Kit's own test copies are not needed.)
                if n != "build" && n != "tests" {
                    copy_dir(&src, &dst);
                }
            } else {
                std::fs::copy(&src, &dst).unwrap();
            }
        }
    }

    /// A copy of the Kit and of `game` (and `with`, a folder it uses) in a
    /// folder of its own: the game's folder. glimmerwood2 gets its `gen/`.
    pub(crate) fn game_copy(tag: &str, game: &str, with: &[&str]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("ferrite-u73b-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        copy_dir(&games().join("kit"), &root.join("kit"));
        for g in std::iter::once(&game).chain(with) {
            if !g.starts_with("kit") {
                copy_dir(&games().join(g), &root.join(g));
            }
        }
        if game == "glimmerwood2" {
            let mut generated = ferrite_games::glimmerwood2::assets();
            generated.insert("gen/variant.h".into(), b"/* build variant: Plain */\n".to_vec());
            generated.insert("gen/variant.asm".into(), b"; build variant: Plain\n".to_vec());
            for (p, data) in generated {
                let f = root.join(game).join(p);
                std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                std::fs::write(f, data).unwrap();
            }
        }
        root.join(game)
    }

    /// Wait (as frames would: polling) until `f` holds.
    pub(crate) fn wait_for(svc: &mut LangService, what: &str, mut f: impl FnMut(&mut LangService) -> bool) -> Duration {
        let t0 = Instant::now();
        while !f(svc) {
            assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(2));
            svc.poll();
        }
        t0.elapsed()
    }

    /// Open `file` of `dir` as tab 1 and wait for its first check.
    fn open(svc: &mut LangService, dir: &Path, file: &str) -> (PathBuf, CodeState) {
        let path = dir.join(file);
        let st = CodeState::new(&std::fs::read_to_string(&path).unwrap());
        svc.sync(1, Some(&path), Some(dir), zl::Lang::Other, &st.buf, false);
        let v = st.buf.version();
        wait_for(svc, "the first check", |s| s.checked(1, v));
        (path, st)
    }

    /// The tab's events to the provider (as the view does).
    fn events(svc: &mut LangService, st: &mut CodeState) -> Option<Popup> {
        let mut out = None;
        for e in st.take_events() {
            if let Some(p) = svc.event(1, &st.buf, &e) {
                out = Some(p);
            }
        }
        out
    }

    /// Byte position of the `nth` `needle` plus `delta` bytes.
    fn at(st: &CodeState, needle: &str, nth: usize, delta: usize) -> Pos {
        let t = st.text();
        let mut from = 0;
        let mut off = 0;
        for _ in 0..=nth {
            off = from + t[from..].find(needle).unwrap_or_else(|| panic!("{needle:?}"));
            from = off + 1;
        }
        st.buf.pos_at(off + delta)
    }

    /// U7.4 (2): typing a Kit call in the Kit's C demo: `(` brings the
    /// signature with the first parameter stressed and the routine's
    /// contract under it; `,` moves to the next; `)` closes it; Esc too.
    #[test]
    fn signature_help_follows_the_call() {
        let dir = game_copy("sig", "kit/demo-c", &[]);
        let mut svc = LangService::new();
        let (path, mut st) = open(&mut svc, &dir, "main.c");
        let p = at(&st, "        move_ship(k);", 0, 0);
        st.set_caret(Pos::new(p.line, 8));
        st.type_text("kit_spr_set(", 1.0);
        let _ = path;
        let _ = events(&mut svc, &mut st);
        wait_for(&mut svc, "signature help", |s| {
            s.apply(1, &mut st);
            st.signature.is_some()
        });
        let sig = st.signature.clone().unwrap();
        assert_eq!(sig.kind, PopupKind::Signature);
        let first = sig.text.lines().next().unwrap();
        assert!(first.contains("kit_spr_set("), "{}", sig.text);
        let (a, b) = sig.emphasis.expect("a parameter stressed");
        let p0 = first[a..b].to_string();
        assert!(sig.text.contains("\nin: A = ") && sig.text.contains("\nclobbers: "), "the contract: {}", sig.text);
        assert_eq!(sig.at, Pos::new(p.line, 8), "anchored at the callee");
        // The next parameter after a comma.
        st.type_text("SHIP,", 2.0);
        let v = st.buf.version();
        let _ = events(&mut svc, &mut st);
        wait_for(&mut svc, "the second parameter", |s| {
            s.apply(1, &mut st);
            st.signature.as_ref().and_then(|x| x.emphasis).is_some_and(|(a, b)| st.signature.as_ref().unwrap().text.lines().next().unwrap()[a..b] != p0)
                && st.buf.version() == v
        });
        // `)` ends the call: it closes.
        st.type_text("0,0,0,0,0)", 3.0);
        let _ = events(&mut svc, &mut st);
        wait_for(&mut svc, "closed after )", |s| {
            s.apply(1, &mut st);
            st.signature.is_none()
        });
        // Ctrl+Shift+Space inside the call again; Esc closes.
        let c = st.caret();
        st.set_caret(Pos::new(c.line, c.col - 3));
        assert!(st.key(egui::Key::Space, egui::Modifiers::CTRL | egui::Modifiers::SHIFT, 4.0));
        let _ = events(&mut svc, &mut st);
        wait_for(&mut svc, "Ctrl+Shift+Space", |s| {
            s.apply(1, &mut st);
            st.signature.is_some()
        });
        assert!(st.key(egui::Key::Escape, egui::Modifiers::NONE, 5.0));
        assert!(st.signature.is_none());
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// U7.4 (3): a misspelt call: once checked, the lightbulb is on its
    /// line; Ctrl+. brings the fixes (the closest name first).
    #[test]
    fn lightbulb_and_quick_fixes() {
        let dir = game_copy("fix", "kit/demo-c", &[]);
        let mut svc = LangService::new();
        let (path, mut st) = open(&mut svc, &dir, "main.c");
        let p = at(&st, "        move_ship(k);", 0, 16);
        st.set_caret(p);
        st.backspace(false, 1.0);
        let _ = events(&mut svc, &mut st);
        let v = st.buf.version();
        wait_for(&mut svc, "the check", |s| {
            s.sync(1, Some(&path), Some(&dir), zl::Lang::Other, &st.buf, true);
            s.checked(1, v)
        });
        wait_for(&mut svc, "the lightbulb", |s| {
            s.apply(1, &mut st);
            s.lightbulb(1) == Some(p.line)
        });
        assert!(st.key(egui::Key::Period, egui::Modifiers::COMMAND, 2.0));
        let _ = events(&mut svc, &mut st);
        let mut fixes = Vec::new();
        wait_for(&mut svc, "the fixes", |s| {
            for n in s.take_nav() {
                if let Nav::Actions { fixes: f, line, .. } = n {
                    assert_eq!(line, p.line);
                    fixes = f;
                }
            }
            !fixes.is_empty()
        });
        assert!(fixes[0].title.starts_with("Did you mean move_ship?") && fixes[0].preferred, "{fixes:#?}");
        assert_eq!(fixes[0].edits[0].old, "move_shp");
        assert_eq!(fixes[0].edits[0].new, "move_ship");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// A deliberate error typed into a real game (C, C on Kit 2, BASIC):
    /// after the debounce the check puts a squiggle at the name's span,
    /// with the message as its tooltip; the error gutter has it.
    #[test]
    fn squiggle_after_a_deliberate_error() {
        for (game, with, file, needle, delta, typed, message, cols) in [
            ("kit/demo-c", &[][..], "main.c", "        move_balls();", 18, "z", "move_ballsz", (8, 19)),
            ("glimmerwood2", &[][..], "main.c", "    e->x = e->hx;", 8, "q", "no member named 'xq'", (7, 9)),
            ("skerry-bas", &["skerry"][..], "main.bas", "    msg_t = MSG_TIME\n", 20, "X", "MSG_TIMEX", (12, 21)),
        ] {
            let dir = game_copy(&format!("sq-{}", file.replace('.', "-")), game, with);
            let mut svc = LangService::new();
            let (path, mut st) = open(&mut svc, &dir, file);
            let v = st.buf.version();
            assert_eq!(svc.problems(1, v).0, 0, "{game}: {:?}", svc.diagnostics(1, v));
            let p = at(&st, needle, 0, delta);
            st.set_caret(p);
            st.type_text(typed, 1.0);
            events(&mut svc, &mut st);
            let v = st.buf.version();
            // Debounced: not sent at once.
            svc.sync(1, Some(&path), Some(&dir), zl::Lang::Other, &st.buf, true);
            assert!(!svc.checked(1, v));
            let t = wait_for(&mut svc, "the check after the edit", |s| {
                s.sync(1, Some(&path), Some(&dir), zl::Lang::Other, &st.buf, true);
                s.checked(1, v)
            });
            let ds = svc.diagnostics(1, v);
            let e = ds.iter().find(|d| d.error).unwrap_or_else(|| panic!("{game}: no error in {ds:?}"));
            assert!(e.message.contains(message), "{game}: {e:?}");
            assert_eq!((e.line, e.col, e.end_col), (p.line, cols.0, cols.1), "{game}: {e:?}");
            let mut decos = Vec::new();
            svc.decorations(1, &st.buf, p.line..p.line + 1, &mut decos);
            let d = decos.iter().find(|d| d.style == DecoStyle::Squiggle && d.color == theme::ERROR).expect("a squiggle");
            assert_eq!((d.start, d.end), (Pos::new(p.line, cols.0), Pos::new(p.line, cols.1)), "{game}");
            assert!(d.tooltip.as_deref().is_some_and(|t| t.contains(message)), "{d:?}");
            eprintln!(
                "{game} {file}: keystroke to squiggle {:.0} ms (debounce {} ms; worker check {:.1} ms; waited {:.0} ms)",
                svc.stats.keystroke_to_diags,
                DEBOUNCE.as_millis(),
                svc.stats.check_ms,
                t.as_secs_f64() * 1000.0
            );
            // Fixed again: no error after the next check.
            st.backspace(false, 2.0);
            events(&mut svc, &mut st);
            let v = st.buf.version();
            wait_for(&mut svc, "the check after the fix", |s| {
                s.sync(1, Some(&path), Some(&dir), zl::Lang::Other, &st.buf, true);
                s.checked(1, v)
            });
            assert_eq!(svc.problems(1, v).0, 0, "{game}: {:?}", svc.diagnostics(1, v));
            let _ = std::fs::remove_dir_all(dir.parent().unwrap());
        }
    }

    /// Hover on a Kit routine shows its `;@` contract and comment; on an
    /// asm instruction its T-states.
    #[test]
    fn hover_shows_a_kit_contract_and_t_states() {
        let dir = game_copy("hover", "glimmerwood2", &[]);
        let mut svc = LangService::new();
        let (_, mut st) = open(&mut svc, &dir, "main.c");
        let p = at(&st, "kit_print_glyph(", 0, 6);
        assert!(svc.event(1, &st.buf, &CodeEvent::Hovered(p)).is_none(), "the answer comes later");
        let t = wait_for(&mut svc, "the hover", |s| s.hover_ready.is_some());
        svc.apply(1, &mut st);
        let pop = st.popup.clone().expect("a hover popup");
        assert_eq!(pop.kind, PopupKind::Hover);
        assert_eq!(pop.at, st.buf.word_at(p).0, "at the word's start (the view closes it when the pointer leaves the word)");
        assert!(pop.text.contains(";@ print_glyph(A=glyph:u8, B=col:u8, C=row:u8"), "{}", pop.text);
        assert!(pop.text.contains("cost 386") && pop.text.contains("draw glyph A"), "{}", pop.text);
        eprintln!("hover of kit_print_glyph: {:.2} ms (request to popup; waited {:.1} ms)", svc.stats.hover_ms, t.as_secs_f64() * 1000.0);
        // An asm instruction of the Kit (a file beside the project).
        let mut svc2 = LangService::new();
        let (_, mut st) = open(&mut svc2, &dir, "../kit/sprites.asm");
        let p = at(&st, "djnz", 0, 1);
        svc2.event(1, &st.buf, &CodeEvent::Hovered(p));
        wait_for(&mut svc2, "the asm hover", |s| s.hover_ready.is_some());
        svc2.apply(1, &mut st);
        let text = st.popup.clone().expect("a hover").text;
        assert!(text.starts_with("DJNZ") && text.contains("13/8 T"), "{text}");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// Typing `->` after a struct pointer opens the fields by itself, each
    /// with its type; Enter inserts; a stale answer is dropped.
    #[test]
    fn completion_after_arrow() {
        let dir = game_copy("arrow", "glimmerwood2", &[]);
        let mut svc = LangService::new();
        let (_, mut st) = open(&mut svc, &dir, "main.c");
        // "    e->x = e->hx;": take back "->x" and type "->" again.
        let p = at(&st, "    e->x = e->hx;", 0, 5);
        st.select(p, Pos::new(p.line, p.col + 3));
        st.type_text("-", 1.0);
        events(&mut svc, &mut st);
        st.type_text(">", 1.05);
        assert!(events(&mut svc, &mut st).is_none(), "no list yet: the worker answers");
        let t = wait_for(&mut svc, "the completion", |s| s.complete_ready.is_some());
        svc.apply(1, &mut st);
        let pop = st.popup.clone().expect("a completion list after ->");
        assert_eq!(pop.kind, PopupKind::Completion);
        let names: Vec<&str> = pop.items.iter().map(|i| i.label.as_str()).collect();
        for f in ["x", "y", "hx", "hy", "st"] {
            assert!(names.contains(&f), "{f} after e->: {names:?}");
        }
        assert!(pop.items.iter().all(|i| !i.detail.is_empty() && i.detail.chars().count() <= DETAIL_CHARS), "{:?}", pop.items);
        assert_eq!(pop.from, Pos::new(p.line, p.col + 2));
        eprintln!("completion after ->: {:.2} ms (request to list; waited {:.1} ms), {} items", svc.stats.completion_ms, t.as_secs_f64() * 1000.0, pop.items.len());
        // Typing on filters the last list at once (and asks again).
        st.type_text("h", 1.1);
        let quick = events(&mut svc, &mut st).expect("the last list, filtered");
        assert!(quick.items.iter().all(|i| i.label.contains('h')) && quick.items[0].label.starts_with('h'), "{:?}", quick.items);
        st.popup = Some(quick);
        wait_for(&mut svc, "the second answer", |s| s.complete_ready.is_some());
        // An answer for an older text is dropped.
        let mut stale = CodeState::new(st.text());
        stale.type_text("!", 2.0);
        svc.apply(1, &mut stale);
        assert!(stale.popup.is_none(), "a stale answer opened a list");
        // Enter inserts the item in place of the word.
        let i = st.popup.as_ref().unwrap().items.iter().position(|i| i.label == "hx").expect("hx");
        st.accept(i, 3.0);
        assert!(st.buf.line(p.line).starts_with("    e->hx = e->hx;"), "{}", st.buf.line(p.line));
        // Completion off: '->' opens nothing.
        svc.settings.auto_complete = false;
        st.type_text("->", 4.0);
        assert!(events(&mut svc, &mut st).is_none());
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The T-states column for known asm lines: taken / not taken, bytes,
    /// hot lines coloured; off: no column.
    #[test]
    fn t_states_column() {
        let dir = std::env::temp_dir().join(format!("ferrite-u73b-tstates-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("t.asm"), "        org $8000\nstart:  ld a,(ix+5)\n        djnz start\n        ldir\n        nop\n        db 1,2,3\n        ret\n").unwrap();
        let mut svc = LangService::new();
        assert!(svc.gutter_columns(1).is_empty());
        svc.settings.tstates = true;
        let (_, st) = open(&mut svc, &dir, "t.asm");
        assert_eq!(svc.gutter_columns(1).len(), 2, "T-states and bytes");
        let cell = |svc: &mut LangService, c, l| svc.gutter_cell(1, &st.buf, c, l);
        let ld = cell(&mut svc, 0, 1).expect("ld a,(ix+5)");
        assert_eq!(ld.text, "19");
        assert_eq!(ld.color, None, "19 T is not hot");
        assert_eq!(cell(&mut svc, 1, 1).unwrap().text, "3");
        let dj = cell(&mut svc, 0, 2).expect("djnz");
        assert_eq!(dj.text, "13/8");
        assert!(dj.tooltip.as_deref().is_some_and(|t| t.contains("13 T-states taken, 8 not taken")), "{dj:?}");
        let ldir = cell(&mut svc, 0, 3).expect("ldir");
        assert_eq!((ldir.text.as_str(), ldir.color), ("21/16", Some(theme::WARN)), "a hot line");
        assert_eq!(cell(&mut svc, 0, 4).unwrap().text, "4");
        assert!(cell(&mut svc, 0, 5).is_none() && cell(&mut svc, 1, 5).is_some_and(|c| c.text == "3"), "data: bytes only: {:?}", svc.cost(1, 5));
        svc.settings.tstates = false;
        assert!(svc.gutter_columns(1).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// While the worker checks a big file the frames go on: each frame
    /// (sync, answers, the view drawn) stays far below the check's time.
    #[test]
    fn no_frame_waits_for_the_worker() {
        let dir = std::env::temp_dir().join(format!("ferrite-u73b-big-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut text = String::from("        org $8000\n");
        for i in 0..3_000 {
            text.push_str(&format!("l{i}:     ld a,(ix+{})\n        djnz l{i}\n        call l{}\n", i % 100, (i * 7) % 3_000));
        }
        std::fs::write(dir.join("big.asm"), &text).unwrap();
        let path = dir.join("big.asm");
        let ctx = egui::Context::default();
        let mut svc = LangService::new();
        svc.set_ctx(&ctx);
        svc.settings.tstates = true;
        let mut st = CodeState::new(&text);
        let mut t = 0.0;
        let frame = |svc: &mut LangService, st: &mut CodeState, t: &mut f64| -> f64 {
            let t0 = Instant::now();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0))),
                time: Some(*t),
                ..Default::default()
            };
            *t += 1.0 / 60.0;
            let mut out = ctx.run_ui(raw, |ui| {
                svc.sync(1, Some(&path), None, zl::Lang::Other, &st.buf, true);
                svc.apply(1, st);
                CodeView::new(egui::Id::unique("big"), st).provider(svc, 1).show(ui);
            });
            out.textures_delta.clear();
            t0.elapsed().as_secs_f64() * 1000.0
        };
        frame(&mut svc, &mut st, &mut t);
        // Type, then draw frames while the worker checks.
        st.set_caret(Pos::new(5, 0));
        st.type_text("x", t);
        let v = st.buf.version();
        let mut worst: f64 = 0.0;
        let mut frames = 0;
        let t0 = Instant::now();
        while !svc.checked(1, v) {
            assert!(t0.elapsed() < Duration::from_secs(120), "no check");
            worst = worst.max(frame(&mut svc, &mut st, &mut t));
            frames += 1;
            std::thread::sleep(Duration::from_millis(4));
        }
        eprintln!(
            "big.asm ({} lines): the worker's check took {:.0} ms; {frames} frames meanwhile, the slowest {worst:.1} ms",
            st.buf.line_count(),
            svc.stats.check_ms
        );
        assert!(frames >= 5, "frames went on while the worker checked ({frames})");
        assert!(worst < 50.0, "a frame took {worst:.1} ms");
        assert!(svc.stats.check_ms > worst * 2.0, "the check ({:.0} ms) is the worker's, not a frame's ({worst:.1} ms)", svc.stats.check_ms);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// U7.3c: an untitled tab holding the Kit demo's C, checked as asm
    /// (the old default) floods; as C it is one clear diagnostic (an
    /// untitled text has no project, so no `kit.h`); as Text, no checks.
    /// Each change of language drops the old diagnostics and checks again.
    #[test]
    fn untitled_language_changes_recheck() {
        let text = std::fs::read_to_string(games().join("kit/demo-c/main.c")).unwrap();
        let st = CodeState::new(&text);
        let v = st.buf.version();
        let mut svc = LangService::new();
        svc.sync(7, None, None, zl::Lang::Asm, &st.buf, true);
        wait_for(&mut svc, "the asm check", |s| s.checked(7, v));
        let (asm_errors, _) = svc.problems(7, v);
        assert!(asm_errors >= FLOOD_LINES, "C checked as asm: {asm_errors} errors");
        assert!(svc.flood(7, v), "the flood guard is on");
        let mut deco = Vec::new();
        svc.decorations(7, &st.buf, 0..st.buf.line_count(), &mut deco);
        assert_eq!(deco.len(), FLOOD_SHOWN, "only the first squiggles");
        // C: the asm diagnostics go at once, then the C check.
        svc.sync(7, None, None, zl::Lang::C, &st.buf, true);
        assert!(svc.diagnostics(7, v).is_empty(), "the old language's diagnostics are dropped");
        wait_for(&mut svc, "the C check", |s| s.checked(7, v));
        let diags = svc.diagnostics(7, v);
        eprintln!("untitled C: {diags:?}");
        assert_eq!(diags.iter().filter(|d| d.error).count(), 1, "one clear diagnostic: {diags:?}");
        assert!(diags[0].message.starts_with("kit.h, asm.h: an untitled text has no game project"), "{diags:?}");
        assert!(diags.iter().all(|d| d.source != "asm"), "no asm checks: {diags:?}");
        assert!(!svc.flood(7, v));
        // Text: no checks.
        svc.sync(7, None, None, zl::Lang::Other, &st.buf, true);
        assert!(!svc.covers(7) && svc.diagnostics(7, v).is_empty());
        // ...and back to asm: checked again.
        svc.sync(7, None, None, zl::Lang::Asm, &st.buf, true);
        wait_for(&mut svc, "the asm check again", |s| s.checked(7, v));
        assert_eq!(svc.problems(7, v).0, asm_errors);
    }

    /// The flood guard: errors on at least 15 lines and on more than half
    /// of the non-blank ones.
    #[test]
    fn flood_guard() {
        let d = |line: usize, error: bool| Diag { line, col: 0, end_line: line, end_col: 1, error, message: "x".into(), source: "asm" };
        let errs = |n: usize| (0..n).map(|l| d(l, true)).collect::<Vec<_>>();
        assert!(flooded(&errs(15), 20));
        assert!(!flooded(&errs(14), 20), "fewer than 15 lines");
        assert!(!flooded(&errs(15), 30), "half or fewer of the lines");
        assert!(flooded(&errs(16), 30));
        // Several on one line count once; warnings not at all.
        let mut v = errs(15);
        v.extend((0..15).map(|l| d(l, true)));
        assert!(!flooded(&v, 40));
        let warns: Vec<Diag> = (0..20).map(|l| d(l, false)).collect();
        assert!(!flooded(&warns, 20));
    }

    #[test]
    fn paths_relative_to_the_project() {
        let root = Path::new("/g/games/glimmerwood2");
        assert_eq!(relative(root, Path::new("/g/games/glimmerwood2/main.c")).as_deref(), Some("main.c"));
        assert_eq!(relative(root, Path::new("/g/games/kit/sprites.asm")).as_deref(), Some("../kit/sprites.asm"));
        assert_eq!(absolute(root, "../kit/sprites.asm"), PathBuf::from("/g/games/kit/sprites.asm"));
        assert_eq!(root_for(Path::new("/g/games/kit/screen.asm"), Some(root)), root);
        assert_eq!(root_for(Path::new("/elsewhere/x.asm"), Some(root)), PathBuf::from("/elsewhere"));
        assert_eq!(root_for(Path::new("/elsewhere/x.asm"), None), PathBuf::from("/elsewhere"));
        assert!(in_comment(zl::Lang::Asm, "  ld a,1 ; lo") && !in_comment(zl::Lang::Asm, "  ld a,"));
        assert!(in_comment(zl::Lang::C, "x = 1; // ab") && in_comment(zl::Lang::C, "s = \"ab") && !in_comment(zl::Lang::C, "s->"));
        assert!(in_comment(zl::Lang::Basic, "PRINT \"ab") && in_comment(zl::Lang::Basic, "REM ab"));
    }
}
