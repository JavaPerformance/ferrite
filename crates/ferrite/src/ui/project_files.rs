//! The Project tab's file tree: the project folder's files and folders,
//! rescanned every couple of seconds (so files the AI designer or an
//! editor writes show up). Sources and text open in the Editor (each in a
//! tab; open files are marked, ● while they have unsaved changes);
//! pictures open in the graphics studio; tapes, snapshots, screens and
//! disks load into the machine. For Kit games the section links to the
//! sprite editor and says how Kit sprites are made. Hidden
//! entries (`.ferrite/`, dot files) are left out and symbolic links are
//! not followed.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::RichText;

use super::Action;
use super::studio::OpenTarget;

/// Stop scanning past this many entries (a project folder is small; this
/// keeps a mistaken huge folder from stalling the UI).
const MAX_ENTRIES: usize = 3000;
const MAX_DEPTH: usize = 8;
const RESCAN: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq)]
struct Node {
    name: String,
    path: PathBuf,
    /// None for a folder.
    size: Option<u64>,
    children: Vec<Node>,
}

/// What clicking a file does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Opens in the Editor.
    Text,
    /// Loads into the machine.
    Machine,
    /// A wireframe model (OBJ): the 3D preview.
    Model,
    /// A picture: the graphics studio's converter.
    Picture,
    /// Sprites and animations (.anim, .zxa): the graphics studio's
    /// Animation editor (U5.0).
    Asset,
    Music,
    Other,
}

fn kind(name: &str) -> Kind {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "asm" | "s" | "inc" | "a80" | "def" | "bas" | "bi" | "c" | "h" | "txt" | "md" | "toml" | "json" | "csv" | "pt3txt" => {
            Kind::Text
        }
        "tap" | "tzx" | "pzx" | "csw" | "wav" | "sna" | "z80" | "slt" | "szx" | "scr" | "dsk" | "trd" | "scl" | "fdi" | "udi" | "mdr" | "rzx"
        | "pok" => Kind::Machine,
        "obj" => Kind::Model,
        "png" | "gif" | "bmp" | "jpg" | "jpeg" => Kind::Picture,
        "anim" | "zxa" => Kind::Asset,
        "pt3" | "fcues" | "mid" | "midi" => Kind::Music,
        _ => Kind::Other,
    }
}

/// A text file the Editor opens (sources, notes, settings).
pub fn is_text(name: &str) -> bool {
    kind(name) == Kind::Text
}

fn icon(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "asm" | "s" | "inc" | "a80" | "def" | "bas" | "bi" | "c" | "h" => "📝",
        "md" | "txt" => "📄",
        "toml" | "json" | "csv" => "⚙",
        "tap" | "tzx" | "pzx" | "csw" | "wav" => "📼",
        "sna" | "z80" | "slt" | "szx" | "rzx" => "💾",
        "scr" | "png" | "gif" | "bmp" | "jpg" | "jpeg" => "🖼",
        "obj" => "📐",
        "dsk" | "trd" | "scl" | "fdi" | "udi" | "mdr" => "💽",
        "pt3" | "fcues" | "mid" | "midi" | "ay" => "🎵",
        _ => "·",
    }
}

fn scan(dir: &Path, depth: usize, budget: &mut usize) -> Vec<Node> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        if *budget == 0 {
            break;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        // file_type() does not follow symbolic links: links are skipped.
        let Ok(ft) = e.file_type() else { continue };
        *budget -= 1;
        let path = e.path();
        if ft.is_dir() {
            let children = if depth < MAX_DEPTH { scan(&path, depth + 1, budget) } else { Vec::new() };
            out.push(Node { name, path, size: None, children });
        } else if ft.is_file() {
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            out.push(Node { name, path, size: Some(size), children: Vec::new() });
        }
    }
    // Folders first, then by name (case ignored).
    out.sort_by(|a, b| a.size.is_some().cmp(&b.size.is_some()).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

fn size_text(n: u64) -> String {
    super::fmt::size(n)
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct FileTree {
    root: Option<PathBuf>,
    nodes: Vec<Node>,
    truncated: bool,
    scanned: Option<Instant>,
    selected: Option<PathBuf>,
    /// Files open in the Editor: path -> unsaved changes (set before
    /// drawing).
    pub marks: std::collections::HashMap<PathBuf, bool>,
    /// Open the folders down to this file and show it (the Editor's
    /// "Reveal in project").
    reveal: Option<PathBuf>,
}

impl FileTree {
    fn refresh(&mut self, root: &Path) {
        let due = self.root.as_deref() != Some(root) || self.scanned.is_none_or(|t| t.elapsed() >= RESCAN);
        if !due {
            return;
        }
        if self.root.as_deref() != Some(root) {
            self.selected = None;
        }
        let mut budget = MAX_ENTRIES;
        self.nodes = scan(root, 0, &mut budget);
        self.truncated = budget == 0;
        self.root = Some(root.to_path_buf());
        self.scanned = Some(Instant::now());
    }

    /// Show this file: its folders open, scrolled to, selected.
    pub fn reveal(&mut self, path: &Path) {
        self.reveal = Some(path.to_path_buf());
        self.selected = Some(path.to_path_buf());
    }

    /// The tree of `root`, as a collapsible "Files" section.
    pub fn ui(&mut self, ui: &mut egui::Ui, root: &Path, main_source: &Path, actions: &mut Vec<Action>) {
        self.refresh(root);
        ui.ctx().request_repaint_after(RESCAN);
        let mut header = egui::CollapsingHeader::new(RichText::new("Files").strong()).id_salt("proj-files").default_open(true);
        if self.reveal.is_some() {
            header = header.open(Some(true));
        }
        header.show(
            ui,
            |ui| {
                if self.nodes.is_empty() {
                    ui.label(RichText::new("The project folder is empty.").weak());
                    return;
                }
                // The Project tab scrolls as a whole: no scroll area of its own.
                let nodes = std::mem::take(&mut self.nodes);
                for n in &nodes {
                    self.node_ui(ui, n, main_source, actions);
                }
                self.nodes = nodes;
                if is_kit_game(root) {
                    kit_sprites_ui(ui, actions);
                }
                if self.truncated {
                    ui.label(RichText::new(format!("(only the first {MAX_ENTRIES} entries are shown)")).small().weak());
                }
                ui.label(
                    RichText::new("Click a source to edit it in the Editor (● unsaved changes there); click a tape or snapshot to load it.")
                        .small()
                        .weak(),
                );
            },
        );
        self.reveal = None;
    }

    fn node_ui(&mut self, ui: &mut egui::Ui, n: &Node, main_source: &Path, actions: &mut Vec<Action>) {
        let Some(size) = n.size else {
            let mut header = egui::CollapsingHeader::new(format!("📁 {}", n.name)).id_salt(("proj-dir", &n.path)).default_open(false);
            if self.reveal.as_deref().is_some_and(|r| r.starts_with(&n.path)) {
                header = header.open(Some(true));
            }
            header.show(ui, |ui| {
                    if n.children.is_empty() {
                        ui.label(RichText::new("(empty)").small().weak());
                    }
                    for c in &n.children {
                        self.node_ui(ui, c, main_source, actions);
                    }
                });
            return;
        };
        let k = kind(&n.name);
        let mark = self.marks.get(&n.path).copied();
        let dot = if mark == Some(true) { " ●" } else { "" };
        let mut text = RichText::new(format!("{} {}{dot}", icon(&n.name), n.name));
        if n.path == main_source {
            text = text.strong();
        }
        if mark.is_some() {
            // Open in the Editor.
            text = text.color(super::theme::ACCENT_TEXT);
        }
        if k == Kind::Other {
            text = text.weak();
        }
        let selected = self.selected.as_deref() == Some(n.path.as_path());
        let r = ui
            .horizontal(|ui| {
                let r = ui.selectable_label(selected, text);
                ui.label(RichText::new(size_text(size)).small().weak());
                r
            })
            .inner;
        let hover = match k {
            Kind::Text => "Open in the Editor",
            Kind::Machine => "Load into the machine",
            Kind::Model => "Preview the 3D model",
            Kind::Picture => "Open in the graphics studio (convert to Spectrum colours)",
            Kind::Asset => "Open in the graphics studio's Animation editor",
            Kind::Music => "Open in the music editor",
            Kind::Other => "Ferrite does not open this kind of file here",
        };
        let state = match mark {
            Some(true) => "\nOpen in the Editor, with unsaved changes",
            Some(false) => "\nOpen in the Editor",
            None => "",
        };
        let r = r.on_hover_text(format!("{hover}\n{}{state}", n.path.display()));
        if self.reveal.as_deref() == Some(n.path.as_path()) {
            r.scroll_to_me(Some(egui::Align::Center));
        }
        if r.clicked() {
            self.selected = Some(n.path.clone());
            open(k, &n.path, actions);
        }
        r.context_menu(|ui| {
            if k != Kind::Other && ui.button(hover).clicked() {
                self.selected = Some(n.path.clone());
                open(k, &n.path, actions);
                ui.close();
            }
            if k == Kind::Text && n.name.to_ascii_lowercase().ends_with(".toml") && super::model_preview::is_model(&n.path) && ui.button("Preview 3D model").clicked() {
                self.selected = Some(n.path.clone());
                actions.push(Action::ModelPreview(n.path.clone()));
                ui.close();
            }
            // U5.6: edit the model in the graphics studio's vector editor.
            if k == Kind::Text && super::gfx::vector_model::is_model_file(&n.path) && ui.button("Edit in the vector studio").clicked() {
                self.selected = Some(n.path.clone());
                actions.push(Action::StudioOpenFile(OpenTarget::Asset, n.path.clone()));
                ui.close();
            }
            if k == Kind::Picture {
                for (label, t) in [
                    ("Import sprites from it", OpenTarget::SpriteImport),
                    ("Cut it into tiles", OpenTarget::Tiles),
                    ("Use it as a font", OpenTarget::FontImage),
                    ("Cut it into animation frames", OpenTarget::AnimFrames),
                ] {
                    if ui.button(label).clicked() {
                        self.selected = Some(n.path.clone());
                        actions.push(Action::StudioOpenFile(t, n.path.clone()));
                        ui.close();
                    }
                }
            }
            if zxc::project::assets::supported(&n.name) && ui.button("Use in game…").clicked() {
                actions.push(Action::AssetSettings(n.path.clone()));
                ui.close();
            }
            if ui.button("Copy path").clicked() {
                ui.ctx().copy_text(n.path.display().to_string());
                ui.close();
            }
        });
    }
}

fn open(k: Kind, path: &Path, actions: &mut Vec<Action>) {
    match k {
        Kind::Text => actions.push(Action::AsmOpenAt { path: path.to_path_buf(), line: 1 }),
        Kind::Machine => actions.push(Action::OpenRecent(path.to_path_buf())),
        Kind::Model => actions.push(Action::ModelPreview(path.to_path_buf())),
        Kind::Picture => actions.push(Action::StudioOpenFile(OpenTarget::Converter, path.to_path_buf())),
        Kind::Asset => actions.push(Action::StudioOpenFile(OpenTarget::Asset, path.to_path_buf())),
        Kind::Music => actions.push(Action::EditMusicFile(path.to_owned())),
        Kind::Other => {}
    }
}

/// A game built on the Game Kit: its sprites come from the Kit's sprite
/// module (a copy in kit/, or the Kit folder itself).
fn is_kit_game(root: &Path) -> bool {
    root.join("kit/sprites.asm").is_file() || root.join("sprites.asm").is_file() && root.join("core.asm").is_file()
}

/// How a Kit game's sprites are made, on one screen, and the way to the
/// sprite editor.
fn kit_sprites_ui(ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if ui
            .button("👾 Edit sprites…")
            .on_hover_text("The graphics studio's sprite editor: draw a 16×16 sprite with its mask, then export it for the Kit")
            .clicked()
        {
            actions.push(Action::StudioSprites);
        }
        ui.label(RichText::new("in the graphics studio").small().weak());
    });
    egui::CollapsingHeader::new(RichText::new("How Kit sprites work").small()).id_salt("kit-sprites-help").show(ui, |ui| {
        ui.label(RichText::new(KIT_SPRITES).small());
    });
}

/// The Kit's sprite format in brief (games/kit/README.md, "Sprites").
const KIT_SPRITES: &str = "\
A Kit sprite is 16×16 pixels with a mask: where the mask is set the screen shows through, \
elsewhere the sprite's pixels replace it. Each frame is stored pre-shifted, 8 copies (one per \
pixel position in a byte) or 4 (moves in 2-pixel steps, half the memory), each 16 lines of \
3 mask/data byte pairs.

A sprite colours the 3×3 character cells it covers (its paper and ink, or the cell's own); \
cells marked as walls keep their colours.

To make one: draw it in the sprite editor (a black outline mask helps it read on any \
background), then Export it masked and pre-shifted, 8 copies: the label the export starts \
with is the frame table spr_set takes (HL). Include the exported file from main.asm. (With 4 \
copies, list each address in the table twice.) The demo games make gen/sprites.asm from art \
in their Rust source.";

#[cfg(test)]
mod tests {
    use super::*;

    /// Folders first, names sorted, hidden entries and links left out.
    #[test]
    fn scan_sorts_and_hides() {
        let d = std::env::temp_dir().join(format!("ferrite-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("gfx")).unwrap();
        std::fs::create_dir_all(d.join(".ferrite")).unwrap();
        std::fs::write(d.join("game.asm"), "nop\n").unwrap();
        std::fs::write(d.join("DESIGN.md"), "# x\n").unwrap();
        std::fs::write(d.join("gfx/font.asm"), "db 0\n").unwrap();
        std::fs::write(d.join(".hidden"), "").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc", d.join("link")).unwrap();
        let mut budget = MAX_ENTRIES;
        let nodes = scan(&d, 0, &mut budget);
        let names: Vec<&str> = nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["gfx", "DESIGN.md", "game.asm"]);
        assert_eq!(nodes[0].children.len(), 1);
        assert_eq!((kind("game.asm"), kind("x.TZX"), kind("a.png")), (Kind::Text, Kind::Machine, Kind::Picture));
        assert_eq!(kind("level.SLT"), Kind::Machine);
        for disk in ["custom.FDI", "working.udi"] {
            assert_eq!(icon(disk), icon("disk.trd"));
            let mut actions = Vec::new();
            open(kind(disk), Path::new(disk), &mut actions);
            assert!(matches!(&actions[..], [Action::OpenRecent(p)] if p == Path::new(disk)));
        }
        assert_eq!(icon("level.SLT"), icon("level.z80"));
        assert_eq!(kind("notes.xyz"), Kind::Other);
        // BASIC and C are sources too.
        assert_eq!((kind("main.bas"), kind("util.bi"), kind("logic.c"), kind("x.h")), (Kind::Text, Kind::Text, Kind::Text, Kind::Text));
        assert_eq!((icon("main.bas"), icon("logic.c")), ("📝", "📝"));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A Kit game's Files section leads to the sprite editor; a picture
    /// opens in the graphics studio.
    #[test]
    fn kit_games_link_to_the_sprite_editor() {
        let d = std::env::temp_dir().join(format!("ferrite-files-kit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("kit")).unwrap();
        std::fs::write(d.join("main.asm"), "nop\n").unwrap();
        std::fs::write(d.join("title.png"), "").unwrap();
        assert!(!is_kit_game(&d));
        std::fs::write(d.join("kit/sprites.asm"), "").unwrap();
        assert!(is_kit_game(&d));
        let ctx = egui::Context::default();
        let mut tree = FileTree::default();
        let mut actions = Vec::new();
        let mut frame = |events: Vec<egui::Event>, actions: &mut Vec<Action>| {
            let input = egui::RawInput { events, ..Default::default() };
            let mut out = ctx.run_ui(input, |root| {
                egui::CentralPanel::default().show(root, |ui| tree.ui(ui, &d, &d.join("main.asm"), actions));
            });
            out.textures_delta.clear();
            out.shapes
        };
        let _ = frame(Vec::new(), &mut actions);
        let shapes = frame(Vec::new(), &mut actions);
        let texts: Vec<String> = shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t.contains("Edit sprites")), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("How Kit sprites work")));
        assert_eq!(kind("title.png"), Kind::Picture);
        open(Kind::Picture, &d.join("title.png"), &mut actions);
        assert!(matches!(&actions[..], [Action::StudioOpenFile(OpenTarget::Converter, p)] if p.ends_with("title.png")));
        let _ = std::fs::remove_dir_all(&d);
    }
}
