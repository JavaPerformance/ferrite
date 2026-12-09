//! The graphics studio's core (stage U5.0; UX.md §12.15): one frame that
//! every graphics editor plugs into. The model is `zx_assets` (no UI in
//! it), the same API the AI tools use; this module is its egui face.
//!
//! * [`Session`]: one open asset file (`.anim`, `.zxa`): its document,
//!   its undo history (`zx_assets::UndoStack`, one step a stroke, drag,
//!   transform or accepted AI change), the selected item and layer, the
//!   project's style sheet, the machine target, save, revert, and reload
//!   when the file changes on disk (an AI change the user accepted comes
//!   in as one undo step, "AI: …").
//! * [`Host`]: the common frame round an editor: toolbar (file, target
//!   switcher, compare, zoom, grids, onion skin, clash overlay, colour-blind
//!   preview, undo/redo), tool strip, [`canvas`], properties, [`timeline`],
//!   [`costbar`], [`checks`], the undo history, grabbing from the running
//!   game ([`grab`]).
//! * [`Plugin`]: an editor. It draws its properties (the items it edits
//!   and their settings) and, when it has frames, its timeline; the host
//!   draws the rest. Editors change the document only through
//!   `Session::apply` (typed operations, so every change is undoable and
//!   is something the AI could propose too).
//!
//! # Writing a plug-in
//!
//! 1. Make a type implementing [`Plugin`] in a file of this folder:
//!    `name`, `edits` (the item kinds it edits), `properties`; optionally
//!    `onion`, `timeline`, `tick`, `keys`, `tools`.
//! 2. Change the document with `s.apply("label", Op::…)`: `Op::Put` for
//!    an item's new settings, `Op::Paint` / `Op::Attrs` for pixels and
//!    colours (the canvas does those for images), `Op::Rename`,
//!    `Op::Remove`. Never mutate `s.doc` directly.
//! 3. Register it in [`Host::default`]. The host picks the first plug-in
//!    that edits the selected item's kind.
//! 4. Test it with `script::Harness` (open the studio, click, check the
//!    document and the undo labels) and add headless screenshots.

mod animation;
mod interchange;
// U5.3: the animation studio (keyframes, paths, frames, rigs).
pub mod anim;
pub mod canvas;
pub mod checks;
// U5.2: the clash studio (plan, heat map, optimiser, machines, ULAplus).
pub mod clash;
pub mod costbar;
pub mod flight;
pub mod grab;
pub mod iso;
#[cfg(feature = "ai")]
mod pictures;
pub mod pixel;
pub mod rig;
pub mod road;
pub mod rooms;
pub mod scrollmap;
pub mod targets;
pub mod timeline;
pub mod vector;
pub mod vector_engine;
pub mod vector_model;
pub mod vector_opt;
pub mod vector_pic;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use egui::RichText;
use zx_assets::cvd::Vision;
use zx_assets::model::{Document, Item, Kind};
use zx_assets::{Op, StyleSheet, Target, UndoStack};

use super::theme::{self, Status};
#[cfg(feature = "ai")]
pub use pictures::proposal_pictures;

/// How often the open file is checked for changes on disk.
const RELOAD: Duration = Duration::from_secs(1);

/// What the studio around the editor knows.
pub struct Env<'a> {
    pub project: Option<&'a Path>,
    /// The machine's memory (for Grab), when the emulation thread
    /// publishes it.
    pub snapshot: Option<&'a crate::emu::DebugSnapshot>,
    /// Live reload is on and the running build reads this
    /// project-relative file.
    pub live_reads: &'a dyn Fn(&str) -> bool,
}

/// An editor in the common frame.
pub trait Plugin {
    /// Its sub-view's name ("Animation").
    fn name(&self) -> &'static str;
    /// Does it edit items of this kind?
    fn edits(&self, kind: Kind) -> bool;
    /// The Properties panel: the items it edits and the selected one's
    /// settings.
    fn properties(&mut self, ui: &mut egui::Ui, s: &mut Session);
    /// Extra tools under the drawing tools.
    fn tools(&mut self, _ui: &mut egui::Ui, _s: &mut Session) {}
    /// Images to onion-skin round the selected one: (before, after),
    /// nearest first.
    fn onion(&self, _s: &Session, _depth: usize) -> (Vec<String>, Vec<String>) {
        (Vec::new(), Vec::new())
    }
    /// The timeline, when the selected item has frames or keys (false:
    /// none to show).
    fn timeline(&mut self, _ui: &mut egui::Ui, _s: &mut Session) -> bool {
        false
    }
    /// Every frame, shown or not (playback).
    fn tick(&mut self, _ctx: &egui::Context, _s: &mut Session) {}
    /// Its keys while the canvas has focus (frames, playback).
    fn keys(&mut self, _ctx: &egui::Context, _s: &mut Session) {}
    /// The central view instead of the pixel canvas (a map's rooms):
    /// true when it drew it. It uses the canvas's zoom, focus and rect.
    fn central(&mut self, _ui: &mut egui::Ui, _s: &mut Session, _canvas: &mut canvas::CanvasState) -> bool {
        false
    }
    /// It draws the central view itself for the selected item: the host
    /// leaves out the pixel tools and the canvas's letter keys.
    fn own_view(&self, _s: &Session) -> bool {
        false
    }
    /// The cost bar instead of the host's (true: drawn).
    fn cost_bar(&mut self, _ui: &mut egui::Ui, _s: &Session) -> bool {
        false
    }
    /// It takes the frame whatever is selected (the pixel editor's image
    /// converter while it is open).
    fn claims(&self, _s: &Session) -> bool {
        false
    }
}

/// A stroke in progress: its pixels applied one by one, recorded as one
/// undo step when the button comes up.
struct Stroke {
    label: String,
    redo: Vec<Op>,
    undo: Vec<Op>,
}

/// One open asset file.
pub struct Session {
    pub path: Option<PathBuf>,
    pub doc: Document,
    pub undo: UndoStack<Op>,
    /// The selected item's name.
    pub selected: Option<String>,
    /// The layer the canvas paints (0: the base).
    pub layer: usize,
    pub style: StyleSheet,
    /// Where the style sheet came from (project-relative).
    pub style_path: Option<String>,
    pub target: Target,
    pub vision: Vision,
    /// A line for the toolbar: what just happened, or what went wrong.
    pub status: Option<(Status, String)>,
    /// The file changed on disk while there were unsaved edits.
    pub changed_on_disk: bool,
    /// What the checks panel points at on the canvas.
    pub highlight: Option<zx_assets::critique::Place>,
    /// Bumped on every change (caches key on it).
    pub version: u64,
    /// The item the editor works on as a whole (the animation whose
    /// frame is selected): the checks look at it too.
    pub context: Option<String>,
    /// A picture to cut into frames (Import frames from PNG): its name.
    pub import: Option<(String, zx_gfx::Image)>,
    /// The editor asks the studio for a PNG to import frames from.
    pub want_png: bool,
    /// A tape to run in the studio's machine (the map editor's Play from
    /// here): its name, bytes and the model.
    pub play: Option<(String, Vec<u8>, zx::Model)>,
    /// The pixel editor asks the studio for a picture to convert.
    pub want_picture: bool,
    /// A picture to convert (from the studio's file dialog).
    pub picture: Option<(String, zx_gfx::Image)>,
    /// Open the pixel editor's converter.
    pub open_converter: bool,
    /// The pixel editor asks for the export dialog (layouts, binaries,
    /// checked asm) on an item; the studio opens it.
    pub want_export: Option<crate::ui::studio::ExportSource>,
    project: Option<PathBuf>,
    /// The open document's old export root after Close project. Reopening
    /// that project can reconnect it. Opening a different asset releases it.
    detached_from: Option<PathBuf>,
    stroke: Option<Stroke>,
    stamp: Option<SystemTime>,
    checked: Instant,
}

impl Default for Session {
    fn default() -> Session {
        Session {
            path: None,
            doc: Document::default(),
            undo: UndoStack::new(),
            selected: None,
            layer: 0,
            style: StyleSheet::default(),
            style_path: None,
            target: Target::Zx48,
            vision: Vision::Normal,
            status: None,
            changed_on_disk: false,
            highlight: None,
            version: 0,
            context: None,
            import: None,
            want_png: false,
            play: None,
            want_picture: false,
            picture: None,
            open_converter: false,
            want_export: None,
            project: None,
            detached_from: None,
            stroke: None,
            stamp: None,
            checked: Instant::now(),
        }
    }
}

/// A file's modification time.
fn stamp_of(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// The asset files of a project: every `.anim` and `.zxa` under it
/// (hidden folders and build output left out), sorted.
pub fn project_files(dir: &Path) -> Vec<PathBuf> {
    fn walk(d: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(ft) = e.file_type() else { continue };
            if name.starts_with('.') || ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                if depth < 6 && name != "target" && name != "build" {
                    walk(&e.path(), depth + 1, out);
                }
            } else if zx_assets::is_asset_path(&name) {
                out.push(e.path());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, 0, &mut out);
    out.sort();
    out
}

impl Session {
    /// The file's name relative to the project (else its file name).
    pub fn rel(&self) -> String {
        let Some(p) = &self.path else { return "(no file)".into() };
        match self.project.as_deref().and_then(|d| p.strip_prefix(d).ok()) {
            Some(r) => r.to_string_lossy().replace('\\', "/"),
            None => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        }
    }

    pub fn project(&self) -> Option<&Path> {
        self.project.as_deref()
    }

    pub fn set_project(&mut self, dir: Option<&Path>) {
        if let Some(previous) = &self.detached_from {
            if !dir.is_some_and(|current| super::assembler::same_file(previous, current)) {
                return;
            }
            self.detached_from = None;
        }
        if self.project.as_deref() != dir {
            self.project = dir.map(Path::to_path_buf);
            self.load_style();
        }
    }

    pub fn detach_project(&mut self) {
        if let Some(previous) = self.project.take() {
            if self.path.is_some() || self.dirty() {
                self.detached_from = Some(previous);
            }
            self.load_style();
        }
        self.play = None;
    }

    /// The project's style sheet (gfx/style.txt or style.txt).
    pub fn load_style(&mut self) {
        self.style = StyleSheet::default();
        self.style_path = None;
        let Some(dir) = self.project.clone() else { return };
        for p in zx_assets::style::PATHS {
            let full = dir.join(p);
            if let Ok(t) = std::fs::read_to_string(&full) {
                match StyleSheet::parse(&t) {
                    Ok(s) => {
                        self.style = s;
                        self.style_path = Some(p.to_string());
                    }
                    Err(e) => self.note(Status::Error, format!("{p}: {e}")),
                }
                return;
            }
        }
    }

    pub fn note(&mut self, s: Status, text: impl Into<String>) {
        self.status = Some((s, text.into()));
    }

    /// Open an asset file (its history starts empty).
    pub fn open(&mut self, path: &Path) -> Result<(), String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        // A Kit model file (models/*.toml) is one vector item (U5.6).
        let doc = vector_model::read_file(path, &text).unwrap_or_else(|| zx_assets::text::parse(&text)).map_err(|e| format!("{}: {e}", path.display()))?;
        self.path = Some(path.to_path_buf());
        self.detached_from = None;
        self.stamp = stamp_of(path);
        self.set_doc(doc);
        self.undo = UndoStack::new();
        self.changed_on_disk = false;
        self.status = None;
        Ok(())
    }

    /// Show this document (a new file, tests).
    pub fn set_doc(&mut self, doc: Document) {
        self.doc = doc;
        self.target = self.doc.target.or(self.style.target).unwrap_or(Target::Zx48);
        // The first animation's first frame, else the first item.
        let first = self.doc.anims().next().and_then(|a| a.spans().first().map(|s| s.1.clone()));
        // Else the first map (its editor, U5.4), else the first item.
        let first = first.or_else(|| self.doc.items.iter().find(|i| i.kind() == Kind::Map).map(|i| i.name().to_string()));
        // Else the first isometric room set (its editor, U5.5).
        let first = first.or_else(|| self.doc.items.iter().find(|i| i.kind() == Kind::Iso).map(|i| i.name().to_string()));
        self.selected = first.or_else(|| self.doc.items.first().map(|i| i.name().to_string()));
        self.layer = 0;
        self.version += 1;
    }

    /// A new file in the project: a 16×16 frame and an animation showing
    /// it (format 1 for `.anim`, so K3's tools read it; 2 for `.zxa`).
    pub fn new_file(&mut self, path: &Path) -> Result<(), String> {
        if path.exists() {
            return Err(format!("{} exists", path.display()));
        }
        let mut doc = Document::default();
        if path.extension().is_some_and(|e| e == "anim") {
            doc.format = 1;
        }
        doc.header = vec!["# Sprites and animations: edit in Ferrite's graphics studio.".into()];
        doc.items.push(Item::Image(zx_assets::ImageItem::new("frame0", 16, 16)));
        doc.items.push(Item::Anim(zx_assets::AnimItem::new(
            "idle",
            vec![zx_gfx::anim::Step::Show("frame0".into(), 8), zx_gfx::anim::Step::Goto(0)],
        )));
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        std::fs::write(path, doc.to_text()).map_err(|e| format!("{}: {e}", path.display()))?;
        self.open(path)
    }

    /// Unsaved changes?
    pub fn dirty(&self) -> bool {
        self.stroke.is_some() || !self.undo.at_saved()
    }

    /// Write the file (after the build's checks), and its assembler when
    /// the document says where (`export`): a running game that includes
    /// it gets the change by live reload.
    pub fn save(&mut self) -> Result<(), String> {
        self.end_stroke();
        self.doc.check()?;
        let p = self.path.clone().ok_or("no file to save to")?;
        let text = vector_model::write_file(&p, &self.doc).unwrap_or_else(|| self.doc.to_text());
        std::fs::write(&p, &text).map_err(|e| format!("{}: {e}", p.display()))?;
        let mut also = String::new();
        let mut not_exported = None;
        if let (Some(e), Some(dir)) = (self.doc.export.clone(), self.project.clone()) {
            // Maps (U5.4) add their data and bank images (`<stem>-bankN.bin`
            // next to the export); without maps this is to_asm's text.
            match zx_assets::map::export::doc_asm(&self.doc, &e.prefix, &e.path) {
                Ok((asm, files)) => {
                    let out = dir.join(&e.path);
                    if let Some(d) = out.parent() {
                        let _ = std::fs::create_dir_all(d);
                    }
                    std::fs::write(&out, asm).map_err(|err| format!("{}: {err}", out.display()))?;
                    also = format!(" and {}", e.path);
                    for (f, data) in &files {
                        let out = dir.join(f);
                        std::fs::write(&out, data).map_err(|err| format!("{}: {err}", out.display()))?;
                    }
                    if !files.is_empty() {
                        also += &format!(" ({} bank image{})", files.len(), if files.len() == 1 { "" } else { "s" });
                    }
                }
                Err(err) => not_exported = Some(format!("not its export {}: {err}", e.path)),
            }
        }
        self.stamp = stamp_of(&p);
        self.undo.mark_saved();
        self.changed_on_disk = false;
        match not_exported {
            Some(why) => self.note(Status::Warn, format!("Saved {}, but {why}", self.rel())),
            None => self.note(Status::Ok, format!("Saved {}{also}", self.rel())),
        }
        Ok(())
    }

    /// Read the file again, as one undo step.
    pub fn revert(&mut self) {
        self.reload("Revert to the file on disk");
    }

    fn reload(&mut self, label: &str) {
        let Some(p) = self.path.clone() else { return };
        self.end_stroke();
        let read = std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| vector_model::read_file(&p, &t).unwrap_or_else(|| zx_assets::text::parse(&t)));
        match read {
            Ok(doc) => {
                self.stamp = stamp_of(&p);
                if doc == self.doc {
                    // Same content: take its text (layout) without a step.
                    self.doc.sources = doc.sources;
                } else {
                    self.apply(label, Op::Replace(Box::new(doc)));
                }
                self.undo.mark_saved();
                self.changed_on_disk = false;
                self.fix_selection();
            }
            Err(e) => self.note(Status::Error, format!("{}: {e}", self.rel())),
        }
    }

    /// Look for changes on disk (call every frame; checks once a second).
    /// Without unsaved edits a change is read in as one undo step (named
    /// after the AI's change when it was one); with them, the toolbar asks.
    pub fn poll(&mut self) {
        if self.checked.elapsed() < RELOAD {
            return;
        }
        self.checked = Instant::now();
        let Some(p) = self.path.clone() else { return };
        let now = stamp_of(&p);
        if now == self.stamp || now.is_none() {
            return;
        }
        if self.dirty() {
            self.changed_on_disk = true;
            return;
        }
        let label = self.ai_label().unwrap_or_else(|| "Changed on disk".into());
        self.reload(&label);
        self.note(Status::Info, format!("{} changed on disk: read in ({label}; Undo takes it back)", self.rel()));
    }

    /// "AI: …" when the AI's last graphics change was to this file.
    fn ai_label(&self) -> Option<String> {
        let dir = self.project.as_ref()?;
        let t = std::fs::read_to_string(dir.join(zx_assets::proposal::LAST_CHANGE)).ok()?;
        let mut l = t.lines();
        (l.next()? == self.rel()).then(|| format!("AI: {}", l.next().unwrap_or("change")))
    }

    /// Keep the selection on an item that exists.
    pub fn fix_selection(&mut self) {
        if self.selected.as_deref().is_none_or(|n| self.doc.get(n).is_none()) {
            self.selected = self.doc.items.first().map(|i| i.name().to_string());
        }
        // The layer, tile or glyph painted (zx_assets::pixel's planes).
        let planes = self.selected_item().map_or(1, |i| zx_assets::pixel::planes(i).max(1));
        self.layer = self.layer.min(planes - 1);
    }

    /// Apply an operation as one undo step.
    pub fn apply(&mut self, label: &str, op: Op) -> bool {
        self.end_stroke();
        match self.undo.apply(&mut self.doc, label, op) {
            Ok(()) => {
                self.version += 1;
                self.fix_selection();
                true
            }
            Err(e) => {
                self.note(Status::Error, e);
                false
            }
        }
    }

    /// One pixel operation of the stroke in progress (applied now; the
    /// stroke is one undo step).
    pub fn stroke(&mut self, label: &str, op: Op) {
        match self.doc.apply(&op) {
            Ok(inv) => {
                let s = self.stroke.get_or_insert_with(|| Stroke { label: label.to_string(), redo: Vec::new(), undo: Vec::new() });
                s.redo.push(op);
                s.undo.push(inv);
                self.version += 1;
            }
            Err(e) => self.note(Status::Error, e),
        }
    }

    /// The stroke is over: record it.
    pub fn end_stroke(&mut self) {
        if let Some(mut s) = self.stroke.take() {
            s.undo.reverse();
            self.undo.record(s.label, Op::Batch(s.redo), Op::Batch(s.undo));
        }
    }

    pub fn undo(&mut self) {
        self.end_stroke();
        match self.undo.undo(&mut self.doc) {
            Some(l) => self.note(Status::Info, format!("Undid: {l}")),
            None => self.note(Status::Info, "Nothing to undo"),
        }
        self.version += 1;
        self.fix_selection();
    }

    pub fn redo(&mut self) {
        self.end_stroke();
        match self.undo.redo(&mut self.doc) {
            Some(l) => self.note(Status::Info, format!("Redid: {l}")),
            None => self.note(Status::Info, "Nothing to redo"),
        }
        self.version += 1;
        self.fix_selection();
    }

    pub fn selected_item(&self) -> Option<&Item> {
        self.selected.as_deref().and_then(|n| self.doc.get(n))
    }

    pub fn selected_image(&self) -> Option<&zx_assets::ImageItem> {
        self.selected.as_deref().and_then(|n| self.doc.image(n))
    }

    pub fn select(&mut self, name: &str) {
        if self.selected.as_deref() != Some(name) {
            self.end_stroke();
            self.selected = Some(name.to_string());
            self.layer = 0;
            self.highlight = None;
        }
    }
}

/// Unique id salts for the frame's panels.
const ID: &str = "gfx-host";

/// The common frame and its editors.
pub struct Host {
    pub session: Session,
    plugins: Vec<Box<dyn Plugin>>,
    pub canvas: canvas::CanvasState,
    costbar: costbar::CostBar,
    pub compare: targets::Compare,
    history_open: bool,
    /// The History's before/after picture of the hovered step.
    history_tex: crate::ui::studio::CachedTexture,
    checks: checks::Checks,
    pub grab: grab::Grab,
    /// The clash studio (U5.2), shown instead of the editor while open.
    pub clash: clash::ClashStudio,
    /// The animation studio (U5.3), shown instead of the editor while open.
    pub motion: anim::Studio,
    new_name: String,
    pub import_request: Option<crate::ui::studio::OpenTarget>,
    import_preview: Option<interchange::Preview>,
}

impl Default for Host {
    fn default() -> Host {
        Host {
            session: Session::default(),
            plugins: vec![Box::new(animation::Animation::default()), Box::new(pixel::Pixel::default()), Box::new(rooms::Rooms::default()), Box::new(iso::Iso::default()), Box::new(vector::Vector::default()), Box::new(flight::Flight::default()), Box::new(road::Road::default())],
            canvas: canvas::CanvasState::default(),
            costbar: costbar::CostBar::default(),
            compare: targets::Compare::default(),
            history_open: false,
            history_tex: Default::default(),
            checks: checks::Checks::default(),
            grab: grab::Grab::default(),
            clash: clash::ClashStudio::default(),
            motion: anim::Studio::default(),
            new_name: "sprites".into(),
            import_request: None,
            import_preview: None,
        }
    }
}

impl Host {
    pub fn import_external(&mut self, target: crate::ui::studio::OpenTarget, path: &Path, bytes: &[u8]) {
        self.import_preview = None;
        self.clash.open = false;
        self.motion.open = false;
        match interchange::Preview::load(target, path, bytes, &self.session) {
            Ok(preview) => self.import_preview = Some(preview),
            Err(e) => self.session.note(Status::Error, e),
        }
    }

    /// Open an asset file.
    pub fn open(&mut self, path: &Path) {
        if self.session.dirty() && self.session.path.as_deref() != Some(path) {
            self.session.note(Status::Warn, "Save or revert the changes first");
            return;
        }
        if let Err(e) = self.session.open(path) {
            self.session.note(Status::Error, e);
        }
        self.canvas.reset_selection();
    }

    /// The machine's memory is wanted (the Grab panel is open).
    pub fn wants_memory(&self) -> bool {
        self.grab.open || self.clash.wants_memory()
    }

    /// The open file's name when it has unsaved changes (quitting asks).
    pub fn unsaved(&self) -> Option<String> {
        (self.session.path.is_some() && self.session.dirty()).then(|| self.session.rel())
    }

    /// Save for the quit question's Save all: false (with the reason in
    /// the status) when it could not be written, so quitting stops.
    pub fn save_now(&mut self) -> bool {
        self.session.end_stroke();
        match self.session.save() {
            Ok(()) => true,
            Err(e) => {
                self.session.note(Status::Error, format!("Not saved: {e}"));
                false
            }
        }
    }

    /// A picture to cut into animation frames (the Animation editor's
    /// import panel shows it).
    pub fn import_png(&mut self, name: &str, img: zx_gfx::Image) {
        self.session.import = Some((name.to_string(), img));
        self.grab.open = false;
    }

    /// The editor asked for a PNG to import frames from (once).
    pub fn take_png_request(&mut self) -> bool {
        std::mem::take(&mut self.session.want_png)
    }

    /// The pixel editor asked for a picture to convert (once).
    pub fn take_picture_request(&mut self) -> bool {
        std::mem::take(&mut self.session.want_picture)
    }

    /// The export dialog asked for by the pixel editor.
    pub fn take_export_request(&mut self) -> Option<crate::ui::studio::ExportSource> {
        self.session.want_export.take()
    }

    /// A picture for the pixel editor's converter (it opens).
    pub fn convert_picture(&mut self, name: &str, img: zx_gfx::Image) {
        self.session.picture = Some((name.to_string(), img));
        self.session.open_converter = true;
        self.grab.open = false;
    }

    /// A tape the editor built to run (the map editor's Play from here).
    pub fn take_play(&mut self) -> Option<(String, Vec<u8>, zx::Model)> {
        self.session.play.take()
    }

    /// The plug-in draws the central view itself (no pixel tools).
    fn own_view(&self, pi: Option<usize>) -> bool {
        pi.is_some_and(|i| self.plugins[i].own_view(&self.session))
    }

    /// Every frame, shown or not: file changes, playback, the ZX0 worker.
    pub fn update(&mut self, ctx: &egui::Context) {
        // A drag of a number field is one step: it ends with the button.
        if !ctx.input(|i| i.pointer.any_down()) {
            self.session.end_stroke();
        }
        self.session.poll();
        self.costbar.poll(ctx);
        self.clash.update();
        let s = &mut self.session;
        for p in &mut self.plugins {
            p.tick(ctx, s);
        }
    }

    fn plugin_index(&self) -> Option<usize> {
        if let Some(i) = self.plugins.iter().position(|p| p.claims(&self.session)) {
            return Some(i);
        }
        let kind = self.session.selected_item().map(Item::kind);
        match kind {
            Some(k) => self.plugins.iter().position(|p| p.edits(k)),
            None => (!self.plugins.is_empty()).then_some(0),
        }
    }

    /// The editor frame (UX.md §12.15).
    pub fn ui(&mut self, ui: &mut egui::Ui, env: &Env<'_>) {
        if env.project.is_some() {
            self.session.set_project(env.project);
        }
        let narrow = ui.available_width() < 780.0;
        self.toolbar(ui, env, narrow);
        ui.separator();
        if let Some(preview) = &mut self.import_preview {
            if !preview.ui(ui, &mut self.session) {
                self.import_preview = None;
            }
            return;
        }
        if self.clash.open {
            self.clash.ui(ui, env);
            return;
        }
        if self.motion.open {
            self.motion.ui(ui, &mut self.session, env);
            return;
        }
        if self.session.path.is_none() && self.session.doc.items.is_empty() {
            self.empty(ui, env);
            return;
        }
        let pi = self.plugin_index();
        // The cost bar (the plug-in's own, else the host's), then the
        // timeline, at the bottom.
        let own_view = self.own_view(pi);
        egui::Panel::bottom("gfx-host-cost").show(ui, |ui| {
            if !pi.is_some_and(|i| self.plugins[i].cost_bar(ui, &self.session)) {
                self.costbar.ui(ui, &self.session, env)
            }
        });
        if let Some(i) = pi {
            let (plugins, s) = (&mut self.plugins, &mut self.session);
            let has_timeline = plugins[i].edits(Kind::Anim);
            if has_timeline {
                egui::Panel::bottom("gfx-host-timeline")
                    .resizable(true)
                    .default_size(128.0)
                    .size_range(90.0..=420.0)
                    .show(ui, |ui| {
                        plugins[i].timeline(ui, s);
                    });
            }
        }
        egui::Panel::left("gfx-host-tools").resizable(false).exact_size(canvas::TOOL_STRIP_W).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt((ID, "tools-scroll")).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
                if !own_view {
                    canvas::tool_strip(ui, &mut self.canvas, &mut self.session);
                }
                if let Some(i) = pi {
                    self.plugins[i].tools(ui, &mut self.session);
                }
            });
        });
        if !narrow {
            egui::Panel::right("gfx-host-props")
                .resizable(true)
                .default_size(300.0)
                .size_range(220.0..=420.0)
                .show(ui, |ui| self.properties(ui, pi, env));
        }
        egui::CentralPanel::no_frame().show(ui, |ui| self.central(ui, pi, env));
        if let Some(i) = pi {
            let ctx = ui.ctx().clone();
            if canvas::has_keys(&ctx, &self.canvas) {
                self.plugins[i].keys(&ctx, &mut self.session);
            }
        }
    }

    /// The Properties panel (also the ⚙ popover when narrow).
    fn properties(&mut self, ui: &mut egui::Ui, pi: Option<usize>, env: &Env<'_>) {
        egui::ScrollArea::vertical().id_salt((ID, "props-scroll")).auto_shrink([false, false]).show(ui, |ui| {
            match pi {
                Some(i) => {
                    ui.label(RichText::new(format!("{} editor", self.plugins[i].name())).heading());
                    if self.plugins[i].name() != "Pixel" {
                        // The pixel editor's items and New, from any editor.
                        pixel::new_kinds_row(ui, &mut self.session);
                        ui.separator();
                    }
                    self.plugins[i].properties(ui, &mut self.session);
                }
                None => {
                    ui.label(RichText::new("No editor for this item yet").strong());
                    ui.label("This kind is shown read-only here. The AI can change it (gfx_propose).");
                    items_list(ui, &mut self.session);
                }
            }
            ui.separator();
            document_settings(ui, &mut self.session, env);
            ui.separator();
            self.checks.ui(ui, &mut self.session);
            ui.separator();
            history(ui, &mut self.session, &mut self.history_open, &mut self.history_tex);
        });
    }

    fn central(&mut self, ui: &mut egui::Ui, pi: Option<usize>, env: &Env<'_>) {
        if self.session.changed_on_disk {
            ui.horizontal(|ui| {
                ui.label(theme::status_text(Status::Warn, format!("{} changed on disk, and you have unsaved changes.", self.session.rel())));
                if ui.button("Reload (lose mine)").clicked() {
                    self.session.changed_on_disk = false;
                    self.session.undo.mark_saved();
                    self.session.revert();
                }
                if ui.button("Keep mine").on_hover_text("Saving writes your version over the file").clicked() {
                    self.session.changed_on_disk = false;
                }
            });
        }
        if self.grab.open {
            self.grab.ui(ui, &mut self.session, env);
            return;
        }
        // A plug-in with its own view (the map editor's rooms).
        if let Some(i) = pi
            && self.plugins[i].central(ui, &mut self.session, &mut self.canvas)
        {
            return;
        }
        if self.compare.on {
            self.compare.ui(ui, &self.session, self.canvas.view.zoom);
            ui.separator();
        }
        let (before, after) = match pi {
            Some(i) => self.plugins[i].onion(&self.session, self.canvas.view.onion_depth as usize),
            None => (Vec::new(), Vec::new()),
        };
        canvas::canvas(ui, &mut self.canvas, &mut self.session, &before, &after);
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, env: &Env<'_>, narrow: bool) {
        ui.horizontal_wrapped(|ui| {
            // The file.
            let dirty = self.session.dirty();
            let name = format!("{}{}", self.session.rel(), if dirty { " •" } else { "" });
            let mut pick = None;
            egui::ComboBox::from_id_salt((ID, "file")).selected_text(name).width(160.0).show_ui(ui, |ui| {
                match env.project {
                    Some(dir) => {
                        let files = project_files(dir);
                        if files.is_empty() {
                            ui.label("No .anim or .zxa files in the project yet");
                        }
                        for f in files {
                            let n = f.strip_prefix(dir).unwrap_or(&f).to_string_lossy().into_owned();
                            if ui.selectable_label(Some(&f) == self.session.path.as_ref(), n).clicked() {
                                pick = Some(f);
                            }
                        }
                    }
                    None => {
                        ui.label("Open a game project to list its graphics files");
                    }
                }
            })
            .response
            .on_hover_text("The asset file (• unsaved changes)");
            if let Some(f) = pick {
                self.open(&f);
            }
            let can_import = self.session.path.as_ref().is_none_or(|p| p.to_str().is_some_and(zx_assets::is_asset_path));
            ui.add_enabled_ui(can_import, |ui| {
                ui.menu_button("Import…", |ui| {
                    use crate::ui::studio::OpenTarget;
                    for (label, target) in [("Aseprite animation…", OpenTarget::Aseprite), ("Tiled room…", OpenTarget::Tiled)] {
                        if ui.button(label).clicked() {
                            self.import_request = Some(target);
                            ui.close();
                        }
                    }
                });
            }).response.on_disabled_hover_text("Open a .zxa or .anim graphics document to import assets");
            if ui
                .add_enabled(dirty && self.session.path.is_some(), egui::Button::new("💾 Save"))
                .on_hover_text(if self.session.project().is_some() {
                    "Save the asset and its configured assembler export"
                } else {
                    "Save the asset file"
                })
                .clicked()
                && let Err(e) = self.session.save()
            {
                self.session.note(Status::Error, e);
            }
            if ui.add_enabled(self.session.path.is_some(), egui::Button::new("⟲ Revert")).on_hover_text("Read the file again (one undo step)").clicked() {
                self.session.revert();
            }
            ui.separator();
            let u = self.session.undo.undo_label().map(|l| format!("Undo: {l} (Ctrl+Z)")).unwrap_or_else(|| "Nothing to undo".into());
            if ui.add_enabled(self.session.undo.can_undo(), egui::Button::new("↩")).on_hover_text(u).on_disabled_hover_text("Nothing to undo").clicked() {
                self.session.undo();
            }
            let r = self.session.undo.redo_label().map(|l| format!("Redo: {l} (Ctrl+Y)")).unwrap_or_else(|| "Nothing to redo".into());
            if ui.add_enabled(self.session.undo.can_redo(), egui::Button::new("↪")).on_hover_text(r).on_disabled_hover_text("Nothing to redo").clicked() {
                self.session.redo();
            }
            // The view's controls need a file (the empty state offers one).
            if self.session.path.is_some() || !self.session.doc.items.is_empty() {
                ui.separator();
                targets::switcher(ui, &mut self.session, narrow);
                self.compare.toggle(ui);
                ui.separator();
                canvas::view_controls(ui, &mut self.canvas, self.session.target);
                targets::vision(ui, &mut self.session);
                if ui.toggle_value(&mut self.grab.open, "📥 Grab").on_hover_text("Take a part of the running game's screen as a new image").changed() {
                    self.grab.reset();
                }
            }
            if ui.toggle_value(&mut self.motion.open, "🎬 Motion").on_hover_text("The animation studio: keyframes and easing on named sequences, motion paths that compile to K3's actor paths and waves, frame by frame with an onion skin, cut-out rigs; each sequence's bytes and T-states").changed() && self.motion.open {
                self.clash.open = false;
            }
            if ui.toggle_value(&mut self.clash.open, "🎯 Clash").on_hover_text("The clash studio: the colour plan the game reads, the clash heat map of a recorded session, the optimiser, per-machine previews, the ULAplus palette").changed() && self.clash.open {
                self.motion.open = false;
            }
            if narrow {
                let pi = self.plugin_index();
                ui.menu_button("⚙", |ui| {
                    ui.set_min_width(300.0);
                    self.properties(ui, pi, env);
                })
                .response
                .on_hover_text("Properties (the panel folds here when the tab is narrow)");
            }
            if let Some((st, text)) = &self.session.status {
                ui.label(theme::status_text(*st, text));
            }
        });
        // The editor's keys while the canvas has them (not in text
        // fields); the most specific first (egui ignores extra Shift).
        let ctx = ui.ctx().clone();
        if canvas::has_keys(&ctx, &self.canvas) {
            use egui::{Key as K, Modifiers as M};
            let pressed = |m: M, k: K| ctx.input_mut(|i| i.consume_key(m, k));
            if pressed(M::COMMAND | M::SHIFT, K::Z) || pressed(M::COMMAND, K::Y) {
                self.session.redo();
            }
            if pressed(M::COMMAND, K::Z) {
                self.session.undo();
            }
            if pressed(M::COMMAND, K::S)
                && self.session.dirty()
                && let Err(e) = self.session.save()
            {
                self.session.note(Status::Error, e);
            }
            if pressed(M::SHIFT, K::T) {
                self.compare.on = !self.compare.on;
            }
            // A plug-in with its own view has its own letter keys.
            if !self.own_view(self.plugin_index()) {
                canvas::keys(&ctx, &mut self.canvas, &mut self.session);
            }
        }
    }

    /// No file open: what to do.
    fn empty(&mut self, ui: &mut egui::Ui, env: &Env<'_>) {
        ui.add_space(theme::SPACE_XL);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("No graphics file open").heading());
            ui.add_space(theme::SPACE_M);
            match env.project {
                Some(dir) => {
                    let files = project_files(dir);
                    if files.is_empty() {
                        ui.label("This project has no sprite or animation files (.anim, .zxa) yet.");
                    } else {
                        ui.label("Open one of the project's graphics files:");
                        for f in files {
                            let n = f.strip_prefix(dir).unwrap_or(&f).to_string_lossy().into_owned();
                            if ui.button(format!("📂 {n}")).clicked() {
                                self.open(&f);
                            }
                        }
                    }
                    ui.add_space(theme::SPACE_M);
                    // A row centred under the list.
                    let layout = egui::Layout::left_to_right(egui::Align::Center);
                    ui.allocate_ui_with_layout(egui::vec2(380.0, 26.0), layout, |ui| {
                        ui.label("New file gfx/");
                        ui.add(egui::TextEdit::singleline(&mut self.new_name).desired_width(110.0));
                        for ext in ["anim", "zxa"] {
                            let tip = if ext == "anim" { "Sprites and animations (K3's format, the Kit's build reads it)" } else { "Any graphics: sprites with layers and colours, tiles, fonts, screens" };
                            if ui.button(format!("New .{ext}")).on_hover_text(tip).clicked() {
                                let p = dir.join("gfx").join(format!("{}.{ext}", self.new_name.trim()));
                                if let Err(e) = self.session.new_file(&p) {
                                    self.session.note(Status::Error, e);
                                }
                            }
                        }
                    });
                }
                None => {
                    ui.label("Open a game project (Project > Open…) to edit its sprites and animations,");
                    ui.label("or open an .anim or .zxa file from the project's file list.");
                }
            }
            if let Some((st, text)) = &self.session.status {
                ui.label(theme::status_text(*st, text));
            }
        });
    }
}

/// Every item of the document, to select one (for items no plug-in edits).
pub fn items_list(ui: &mut egui::Ui, s: &mut Session) {
    let mut pick = None;
    for it in &s.doc.items {
        let size = it.size_px().map(|(w, h)| format!(" {w}×{h}")).unwrap_or_default();
        let text = format!("{} {}{size}", it.kind().word(), it.name());
        if ui.selectable_label(s.selected.as_deref() == Some(it.name()), text).clicked() {
            pick = Some(it.name().to_string());
        }
    }
    if let Some(n) = pick {
        s.select(&n);
    }
    vector::new_picture_button(ui, s);
}

/// The document's settings: target, export path (live reload), bank, and
/// the style sheet in use.
fn document_settings(ui: &mut egui::Ui, s: &mut Session, env: &Env<'_>) {
    egui::CollapsingHeader::new(RichText::new("File settings").strong()).id_salt((ID, "doc")).show(ui, |ui| {
        let (mut export, mut prefix) = s.doc.export.as_ref().map(|e| (e.path.clone(), e.prefix.clone())).unwrap_or_default();
        let mut bank = s.doc.bank;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("Export to").on_hover_text("Save also writes the assembler here (project-relative .asm): a game that includes it gets saved changes by live reload");
            changed |= ui.add(egui::TextEdit::singleline(&mut export).desired_width(130.0).hint_text("gfx/sprites.asm")).lost_focus();
        });
        ui.horizontal(|ui| {
            ui.label("labels");
            changed |= ui.add(egui::TextEdit::singleline(&mut prefix).desired_width(60.0).hint_text("gfx_")).lost_focus();
            let mut banked = bank.is_some();
            if ui.checkbox(&mut banked, "bank").on_hover_text("The 128K RAM bank the build puts the data in (main memory when off)").changed() {
                bank = banked.then_some(bank.unwrap_or(3));
                changed = true;
            }
            if let Some(b) = &mut bank {
                changed |= ui.add(egui::DragValue::new(b).range(0..=7)).changed();
            }
        });
        if changed {
            let e = (!export.trim().is_empty()).then(|| zx_assets::Export { path: export.trim().to_string(), prefix: if prefix.trim().is_empty() { "gfx_".into() } else { prefix.trim().to_string() } });
            if e != s.doc.export || bank != s.doc.bank {
                let target = s.doc.target;
                s.apply("File settings", Op::Meta { target, export: e, bank });
            }
        }
        if let Some(e) = &s.doc.export {
            if s.project().is_none() {
                ui.label(RichText::new(format!("Open this asset's project to export {} when saving.", e.path)).color(theme::TEXT_WEAK));
            } else if (env.live_reads)(&e.path) {
                ui.label(theme::status_text(Status::Ok, format!("The running game includes {}: saving updates it (live reload)", e.path)));
            } else {
                ui.label(RichText::new(format!("Saving writes {}. Include it in the game, then Build & Run with Live reload on to see changes as you save.", e.path)).color(theme::TEXT_WEAK));
            }
        }
        match &s.style_path {
            Some(p) => ui.label(RichText::new(format!("Style sheet {p}: {}", s.style.describe())).color(theme::TEXT_WEAK)),
            None => ui.label(RichText::new("No style sheet (gfx/style.txt): sizes, outline, light, palette and budgets for editors and the AI").color(theme::TEXT_WEAK)),
        };
    });
}

/// The undo history: every step named, newest last; clicking one undoes
/// or redoes to it. AI steps are marked.
fn history(ui: &mut egui::Ui, s: &mut Session, open: &mut bool, tex: &mut crate::ui::studio::CachedTexture) {
    let n = s.undo.done().len();
    let r = egui::CollapsingHeader::new(RichText::new(format!("History ({n})")).strong()).id_salt((ID, "history")).open(Some(*open)).show(ui, |ui| {
        let mut target: Option<usize> = None;
        if ui.selectable_label(n == 0, "(as opened)").clicked() {
            target = Some(0);
        }
        for (k, st) in s.undo.done().iter().enumerate() {
            let text = format!("{}{}", if st.ai { "✨ " } else { "" }, st.label);
            let r = ui.selectable_label(k + 1 == n, text);
            let r = r.on_hover_ui(|ui| {
                ui.label(format!("Changes {}", step_items(&st.redo)));
                let key = crate::ui::studio::hash_of(&(s.version, k, "history"));
                let t = tex.get(ui.ctx(), "gfx-history", key, || step_picture(s, k).unwrap_or_else(|| zx_gfx::Image::filled(1, 1, [0, 0, 0, 0])));
                if t.size()[0] > 1 {
                    ui.add(egui::Image::new((t.id(), t.size_vec2())));
                    ui.label(RichText::new("before · after (changed pixels outlined)").small().color(theme::TEXT_WEAK));
                }
            });
            if r.clicked() {
                target = Some(k + 1);
            }
        }
        for (k, st) in s.undo.undone().iter().rev().enumerate() {
            let text = RichText::new(format!("{}{}", if st.ai { "✨ " } else { "" }, st.label)).color(theme::TEXT_DISABLED);
            if ui.selectable_label(false, text).on_hover_text("Undone: click to redo to here").clicked() {
                target = Some(n + k + 1);
            }
        }
        if let Some(t) = target {
            while s.undo.done().len() > t && s.undo.can_undo() {
                s.undo();
            }
            while s.undo.done().len() < t && s.undo.can_redo() {
                s.redo();
            }
        }
    });
    if r.header_response.clicked() {
        *open = !*open;
    }
}

/// A step's visual diff: its first item before and after it, the changed
/// pixels outlined (the document is rewound to that step on a copy).
pub fn step_picture(s: &Session, k: usize) -> Option<zx_gfx::Image> {
    use zx_assets::render::{Look, item, outline_changes, sheet};
    let done = s.undo.done();
    let step = done.get(k)?;
    let mut after = s.doc.clone();
    for st in done[k + 1..].iter().rev() {
        after.apply(&st.undo).ok()?;
    }
    let mut before = after.clone();
    before.apply(&step.undo).ok()?;
    let name = step.redo.items().into_iter().next()?;
    let size = after.get(&name).or(before.get(&name)).and_then(Item::size_px).unwrap_or((8, 8));
    let scale = (160 / size.0.max(size.1).max(1)).clamp(1, 8);
    let look = Look::editor(scale);
    let b = before.get(&name).map(|i| item(&before, i, look));
    let a = after.get(&name).map(|i| item(&after, i, look));
    Some(match (b, a) {
        (Some(b), Some(a)) => {
            let (marked, _) = outline_changes(&b, &a, scale);
            sheet(&[b, marked], 8)
        }
        (Some(x), None) | (None, Some(x)) => x,
        (None, None) => return None,
    })
}

fn step_items(op: &Op) -> String {
    let v = op.items();
    if v.is_empty() { "the file's settings".into() } else { v.join(", ") }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod rooms_tests;
#[cfg(test)]
mod pixel_tests;
#[cfg(test)]
mod anim_tests;
