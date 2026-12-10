//! Tools > Graphics studio: the zx-gfx crate with a UI for game
//! developers. An image converter (photos and art to Spectrum screens,
//! Timex hi-colour and ULAplus), a sprite editor, a tile cutter and a font
//! editor, all exporting assembler source or raw bytes.

mod converter;
mod export;
mod font;
mod sprites;
mod tiles;
mod workspace;

use std::path::PathBuf;

use egui::{Color32, RichText};
use zx_gfx::Image;

use super::Action;
use super::assembler::Assembler;
use crate::config::Config;

pub use export::ExportSource;

/// Which part of the studio a picked file is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenTarget {
    Converter,
    SpriteImport,
    Tiles,
    FontFile,
    FontImage,
    /// A sprite and animation file (.anim, .zxa): the Animation editor
    /// (U5.0, `ui/gfx`).
    Asset,
    /// A picture to cut into animation frames.
    AnimFrames,
    Aseprite,
    Tiled,
    /// A picture for the pixel editor's converter (U5.1).
    PixelConvert,
}

impl OpenTarget {
    pub fn title(self) -> &'static str {
        match self {
            OpenTarget::Aseprite => "Import Aseprite atlas JSON",
            OpenTarget::Tiled => "Import a Tiled JSON map",
            OpenTarget::Converter => "Open a picture to convert",
            OpenTarget::SpriteImport => "Open a picture to import sprites from",
            OpenTarget::Tiles => "Open a picture to cut into tiles",
            OpenTarget::FontFile => "Open a font (768 bytes)",
            OpenTarget::FontImage => "Open a picture of a font",
            OpenTarget::Asset => "Open a sprite and animation file",
            OpenTarget::AnimFrames => "Open a picture to cut into animation frames",
            OpenTarget::PixelConvert => "Open a picture to convert to a screen",
        }
    }

    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            OpenTarget::FontFile => &["ch8", "chr", "fnt", "bin", "fon"],
            OpenTarget::Asset => &zx_assets::EXTENSIONS,
            OpenTarget::Aseprite => &["json"],
            OpenTarget::Tiled => &["tmj", "json"],
            OpenTarget::AnimFrames | OpenTarget::PixelConvert => &["png", "gif", "jpg", "jpeg"],
            _ => &["png", "jpg", "jpeg", "gif", "scr"],
        }
    }
}

use crate::config::TabId as Tab;

pub struct GraphicsStudio {
    pub open: bool,
    tab: Tab,
    compact_preview: bool,
    /// The graphics editors' common frame (U5.0) and its Animation editor.
    pub gfx: super::gfx::Host,
    converter: converter::Converter,
    sprites: sprites::SpriteEditor,
    tiles: tiles::TileCutter,
    font: font::FontEditor,
    export: export::ExportDialog,
    waker: Option<super::Waker>,
}

impl Default for GraphicsStudio {
    fn default() -> Self {
        GraphicsStudio {
            open: false,
            tab: Tab::ImageConverter,
            compact_preview: false,
            gfx: super::gfx::Host::default(),
            converter: converter::Converter::default(),
            sprites: sprites::SpriteEditor::default(),
            tiles: tiles::TileCutter::default(),
            font: font::FontEditor::default(),
            export: export::ExportDialog::default(),
            waker: None,
        }
    }
}

/// What a tab asks the studio to do.
pub(crate) enum Request {
    Open(OpenTarget),
    Export(ExportSource),
    /// A new sprite for the sprite editor (from a tile, an import...).
    NewSprite(String, zx_gfx::Sprite),
    /// The converter's result as the tile cutter's or sprite import's source.
    ScreenToTiles(zx_gfx::Screen),
    ScreenToSprites(zx_gfx::Screen),
}

impl GraphicsStudio {
    /// Detach the project after the caller resolves its colour plan. The
    /// graphics document and its undo history can still be edited and saved.
    pub fn project_closed(&mut self) {
        self.gfx.session.detach_project();
        self.gfx.clash.set_project(None);
        self.gfx.motion.set_project(None);
    }

    pub(in crate::ui) fn help_task(&self) -> super::help::tasks::Task {
        use super::help::tasks::*;
        if self.tab == Tab::AssetEditor {
            if self.gfx.clash.open { return CLASH; }
            if self.gfx.motion.open { return ANIM; }
            match self.gfx.session.selected_item().map(|item| item.kind()) {
                Some(zx_assets::Kind::Map) => return ROOMS,
                Some(zx_assets::Kind::Font) => return FONT,
                Some(zx_assets::Kind::Tiles) => return TILES,
                Some(zx_assets::Kind::Image | zx_assets::Kind::Screen) => return CLASH,
                _ => {}
            }
        }
        super::help::tasks::for_tab(self.tab)
    }

    pub(super) fn ai_overview(&self, tab: Tab) -> serde_json::Value {
        let name = match tab {
            Tab::ImageConverter => "Converter", Tab::Sprites => "Sprites", Tab::Tiles => "Tiles", Tab::Font => "Font",
            Tab::AssetEditor if self.gfx.clash.open => "Clash studio",
            Tab::AssetEditor if self.gfx.motion.open => "Animation studio",
            Tab::AssetEditor => "Asset editor",
            _ => unreachable!("not a graphics editor"),
        };
        let mut view = serde_json::json!({"view": name});
        if tab == Tab::AssetEditor {
            let s = &self.gfx.session;
            view["asset"] = serde_json::json!(s.path.as_deref().and_then(|p| p.file_name()).and_then(|n| n.to_str()));
            view["item"] = serde_json::json!(s.selected);
            view["layer"] = serde_json::json!(s.layer);
            view["target"] = serde_json::json!(s.target.name());
        }
        view
    }

    pub fn set_waker(&mut self, w: super::Waker) {
        self.waker = Some(w);
    }

    pub fn selected_view(&self) -> Tab { self.tab }

    pub(super) fn select_editor(&mut self, tab: Tab) {
        if Tab::GRAPHICS_VIEWS.contains(&tab) { self.tab = tab; }
    }

    /// Show the sprite editor (the project's "Edit sprites").
    pub fn show_sprites(&mut self) {
        self.tab = Tab::Sprites;
    }

    /// Open the export dialog for the current sprite (visual tests).
    pub fn show_sprite_export(&mut self) {
        self.tab = Tab::Sprites;
        self.export.show(ExportSource::Sprites(vec![self.sprites.current_sprite()]));
    }

    /// Show the Animation editor (U5.0; the K3 window's menu item).
    pub fn show_animation(&mut self) {
        self.tab = Tab::AssetEditor;
    }

    /// Open a sprite and animation file in the Animation editor.
    pub fn open_asset(&mut self, path: &std::path::Path) {
        self.show_animation();
        self.gfx.open(path);
    }

    /// Grab from the emulator wants the machine's memory published.
    pub fn wants_memory(&self) -> bool {
        self.open && self.tab == Tab::AssetEditor && self.gfx.wants_memory()
    }

    /// The user picked a file for `target`.
    pub fn file_opened(&mut self, target: OpenTarget, path: PathBuf, bytes: Vec<u8>, cfg: &mut Config) {
        cfg.studio.last_dir = path.parent().map(|p| p.to_path_buf());
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let result = match target {
            OpenTarget::Aseprite | OpenTarget::Tiled => {
                self.gfx.import_external(target, &path, &bytes);
                self.tab = Tab::AssetEditor;
                Ok(())
            }
            OpenTarget::Asset => {
                self.open_asset(&path);
                Ok(())
            }
            OpenTarget::FontFile => {
                self.tab = Tab::Font;
                self.font.load_bytes(&name, &bytes)
            }
            _ => crate::imageio::decode(&bytes).map(|img| match target {
                OpenTarget::Converter => {
                    self.converter.set_source(name.clone(), img, self.waker.clone());
                    self.tab = Tab::ImageConverter;
                }
                OpenTarget::SpriteImport => {
                    self.sprites.set_import_image(name.clone(), img);
                    self.tab = Tab::Sprites;
                }
                OpenTarget::Tiles => {
                    self.tiles.set_image(name.clone(), img);
                    self.tab = Tab::Tiles;
                }
                OpenTarget::FontImage => {
                    self.font.import_image(&img);
                    self.tab = Tab::Font;
                }
                OpenTarget::AnimFrames => {
                    self.gfx.import_png(&name, img);
                    self.tab = Tab::AssetEditor;
                }
                OpenTarget::PixelConvert => {
                    self.gfx.convert_picture(&name, img);
                    self.tab = Tab::AssetEditor;
                }
                OpenTarget::FontFile | OpenTarget::Asset | OpenTarget::Aseprite | OpenTarget::Tiled => {}
            }),
        };
        if let Err(e) = result {
            self.converter.status = format!("{name}: {e}");
        }
    }

    /// Every frame, shown or not: conversions finish on a worker thread.
    pub fn update(&mut self, ctx: &egui::Context) {
        self.converter.poll(ctx);
        self.gfx.update(ctx);
    }

    pub fn export_open(&mut self) -> &mut bool {
        &mut self.export.open
    }

    pub fn import_open(&mut self) -> &mut bool {
        &mut self.sprites.import_open
    }

    pub fn export_title(&self) -> String {
        self.export.title()
    }

    pub fn export_ui(&mut self, ui: &mut egui::Ui, assembler: &mut Assembler, actions: &mut Vec<Action>) {
        self.export.ui(ui, assembler, actions);
    }

    pub fn import_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let mut requests = Vec::new();
        self.sprites.import_tab(ui, &mut requests);
        self.requests(requests, actions);
    }

    /// The graphics studio tab, with the project and the machine (the
    /// Animation editor's files, grab and live reload).
    pub fn ui_with(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, env: &super::gfx::Env<'_>) {
        ui.horizontal_wrapped(|ui| {
            for (t, label) in [
                (Tab::ImageConverter, "🖼 Image converter"),
                (Tab::Sprites, "👾 Sprites"),
                (Tab::AssetEditor, "🎨 Editor"),
                (Tab::Tiles, "🗺 Tiles"),
                (Tab::Font, "🔤 Font"),
            ] {
                ui.selectable_value(&mut self.tab, t, RichText::new(label).strong()).on_hover_text(super::help::tasks::for_tab(t).tip);
            }
        });
        ui.separator();
        self.view_ui(self.tab, ui, actions, env);
    }

    pub(in crate::ui) fn view_ui(&mut self, view: Tab, ui: &mut egui::Ui, actions: &mut Vec<Action>, env: &super::gfx::Env<'_>) {
        let mut requests = Vec::new();
        match view {
            Tab::ImageConverter => self.converter.ui(ui, actions, &mut requests),
            Tab::Sprites => self.sprites.ui(ui, &mut requests),
            Tab::Tiles => self.tiles.ui(ui, &mut requests),
            Tab::Font => self.font.ui(ui, &mut requests),
            Tab::AssetEditor => {
                self.gfx.ui(ui, env);
                if let Some(target) = self.gfx.import_request.take() {
                    requests.push(Request::Open(target));
                }
                if self.gfx.take_png_request() {
                    requests.push(Request::Open(OpenTarget::AnimFrames));
                }
                if self.gfx.take_picture_request() {
                    requests.push(Request::Open(OpenTarget::PixelConvert));
                }
                if let Some(src) = self.gfx.take_export_request() {
                    requests.push(Request::Export(src));
                }
                // The map editor's Play from here: its build, run.
                if let Some((name, data, model)) = self.gfx.take_play() {
                    actions.push(Action::RunTape { name, data, model: Some(model) });
                }
            }
            _ => unreachable!("not a graphics editor: {view:?}"),
        }
        actions.extend(self.gfx.clash.take_actions());
        self.requests(requests, actions);
    }

    fn select(&mut self, tab: Tab, actions: &mut Vec<Action>) {
        self.tab = tab;
        if !self.open { actions.push(Action::ShowTab(tab)); }
    }

    fn requests(&mut self, requests: Vec<Request>, actions: &mut Vec<Action>) {
        for r in requests {
            match r {
                Request::Open(t) => actions.push(Action::StudioOpen(t)),
                Request::Export(src) => self.export.show(src),
                Request::NewSprite(name, s) => {
                    self.sprites.add(name, s);
                    self.select(Tab::Sprites, actions);
                }
                Request::ScreenToTiles(s) => {
                    self.tiles.set_screen(s);
                    self.select(Tab::Tiles, actions);
                }
                Request::ScreenToSprites(s) => {
                    self.sprites.set_import_screen(s);
                    self.select(Tab::Sprites, actions);
                }
            }
        }
    }
}

// ---- shared helpers ----

/// The 16 Spectrum colours (bright = index + 8) as egui colours.
pub(crate) fn zx_colour(i: u8) -> Color32 {
    let [r, g, b] = zx_gfx::palette::PALETTE[(i & 15) as usize];
    Color32::from_rgb(r, g, b)
}

pub(crate) const COLOUR_NAMES: [&str; 8] = ["Black", "Blue", "Red", "Magenta", "Green", "Cyan", "Yellow", "White"];

/// A row of the 8 colours to pick from (`bright` shows the bright set).
pub(crate) fn colour_picker(ui: &mut egui::Ui, value: &mut u8, bright: bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for c in 0..8u8 {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
            ui.painter().rect_filled(rect, 2.0, zx_colour(c + if bright { 8 } else { 0 }));
            if *value == c {
                ui.painter().rect_stroke(
                    rect,
                    2.0,
                    egui::Stroke::new(2.0, ui.visuals().strong_text_color()),
                    egui::StrokeKind::Outside,
                );
            }
            if resp.on_hover_text(COLOUR_NAMES[c as usize]).clicked() {
                *value = c;
                changed = true;
            }
        }
    });
    changed
}

/// A texture that is rebuilt only when its picture changes.
#[derive(Default)]
pub(crate) struct CachedTexture {
    tex: Option<egui::TextureHandle>,
    key: u64,
}

impl CachedTexture {
    pub fn get(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        key: u64,
        make: impl FnOnce() -> Image,
    ) -> &egui::TextureHandle {
        if self.tex.is_none() || self.key != key {
            let img = make();
            let ci = crate::imageio::to_egui(&img);
            match &mut self.tex {
                Some(t) => t.set(ci, egui::TextureOptions::NEAREST),
                None => self.tex = Some(ctx.load_texture(name, ci, egui::TextureOptions::NEAREST)),
            }
            self.key = key;
        }
        self.tex.as_ref().expect("texture")
    }
}

pub(crate) fn hash_of(v: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// Show an image at `scale` (nearest neighbour); returns its response
/// (with click/drag sensing) and the screen rectangle.
pub(crate) fn show_image(
    ui: &mut egui::Ui,
    tex: &egui::TextureHandle,
    scale: f32,
    sense: egui::Sense,
) -> egui::Response {
    let size = tex.size_vec2() * scale;
    ui.add(egui::Image::new((tex.id(), size)).sense(sense))
}
