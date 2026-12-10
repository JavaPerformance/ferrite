//! The project model: the manifest, the documents (with unsaved overlay
//! text), the Kit's modules and generated bindings resolved as the real
//! build resolves them, the analyses cached per unit, and the facts of
//! the last successful build.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use zx_pack::Manifest;
use zx_pack::include::{expand_includes, normalise};
use zxc_contract::Contract;

use crate::text::{Lines, hash, word_at};
use crate::*;

/// A document of the project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    pub path: String,
    pub lang: Lang,
    /// A Game Kit module (or a generated binding): not the game's own.
    pub kit: bool,
}

type Read = Box<dyn Fn(&str) -> io::Result<Vec<u8>>>;
type List = Box<dyn Fn(&str) -> io::Result<Vec<String>>>;

/// The Kit as the build selects it.
#[derive(Default)]
pub(crate) struct KitInfo {
    /// The selected modules' paths (with what they use), build order.
    pub modules: Vec<String>,
    /// Routine contracts by asm name: (module path, contract).
    pub routines: HashMap<String, (String, Contract)>,
    pub values: Values,
    /// `;@ callback` shapes of the Kit's modules.
    pub callbacks: Vec<Contract>,
}

/// What the last successful build knows.
#[derive(Default)]
pub(crate) struct BuildFacts {
    pub symbols: HashMap<String, u16>,
    /// Compiled lines: (file, 0-based line) -> cost.
    pub lines: HashMap<(String, u32), LineCost>,
    /// Hand-written asm lines: (file, 0-based line) -> (address, bytes).
    pub asm: HashMap<(String, u32), (u16, Vec<u8>)>,
    /// S6: compiled files' bytes per line and per function, by file.
    pub bytes: HashMap<String, crate::FileBytes>,
}

pub struct Project {
    read: Read,
    list: List,
    pub(crate) manifest: Option<Manifest>,
    manifest_error: Option<String>,
    overlays: HashMap<String, String>,
    /// Generated files by project path (`build/include/kit.h`, ...).
    pub(crate) generated: HashMap<String, String>,
    pub(crate) kit: Option<KitInfo>,
    kit_error: Vec<String>,
    units: HashMap<String, Unit>,
    pub(crate) facts: Option<BuildFacts>,
    pub(crate) options: zxc::Options,
    /// Global labels and EQUs of every asm document: name -> file.
    asm_names: std::cell::OnceCell<HashMap<String, (String, String)>>,
    /// EQU values of every asm document, in build order.
    asm_values: std::cell::OnceCell<Values>,
    /// U7.4: the last texts read with their line starts, for `diag_at`
    /// and `span_of` (a file with 40,000 errors read its text and line
    /// starts 40,000 times: 36,000 lines took 17 s). Cleared whenever a
    /// text can change: `set_text`, `clear_text`, `reload` and each
    /// analysis.
    lines_memo: std::cell::RefCell<HashMap<String, std::rc::Rc<(String, Lines)>>>,
}

pub(crate) const GENERATED: [&str; 6] = ["build/include/kit.h", "build/include/kit.bas", "build/include/asm.h", "build/include/asm.bas", "build/include/assets.h", "build/include/assets.bas"];

impl Project {
    /// A project on disk (the folder with `ferrite-game.toml`).
    pub fn open(dir: impl AsRef<Path>) -> Project {
        let root: PathBuf = dir.as_ref().to_path_buf();
        let r2 = root.clone();
        Project::with_files(Box::new(move |p| std::fs::read(r2.join(normalise(p)))), Box::new(zxc::project::lister(&root)))
    }

    /// A project read through `read` (project-relative paths) and `list`
    /// (the file names in a directory), as the project build reads it.
    pub fn with_files(read: Read, list: List) -> Project {
        let mut p = Project {
            read,
            list,
            manifest: None,
            manifest_error: None,
            overlays: HashMap::new(),
            generated: HashMap::new(),
            kit: None,
            kit_error: Vec::new(),
            units: HashMap::new(),
            facts: None,
            options: zxc::Options::default(),
            asm_names: std::cell::OnceCell::new(),
            asm_values: std::cell::OnceCell::new(),
            lines_memo: Default::default(),
        };
        p.reload();
        p
    }

    /// Read the manifest again and resolve the Kit (after the manifest or
    /// an asm file's `;@` lines changed; the editor calls it on save).
    pub fn reload(&mut self) {
        self.lines_memo.borrow_mut().clear();
        self.units.clear();
        self.asm_names = std::cell::OnceCell::new();
        self.asm_values = std::cell::OnceCell::new();
        self.generated.clear();
        self.kit = None;
        self.kit_error.clear();
        let text = self.text(zx_pack::include::MANIFEST);
        self.manifest = None;
        self.manifest_error = None;
        match text.map(|t| Manifest::parse(&t)) {
            Some(Ok(m)) => self.manifest = Some(m),
            Some(Err(e)) => self.manifest_error = Some(e.to_string()),
            None => self.manifest_error = Some("no ferrite-game.toml".into()),
        }
        if let Some(m) = &self.manifest {
            self.options = zxc::project::options(m);
        }
        if let Some(m) = &self.manifest && !m.assets.is_empty() {
            match zxc::project::assets::editor_files(m, &|p| self.bytes(p)) {
                Ok(files) => self.generated.extend(files),
                Err(e) => self.manifest_error = Some(e.to_string()),
            }
        }
        self.resolve_kit();
    }

    /// The Kit's modules and bindings: `zxc::kit::prepare` on the
    /// manifest's `[kit]`, and `asm.h` from the project's own `;@` lines,
    /// as `zxc::project::build_project_with` makes them.
    fn resolve_kit(&mut self) {
        let Some(m) = self.manifest.clone() else { return };
        let main_lang = Lang::of(&m.source);
        let compiled = std::iter::once(&m.source).chain(&m.sources).any(|s| matches!(Lang::of(s), Lang::C | Lang::Basic));
        let layout_compiled = matches!(main_lang, Lang::C | Lang::Basic);
        // The game's asm, includes expanded (the Kit looks for names it defines).
        let mut game_text = String::new();
        let mut asm_files: Vec<(String, String)> = Vec::new();
        let read = |p: &str| -> io::Result<Vec<u8>> { self.bytes(p) };
        for s in std::iter::once(&m.source).chain(&m.sources) {
            if Lang::of(s) == Lang::Asm
                && let Ok(ex) = expand_includes(s, &read)
            {
                game_text.push_str(&ex.text);
                game_text.push('\n');
                for f in ex.files {
                    if !asm_files.iter().any(|x| x.0 == f) {
                        let t = self.text(&f).unwrap_or_default();
                        asm_files.push((f, t));
                    }
                }
            }
        }
        let mut kit_values = Values::new();
        let mut records = Vec::new();
        let mut kit_paths: Vec<String> = Vec::new();
        if let Some(spec) = &m.kit {
            let mut spec = spec.clone();
            spec.config.retain(|(n, _, _)| !n.eq_ignore_ascii_case("strip") && !n.eq_ignore_ascii_case("inline"));
            let heap = if layout_compiled { m.compile.heap.unwrap_or(zxc_rt::DEFAULT_HEAP) } else { 0 };
            let list = |d: &str| (self.list)(d);
            match zxc::kit::prepare(&spec, &game_text, heap, &read, &list) {
                Ok(kb) => {
                    let mut info = KitInfo { values: kb.values.clone(), ..KitInfo::default() };
                    for md in &kb.modules {
                        info.modules.push(md.path.clone());
                        for c in &md.decls.contracts {
                            info.routines.insert(c.name.clone(), (md.path.clone(), c.clone()));
                        }
                        info.callbacks.extend(md.decls.callbacks.iter().cloned());
                    }
                    kit_paths = info.modules.clone();
                    kit_values = kb.values.clone();
                    records = kb.records.clone();
                    self.generated.insert(GENERATED[0].into(), kb.header.clone());
                    self.generated.insert(GENERATED[1].into(), kb.basic.clone());
                    self.generated.insert("build/kit.asm".into(), kb.config.clone());
                    if !kb.steps.is_empty() {
                        self.generated.insert(zxc::kit::STEPS_FILE.into(), kb.steps.clone());
                    }
                    self.kit = Some(info);
                }
                Err(e) => self.kit_error = e,
            }
        }
        if compiled {
            let own: Vec<(&(String, String), zxc_contract::Declarations)> = asm_files
                .iter()
                .filter(|(p, _)| !kit_paths.contains(p) && !p.starts_with("build/"))
                .map(|f| (f, zxc_contract::parse_source(&f.1)))
                .filter(|(_, d)| !(d.contracts.is_empty() && d.vars.is_empty() && d.consts.is_empty() && d.structs.is_empty()))
                .collect();
            if !own.is_empty() {
                let texts: Vec<&str> = own.iter().map(|(f, _)| f.1.as_str()).collect();
                let values = zxc_contract::bind::values(&texts, &kit_values);
                let sources: Vec<zxc_contract::bind::Source> =
                    own.iter().map(|(f, d)| zxc_contract::bind::Source { file: &f.0, decls: d, text: &f.1 }).collect();
                let style = if self.kit.is_some() { zxc_contract::bind::Style::asm_with_kit(&records) } else { zxc_contract::bind::Style::asm() };
                let b = zxc_contract::bind::generate(&sources, &|n| values.get(n).copied(), &style);
                self.generated.insert(GENERATED[2].into(), b.c);
                self.generated.insert(GENERATED[3].into(), b.basic);
                // The project's own routines' contracts, for hover.
                let kit = self.kit.get_or_insert_with(KitInfo::default);
                for ((p, _), d) in &own {
                    for c in &d.contracts {
                        kit.routines.entry(c.name.clone()).or_insert_with(|| (p.clone(), c.clone()));
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ files

    /// Set a document's unsaved text (an open tab).
    pub fn set_text(&mut self, path: &str, text: &str) {
        let p = normalise(path);
        self.lines_memo.borrow_mut().remove(&p);
        self.overlays.insert(p.clone(), text.to_string());
        if p == zx_pack::include::MANIFEST {
            self.reload();
        }
    }

    /// Forget a document's unsaved text (saved or closed).
    pub fn clear_text(&mut self, path: &str) {
        let p = normalise(path);
        self.lines_memo.borrow_mut().remove(&p);
        self.overlays.remove(&p);
    }

    /// A file's text and its line starts, read once until the text can
    /// change (see `lines_memo`).
    pub(crate) fn text_lines(&self, path: &str) -> std::rc::Rc<(String, Lines)> {
        let p = normalise(path);
        if let Some(t) = self.lines_memo.borrow().get(&p) {
            return t.clone();
        }
        let t = self.text(&p).unwrap_or_default();
        let l = Lines::new(&t);
        let rc = std::rc::Rc::new((t, l));
        self.lines_memo.borrow_mut().insert(p, rc.clone());
        rc
    }

    /// A file's text: unsaved text, a generated file, or the file.
    pub fn text(&self, path: &str) -> Option<String> {
        let p = normalise(path);
        if let Some(t) = self.overlays.get(&p) {
            return Some(t.clone());
        }
        if let Some(t) = self.generated.get(&p) {
            return Some(t.clone());
        }
        (self.read)(&p).ok().and_then(|b| String::from_utf8(b).ok())
    }

    pub(crate) fn bytes(&self, path: &str) -> io::Result<Vec<u8>> {
        let p = normalise(path);
        if let Some(t) = self.overlays.get(&p).or_else(|| self.generated.get(&p)) {
            return Ok(t.clone().into_bytes());
        }
        (self.read)(&p)
    }

    /// The manifest (`None` with [`Project::manifest_error`]).
    pub fn manifest(&self) -> Option<&Manifest> {
        self.manifest.as_ref()
    }

    pub fn manifest_error(&self) -> Option<&str> {
        self.manifest_error.as_deref()
    }

    /// Text of a generated binding (`build/include/kit.h`, ...).
    pub fn generated(&self, path: &str) -> Option<&str> {
        self.generated.get(path).map(String::as_str)
    }

    /// The selected Kit modules (paths), as the build selects them.
    pub fn kit_modules(&self) -> Vec<String> {
        self.kit.as_ref().map(|k| k.modules.clone()).unwrap_or_default()
    }

    /// Global labels and EQUs of every asm document (name -> file), read
    /// once per [`Project::reload`].
    pub(crate) fn asm_names(&self) -> &HashMap<String, (String, String)> {
        self.asm_names.get_or_init(|| {
            let mut out = HashMap::new();
            for d in self.documents().into_iter().filter(|d| d.lang == Lang::Asm) {
                let Some(t) = self.text(&d.path) else { continue };
                let sigs: HashMap<String, String> = if t.contains(";@") {
                    zxc_contract::parse_source(&t).contracts.iter().map(|c| (c.name.clone(), c.signature())).collect()
                } else {
                    HashMap::new()
                };
                for l in t.lines() {
                    if let Ok(s) = z80_asm::tooling::line(l)
                        && let Some((n, _)) = s.label
                        && !n.starts_with('.')
                    {
                        let sig = sigs.get(&n).cloned().unwrap_or_default();
                        out.entry(n).or_insert_with(|| (d.path.clone(), sig));
                    }
                }
            }
            out
        })
    }

    /// The EQU values of the program's asm (the game's files, then the
    /// Kit's), as `zxc_contract::bind::values` reads them.
    pub(crate) fn asm_values(&self) -> &Values {
        self.asm_values.get_or_init(|| {
            let texts: Vec<String> = self.documents().into_iter().filter(|d| d.lang == Lang::Asm).filter_map(|d| self.text(&d.path)).collect();
            let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
            let known = self.kit.as_ref().map(|k| k.values.clone()).unwrap_or_default();
            zxc_contract::bind::values(&refs, &known)
        })
    }

    /// The Kit's API: its modules and its generated bindings (not the
    /// project's own `asm.h`/`asm.bas`).
    pub(crate) fn is_kit_api(&self, path: &str) -> bool {
        path == GENERATED[0] || path == GENERATED[1] || path == zxc::kit::STEPS_FILE || path == "build/kit.asm" || self.kit.as_ref().is_some_and(|k| k.modules.iter().any(|m| m == path))
    }

    pub(crate) fn is_kit_path(&self, path: &str) -> bool {
        path.starts_with("build/") || self.kit.as_ref().is_some_and(|k| k.modules.iter().any(|m| m == path))
    }

    /// The project's documents: the manifest's sources (asm with their
    /// includes), the generated bindings and the Kit's modules.
    pub fn documents(&self) -> Vec<Document> {
        let mut out: Vec<Document> = Vec::new();
        let mut add = |path: String, kit: bool| {
            if !out.iter().any(|d| d.path == path) {
                out.push(Document { lang: Lang::of(&path), path, kit });
            }
        };
        if let Some(m) = &self.manifest {
            let read = |p: &str| self.bytes(p);
            for s in std::iter::once(&m.source).chain(&m.sources) {
                let s = normalise(s);
                if Lang::of(&s) == Lang::Asm {
                    match expand_includes(&s, &read) {
                        Ok(ex) => ex.files.into_iter().for_each(|f| add(f, false)),
                        Err(_) => add(s, false),
                    }
                } else {
                    add(s, false);
                }
            }
        }
        if let Some(m) = &self.manifest {
            for (label, _) in &m.assets {
                let path = format!("build/assets/{label}.asm");
                if self.generated.contains_key(&path) { add(path, false); }
            }
        }
        for g in GENERATED {
            if self.generated.contains_key(g) {
                add(g.to_string(), true);
            }
        }
        for m in self.kit_modules() {
            add(m, true);
        }
        out
    }

    // ------------------------------------------------------------ analyses

    fn deps_valid(&self, u: &Unit) -> bool {
        u.deps.iter().all(|(p, h)| self.text(p).is_some_and(|t| hash(&t) == *h))
    }

    /// The unit that analyses `path` (a C header: a translation unit that
    /// includes it), analysed if needed.
    pub(crate) fn unit_for(&mut self, path: &str) -> Option<String> {
        let path = normalise(path);
        let lang = Lang::of(&path);
        let is_tu = match lang {
            Lang::C => path.ends_with(".c") || path.ends_with(".C"),
            Lang::Basic => !path.to_ascii_lowercase().ends_with(".bi") && !path.starts_with("build/"),
            Lang::Asm => true,
            _ => return None,
        };
        if is_tu {
            self.ensure(&path);
            return Some(path);
        }
        // A header: the first source that read it.
        let tus: Vec<String> = self.documents().into_iter().filter(|d| d.lang == lang && !d.kit && (d.path.ends_with(".c") || d.path.ends_with(".bas"))).map(|d| d.path).collect();
        for t in &tus {
            self.ensure(t);
            if self.units.get(t).is_some_and(|u| u.deps.iter().any(|(p, _)| *p == path)) {
                return Some(t.clone());
            }
        }
        // On its own.
        self.ensure(&path);
        Some(path)
    }

    pub(crate) fn ensure(&mut self, path: &str) {
        if let Some(u) = self.units.get(path)
            && self.deps_valid(u)
        {
            return;
        }
        self.lines_memo.borrow_mut().clear();
        let u = match Lang::of(path) {
            Lang::C => crate::c::analyse(self, path),
            Lang::Basic => crate::basic::analyse(self, path),
            Lang::Asm => crate::asm::analyse(self, path),
            _ => Unit::default(),
        };
        self.units.insert(path.to_string(), u);
    }

    /// Every definition the analysed units know.
    pub(crate) fn all_defs(&self) -> Vec<Def> {
        self.units.values().flat_map(|u| u.defs.iter().cloned()).collect()
    }

    pub(crate) fn unit(&self, key: &str) -> Option<&Unit> {
        self.units.get(key)
    }

    /// Analyse every document (references and rename are project-wide).
    pub(crate) fn ensure_all(&mut self) -> Vec<String> {
        let docs: Vec<Document> = self.documents();
        let mut keys = Vec::new();
        for d in docs {
            let tu = match d.lang {
                Lang::C => d.path.ends_with(".c"),
                Lang::Basic => d.path.ends_with(".bas") && !d.path.starts_with("build/"),
                Lang::Asm => true,
                _ => false,
            };
            if tu {
                self.ensure(&d.path);
                keys.push(d.path);
            }
        }
        keys
    }

    // ------------------------------------------------------------ helpers

    pub(crate) fn span_of(&self, path: &str, line: u32, col: u32, len: u32) -> Span {
        let tl = self.text_lines(path);
        tl.1.span(&tl.0, line as usize, col as usize, len as usize)
    }

    pub(crate) fn loc(&self, o: &Occ) -> Location {
        Location { path: o.path.clone(), span: self.span_of(&o.path, o.line, o.col, o.len) }
    }

    /// The occurrence at an editor position, and its unit.
    pub(crate) fn occ_at(&mut self, path: &str, pos: Pos) -> Option<(String, Occ)> {
        let path = normalise(path);
        let key = self.unit_for(&path)?;
        let text = self.text(&path)?;
        let lines = Lines::new(&text);
        let off = lines.offset_of(&text, pos);
        let line_start = lines.offset(pos.line as usize, 0);
        let bcol = (off - line_start) as u32;
        let u = self.units.get(&key)?;
        let hit = u.occ.iter().filter(|o| o.path == path && o.line == pos.line && o.col <= bcol && bcol <= o.col + o.len).min_by_key(|o| o.len)?;
        Some((key, hit.clone()))
    }

    // ------------------------------------------------------------ features

    /// Errors and warnings of one document from the real front end, fast
    /// enough to run (debounced) while typing: C (preprocess, parse,
    /// lower the translation unit), BASIC (parse and lower the program),
    /// asm (assemble the file with the project's other symbols defined).
    pub fn check(&mut self, path: &str) -> Vec<Diagnostic> {
        let path = normalise(path);
        if Lang::of(&path) == Lang::Manifest {
            return self.manifest_diagnostics();
        }
        let Some(key) = self.unit_for(&path) else { return Vec::new() };
        let mut ds: Vec<Diagnostic> = self.units.get(&key).map(|u| u.diags.clone()).unwrap_or_default();
        if key != path {
            ds.retain(|d| d.path == path);
        }
        ds
    }

    fn manifest_diagnostics(&self) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        if let Some(e) = &self.manifest_error {
            let line = e.split("line ").nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse::<u32>().ok()).unwrap_or(1);
            out.push(self.diag_at(zx_pack::include::MANIFEST, line, 1, Severity::Error, e.clone(), None, "manifest"));
        }
        for e in &self.kit_error {
            out.push(self.diag_at(zx_pack::include::MANIFEST, 1, 1, Severity::Error, e.clone(), None, "kit"));
        }
        out
    }

    /// A diagnostic at a front end's 1-based line and column (bytes),
    /// widened to the word there.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn diag_at(&self, path: &str, line: u32, col: u32, severity: Severity, message: String, code: Option<String>, source: &'static str) -> Diagnostic {
        let tl = self.text_lines(path);
        let (text, lines) = (&tl.0, &tl.1);
        let l = line.max(1) as usize - 1;
        let lt = lines.line(text, l);
        let c = (col.max(1) as usize - 1).min(lt.len());
        let ls = lines.offset(l, 0);
        let len = match word_at(text, ls + c, b"$.") {
            Some((s, e)) if s == ls + c => e - s,
            _ => {
                if c < lt.len() {
                    lt[c..].chars().next().map_or(1, |ch| ch.len_utf8())
                } else {
                    0
                }
            }
        };
        Diagnostic { path: path.to_string(), span: lines.span(text, l, c, len), severity, message, code, source }
    }

    /// Build the whole project as the studio does (`zxc::project`), and
    /// keep its facts (symbol addresses, per-line costs) for hover and
    /// the T-states gutter. Slower: on save or on request.
    pub fn build(&mut self) -> BuildResult {
        let Some(m) = self.manifest.clone() else {
            return BuildResult { ok: false, diagnostics: self.manifest_diagnostics(), summary: self.manifest_error.clone().unwrap_or_default() };
        };
        let read = |p: &str| self.bytes(p);
        let list = |d: &str| (self.list)(d);
        match zxc::project::build_project_with(&m, &read, &list) {
            Ok(pb) => {
                let facts = crate::c::facts(&pb);
                let diagnostics = pb.build.warnings.iter().filter_map(|w| self.parse_message(w, Severity::Warning)).collect();
                let summary = format!("built: {} files", pb.files.len());
                for (p, t) in &pb.generated {
                    self.generated.insert(p.clone(), t.clone());
                }
                self.facts = Some(facts);
                BuildResult { ok: true, diagnostics, summary }
            }
            Err(f) => {
                let mut diagnostics: Vec<Diagnostic> = f
                    .errors
                    .iter()
                    .map(|e| self.diag_at(&normalise(&e.file), e.line as u32, e.column as u32, Severity::Error, e.message.clone(), None, "build"))
                    .collect();
                if diagnostics.is_empty() {
                    diagnostics.push(self.diag_at(zx_pack::include::MANIFEST, 1, 1, Severity::Error, f.message.clone(), None, "build"));
                }
                BuildResult { ok: false, diagnostics, summary: f.message.lines().next().unwrap_or("").to_string() }
            }
        }
    }

    /// `file:line:col: warning: message` (the drivers' text form).
    fn parse_message(&self, m: &str, sev: Severity) -> Option<Diagnostic> {
        let mut it = m.splitn(4, ':');
        let file = it.next()?;
        let line = it.next()?.trim().parse::<u32>().ok()?;
        let third = it.next()?;
        let (col, rest) = match third.trim().parse::<u32>() {
            Ok(c) => (c, it.next().unwrap_or("").to_string()),
            Err(_) => (1, format!("{third}:{}", it.next().unwrap_or(""))),
        };
        let msg = rest.trim().trim_start_matches("warning:").trim_start_matches("error:").trim().to_string();
        Some(self.diag_at(&normalise(file), line, col, sev, msg, None, "build"))
    }

    /// Go to definition: the definitions of the symbol at `pos` (the
    /// real definition first: an asm routine before its binding, a
    /// function's body before its prototypes).
    pub fn definition(&mut self, path: &str, pos: Pos) -> Vec<Location> {
        let Some((_, o)) = self.occ_at(path, pos) else { return Vec::new() };
        if let Some(f) = o.key.strip_prefix("file:") {
            return vec![Location { path: f.to_string(), span: Span::default() }];
        }
        let mut defs = self.defs_of(&o.key);
        defs.sort_by_key(|d| (d.decl, d.path.starts_with("build/"), d.path != o.path));
        let mut out: Vec<Location> = Vec::new();
        for d in defs {
            let l = Location { path: d.path.clone(), span: self.span_of(&d.path, d.line, d.col, d.len) };
            if !out.contains(&l) {
                out.push(l);
            }
        }
        out
    }

    /// Every definition of a key, across the analysed units (the Kit's
    /// modules are analysed on demand).
    pub(crate) fn defs_of(&mut self, key: &str) -> Vec<Def> {
        let mut out: Vec<Def> = self.units.values().flat_map(|u| u.defs.iter().filter(|d| d.key == key).cloned()).collect();
        if out.iter().all(|d| d.path.starts_with("build/")) || out.is_empty() {
            // A Kit routine or another file's label: analyse the asm.
            if let Some(name) = key.strip_prefix("g:") {
                let routine = self.kit.as_ref().and_then(|k| k.routines.get(name).map(|(p, _)| p.clone()));
                let files: Vec<String> = match routine {
                    Some(p) => vec![p],
                    None => self.documents().into_iter().filter(|d| d.lang == Lang::Asm).map(|d| d.path).collect(),
                };
                for f in files {
                    self.ensure(&f);
                }
                out = self.units.values().flat_map(|u| u.defs.iter().filter(|d| d.key == key).cloned()).collect();
            }
        }
        let mut seen = HashSet::new();
        out.retain(|d| seen.insert((d.path.clone(), d.line, d.col)));
        out
    }

    /// Find references: every occurrence of the symbol at `pos` in the
    /// project (definitions included), in every language.
    pub fn references(&mut self, path: &str, pos: Pos) -> Vec<Location> {
        let Some((_, o)) = self.occ_at(path, pos) else { return Vec::new() };
        self.ensure_all();
        let occ = self.occurrences(&o.key);
        occ.iter().map(|o| self.loc(o)).collect()
    }

    pub(crate) fn occurrences(&self, key: &str) -> Vec<Occ> {
        let mut seen = HashSet::new();
        let mut out: Vec<Occ> = Vec::new();
        for u in self.units.values() {
            for o in u.occ.iter().filter(|o| o.key == key) {
                if seen.insert((o.path.clone(), o.line, o.col)) {
                    out.push(o.clone());
                }
            }
        }
        out.sort_by(|a, b| (&a.path, a.line, a.col).cmp(&(&b.path, b.line, b.col)));
        out
    }

    /// Hover at `pos`: a symbol's declaration, type, value or address,
    /// contract and doc comment; an asm instruction's T-states, bytes and
    /// flags.
    pub fn hover(&mut self, path: &str, pos: Pos) -> Option<Hover> {
        let path = normalise(path);
        let text = self.text(&path)?;
        let lines = Lines::new(&text);
        if Lang::of(&path) == Lang::Asm
            && let Some(h) = crate::asm::hover_instruction(self, &path, &text, &lines, pos)
        {
            return Some(h);
        }
        let (_, o) = self.occ_at(&path, pos)?;
        let span = self.span_of(&path, o.line, o.col, o.len);
        let mut defs = self.defs_of(&o.key);
        defs.sort_by_key(|d| (d.decl, d.path.starts_with("build/")));
        let d = defs.first()?.clone();
        let mut h = Hover { span, title: d.detail.clone(), lines: Vec::new() };
        if h.title.is_empty() {
            h.title = d.name.clone();
        }
        // Contracts: a Kit routine or the project's own asm routine.
        if let Some(name) = o.key.strip_prefix("g:")
            && let Some((file, c)) = self.kit.as_ref().and_then(|k| k.routines.get(name)).cloned()
        {
            h.lines.push(format!("asm routine {} ({file})", c.name));
            for l in c.to_lines() {
                h.lines.push(l);
            }
        }
        match d.kind {
            SymbolKind::Equ | SymbolKind::Label | SymbolKind::LocalLabel => {
                if let Some(v) = crate::asm::value_of(self, &d) {
                    h.lines.push(v);
                }
            }
            _ => {}
        }
        if let Some(cont) = &d.container
            && !matches!(d.kind, SymbolKind::Label)
        {
            h.lines.push(format!("in {cont}"));
        }
        h.lines.push(format!("{}:{}", d.path, d.line + 1));
        // The doc comment above the real definition.
        let dt = self.text(&d.path).unwrap_or_default();
        if let Some(doc) = crate::text::doc_above(&dt, &Lines::new(&dt), d.line as usize) {
            h.lines.push(String::new());
            h.lines.extend(doc.lines().map(str::to_string));
        }
        // A binding's own comment (kit.h: the routine's first comment line).
        if d.path.starts_with("build/") && defs.len() == 1 {
            // Already shown above.
        }
        Some(h)
    }

    /// Completion at `pos`, best first.
    pub fn complete(&mut self, path: &str, pos: Pos) -> Completions {
        let path = normalise(path);
        let Some(text) = self.text(&path) else { return Completions::default() };
        let lines = Lines::new(&text);
        let off = lines.offset_of(&text, pos);
        match Lang::of(&path) {
            Lang::C => crate::c::complete(self, &path, &text, &lines, off),
            Lang::Basic => crate::basic::complete(self, &path, &text, &lines, off),
            Lang::Asm => crate::asm::complete(self, &path, &text, &lines, off),
            Lang::Manifest => manifest_complete(&text, &lines, off),
            Lang::Other => Completions::default(),
        }
    }

    /// The analysis of `path` as it is now, without re-analysing (the
    /// last one, possibly of older text): completion stays fast while
    /// typing; `check` refreshes it.
    pub(crate) fn cached_unit(&mut self, path: &str) -> Option<String> {
        let p = normalise(path);
        if self.units.contains_key(&p) {
            return Some(p);
        }
        if let Some(k) = self.units.iter().find(|(_, u)| u.deps.iter().any(|(d, _)| *d == p)).map(|(k, _)| k.clone()) {
            return Some(k);
        }
        self.unit_for(&p)
    }

    /// The symbols of a document (outline).
    pub fn symbols(&mut self, path: &str) -> Vec<Symbol> {
        let path = normalise(path);
        let Some(key) = self.unit_for(&path) else { return Vec::new() };
        let Some(u) = self.units.get(&key) else { return Vec::new() };
        let defs: Vec<Def> = u.defs.iter().filter(|d| d.path == path).cloned().collect();
        defs.into_iter()
            .map(|d| Symbol {
                name: d.name.clone(),
                kind: d.kind,
                location: Location { path: d.path.clone(), span: self.span_of(&d.path, d.line, d.col, d.len) },
                detail: d.detail.clone(),
                container: d.container.clone(),
            })
            .collect()
    }

    /// T-states and bytes per line. asm: each instruction from the
    /// emulator's Z80 core (taken / not taken; contended where the last
    /// build put the line in contended memory). C and BASIC: the last
    /// build's code for each line (static: its instructions summed, as
    /// the build's listing sums them); empty before a build.
    /// S6: the bytes each line of a C or BASIC file and each of its
    /// functions came to in the last build (empty before one).
    pub fn file_bytes(&self, path: &str) -> crate::FileBytes {
        let path = normalise(path);
        self.facts.as_ref().and_then(|f| f.bytes.get(&path).cloned()).unwrap_or_default()
    }

    pub fn line_costs(&mut self, path: &str) -> Vec<LineCost> {
        let path = normalise(path);
        match Lang::of(&path) {
            Lang::Asm => crate::asm::line_costs(self, &path),
            Lang::C | Lang::Basic => {
                let Some(f) = &self.facts else { return Vec::new() };
                let mut v: Vec<LineCost> = f.lines.iter().filter(|((p, _), _)| *p == path).map(|(_, c)| c.clone()).collect();
                v.sort_by_key(|c| c.line);
                v
            }
            _ => Vec::new(),
        }
    }

    /// Rename the symbol at `pos` everywhere in the project: the edits,
    /// or why not (a keyword, a name already in use, shadowing, a Kit
    /// name, a generated file).
    pub fn rename(&mut self, path: &str, pos: Pos, new_name: &str) -> Result<Vec<TextEdit>, String> {
        let path = normalise(path);
        let (o, defs) = self.rename_target(&path, pos)?;
        let d = defs[0].clone();
        let old = d.name.clone();
        let lang = Lang::of(&d.path);
        // The new name: an identifier of every language it appears in.
        let occ = self.occurrences(&o.key);
        let langs: HashSet<Lang> = occ.iter().map(|o| Lang::of(&o.path)).collect();
        let local = old.starts_with('.');
        let core = new_name.strip_prefix('.').unwrap_or(new_name);
        if core.is_empty() || !core.bytes().all(|b| crate::text::is_ident_byte(b) || b == b'$') || core.as_bytes()[0].is_ascii_digit() {
            return Err(format!("'{new_name}' is not a valid name"));
        }
        if local != new_name.starts_with('.') && lang == Lang::Asm {
            return Err(format!("'{old}' is a local label: the new name must {}start with '.'", if local { "" } else { "not " }));
        }
        for l in &langs {
            if is_keyword(*l, core) {
                return Err(format!("'{new_name}' is a keyword (or register) of {l:?}"));
            }
        }
        if new_name == old {
            return Ok(Vec::new());
        }
        // Conflicts: the new name already means something where the
        // symbol is defined or used.
        let new_key = conflict_key(&o.key, &old, new_name);
        if let Some(k) = &new_key
            && !self.defs_of(k).is_empty()
        {
            let other = self.defs_of(k)[0].clone();
            return Err(format!("'{new_name}' is already defined at {}:{} ({:?})", other.path, other.line + 1, other.kind));
        }
        if let Some(why) = self.shadow_conflict(&d, &occ, new_name) {
            return Err(why);
        }
        let mut edits: Vec<TextEdit> = Vec::new();
        // Generated bindings (asm.h, asm.bas) follow on the next build.
        for o in occ.iter().filter(|o| !o.path.starts_with("build/")) {
            let t = self.text(&o.path).unwrap_or_default();
            let lines = Lines::new(&t);
            let off = lines.offset(o.line as usize, o.col as usize);
            let written = t.get(off..off + o.len as usize).unwrap_or("");
            // Only where the old name is written (a binding `kit_` prefix
            // or a `parent.local` path keep their other parts).
            let (a, b) = match written.rfind(old.as_str()) {
                Some(i) if written.len() == old.len() || written.ends_with(old.as_str()) => (i, old.len()),
                _ => continue,
            };
            edits.push(TextEdit { path: o.path.clone(), span: lines.span(&t, o.line as usize, o.col as usize + a, b), new_text: new_name.to_string() });
        }
        Ok(edits)
    }

    /// Whether the symbol at `pos` can be renamed, before a new name is
    /// known (LSP's `prepareRename`, U7.5): the span of its name there,
    /// or why not (no symbol, a Game Kit name from a game's file, a
    /// generated name). The new name's checks are [`Project::rename`]'s.
    pub fn prepare_rename(&mut self, path: &str, pos: Pos) -> Result<Span, String> {
        let path = normalise(path);
        let (o, defs) = self.rename_target(&path, pos)?;
        let old = defs[0].name.as_str();
        let tl = self.text_lines(&path);
        let (t, lines) = (&tl.0, &tl.1);
        let off = lines.offset(o.line as usize, o.col as usize);
        let written = t.get(off..off + o.len as usize).unwrap_or("");
        // Only the old name's characters (as `rename` edits them).
        Ok(match written.rfind(old) {
            Some(i) if written.ends_with(old) => lines.span(t, o.line as usize, o.col as usize + i, old.len()),
            _ => lines.span(t, o.line as usize, o.col as usize, o.len as usize),
        })
    }

    /// The occurrence at `pos` and its symbol's definitions, when the
    /// symbol may be renamed from `path` (`rename`'s checks that do not
    /// depend on the new name).
    fn rename_target(&mut self, path: &str, pos: Pos) -> Result<(Occ, Vec<Def>), String> {
        let Some((_, o)) = self.occ_at(path, pos) else { return Err("no symbol here to rename".into()) };
        self.ensure_all();
        let defs = self.defs_of(&o.key);
        let Some(d) = defs.first().cloned() else { return Err("no definition found for this symbol".into()) };
        let old = d.name.clone();
        // A Kit name from a game's file.
        if defs.iter().any(|d| self.is_kit_api(&d.path)) && !self.is_kit_api(path) {
            return Err(format!(
                "'{old}' is part of the Game Kit's API ({}); a game cannot rename it. Rename it in the Kit itself (its module and every game), or wrap it in a routine of your own",
                defs.iter().find(|d| self.is_kit_api(&d.path)).map(|d| d.path.clone()).unwrap_or_default()
            ));
        }
        // Defined only in generated files (bindings, `gen/` assets).
        let generated = |p: &str| p.starts_with("build/") || p.starts_with("gen/");
        if let Some(g) = defs.iter().find(|d| generated(&d.path) && !d.decl) {
            return Err(format!("'{old}' is defined in a generated file ({}); rename it where it is generated", g.path));
        }
        if defs.iter().all(|d| generated(&d.path)) {
            return Err(format!("'{old}' is declared only in a generated file ({}); rename it at its source", defs[0].path));
        }
        Ok((o, defs))
    }

    /// A rename to `new` that would make an existing name visible at a
    /// use (or hide one): C and BASIC locals against the names around.
    fn shadow_conflict(&mut self, d: &Def, occ: &[Occ], new: &str) -> Option<String> {
        // Names defined in the same units, at file scope or in the same
        // function, that the new name would collide with.
        let units: Vec<&Unit> = self.units.values().collect();
        for u in units {
            for od in &u.defs {
                if od.name != new || od.key == d.key {
                    continue;
                }
                let same_fn = od.container.is_some() && od.container == d.container;
                let global_vs_local = od.container.is_none() && d.container.is_some() && occ.iter().any(|o| o.path == od.path);
                let local_vs_global = d.container.is_none() && od.container.is_some() && occ.iter().any(|o| o.path == od.path && o.line >= od.line);
                if same_fn {
                    return Some(format!("'{new}' is already a name in {} ({}:{})", od.container.clone().unwrap_or_default(), od.path, od.line + 1));
                }
                if global_vs_local {
                    return Some(format!("'{new}' would shadow {:?} '{new}' at {}:{}", od.kind, od.path, od.line + 1));
                }
                if local_vs_global {
                    return Some(format!("'{new}' is a local in {} ({}:{}), which uses this symbol: the local would hide it", od.container.clone().unwrap_or_default(), od.path, od.line + 1));
                }
            }
        }
        None
    }
}

/// The key the new name would have (same namespace).
fn conflict_key(key: &str, old: &str, new: &str) -> Option<String> {
    let (ns, rest) = key.split_once(':')?;
    if let Some(prefix) = rest.strip_suffix(old) {
        return Some(format!("{ns}:{prefix}{new}"));
    }
    // `g:parent.local` renamed with `.new`.
    if let (Some(o), Some(n)) = (old.strip_prefix('.'), new.strip_prefix('.')) {
        let p = rest.strip_suffix(o)?;
        return Some(format!("{ns}:{p}{n}"));
    }
    None
}

/// `ferrite-game.toml`: the keys of the section the cursor is in.
fn manifest_complete(text: &str, lines: &Lines, off: usize) -> Completions {
    let pos = lines.pos_of(text, off);
    let mut section = String::new();
    for l in 0..pos.line as usize {
        let t = lines.line(text, l).trim();
        if t.starts_with('[') {
            section = t.trim_matches(|c| c == '[' || c == ']').trim().to_string();
        }
    }
    let keys: &[(&str, &str)] = match section.as_str() {
        "compile" | "c" => &[
            ("opt", "\"debug\" | \"balanced\" | \"speed\" | \"size\""),
            ("org", "address of the compiled code (0x8000)"),
            ("heap", "bytes for strings and dynamic arrays (0 = none)"),
            ("checks", "bounds, heap and BREAK checks (true/false)"),
            ("next", "the newer optimisations (true/false)"),
            ("float", "\"rom\" | \"own\""),
            ("profile", "a stored profile for PGO (path)"),
            ("banks", "128K banking (\"auto\" or a list)"),
            ("runtime", "\"rom\" | \"kit\" | \"bare\""),
            ("signed_char", "plain char is signed (true/false)"),
        ],
        "basic" => &[
            ("array_base", "0 or 1"),
            ("string_base", "0 or 1"),
            ("ignore_case", "true/false"),
            ("explicit", "true/false"),
            ("strict", "true/false"),
            ("sinclair", "true/false"),
            ("fallback", "\"zxbc\" | \"none\""),
            ("zxbc", "path to zxbc"),
        ],
        "kit" => &[("path", "the Kit's folder (\"../kit\")"), ("modules", "[\"core\", ...]"), ("strip", "leave out unused routines"), ("inline", "paste ;@ inline routines")],
        _ => &[
            ("name", "output name"),
            ("title", ""),
            ("author", ""),
            ("year", ""),
            ("model", "\"48k\" | \"128k\""),
            ("models", "[\"48k\", \"128k\"]"),
            ("source", "where the program starts (.asm, .c, .bas)"),
            ("sources", "more files, any language"),
            ("kit", "true: link the Game Kit"),
            ("formats", "[\"tap\", \"tzx\", \"wav\"]"),
        ],
    };
    let ls = lines.offset(pos.line as usize, 0);
    let (s, e) = word_at(text, off, b"").unwrap_or((off, off));
    let s = s.max(ls);
    let prefix = &text[s..off.max(s)];
    let mut items: Vec<Completion> =
        keys.iter().map(|(k, d)| Completion { label: k.to_string(), insert: format!("{k} = "), detail: d.to_string(), kind: CompletionKind::Key, rank: 0 }).collect();
    sort_items(&mut items, prefix);
    Completions { replace: lines.span(text, pos.line as usize, s - ls, e - s), items }
}
