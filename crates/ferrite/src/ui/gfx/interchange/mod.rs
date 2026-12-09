//! Preview an external asset before admitting it to the native undo stack.
mod aseprite;
#[cfg(test)]
mod tests;
mod tiled;

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use zx_assets::{
    Op,
    model::{Document, Item},
};
use zx_gfx::Image;

use super::{Session, rooms};
use crate::ui::{studio::OpenTarget, theme::Status};

struct Names {
    used: HashSet<String>,
}
impl Names {
    fn new(doc: &Document) -> Self {
        Self { used: doc.items.iter().map(|i| i.name().to_owned()).collect() }
    }
    fn take(&mut self, raw: &str) -> String {
        let mut stem: String = raw.chars().take(54).map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        if stem.is_empty() || stem.starts_with(|c: char| c.is_ascii_digit()) {
            stem.insert(0, '_');
        }
        let mut name = stem.clone();
        let mut i = 2;
        while !self.used.insert(name.clone()) {
            name = format!("{stem}_{i}");
            i += 1;
        }
        name
    }
}

fn related(parent: &Path, file: &str) -> Result<PathBuf, String> {
    let file = Path::new(file);
    if file.is_absolute() || file.as_os_str().is_empty() || file.to_string_lossy().contains("://") {
        return Err(format!("Expected a local relative asset reference in {}", parent.display()));
    }
    Ok(parent.parent().unwrap_or(Path::new(".")).join(file))
}
fn read_json<T: serde::de::DeserializeOwned>(p: &Path) -> Result<T, String> {
    let f = std::fs::File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
    serde_json::from_reader(std::io::BufReader::new(f)).map_err(|e| format!("{}: {e}", p.display()))
}
fn read_image(p: &Path) -> Result<Image, String> {
    let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    Image::decode_png(&b).map_err(|e| format!("{}: {e}", p.display()))
}

struct Imported {
    items: Vec<Item>,
    selection: String,
    summary: String,
}
impl Imported {
    fn preview(&self, idx: usize) -> Option<Image> {
        let item = self.items.get(idx)?;
        match item {
            Item::Image(img) => {
                let mut pic = Image::new(img.width(), img.height());
                for y in 0..img.height() {
                    for x in 0..img.width() {
                        let c = match img.colour_at(x, y, 7, 0) {
                            Some(i) => {
                                let [r, g, b] = zx_gfx::palette::PALETTE[i as usize];
                                [r, g, b, 255]
                            }
                            None => {
                                if (x / 2 + y / 2) % 2 == 0 {
                                    [78, 78, 86, 255]
                                } else {
                                    [99, 99, 106, 255]
                                }
                            }
                        };
                        pic.set(x, y, c);
                    }
                }
                Some(pic)
            }
            Item::Tiles(tiles) => {
                let map = zx_assets::map::MapItem::from_item(self.items.get(1)?)?.ok()?;
                Some(rooms::room_picture(&map, Some(tiles), 0))
            }
            _ => None,
        }
    }
}

struct AtlasSource {
    atlas: aseprite::Atlas,
    picture: Image,
    outline: bool,
    pivot: Option<String>,
}
pub struct Preview {
    file: PathBuf,
    dest: Option<PathBuf>,
    version: u64,
    atlas: Option<AtlasSource>,
    content: Result<Imported, String>,
    frame: usize,
    texture: Option<egui::TextureHandle>,
}

impl Preview {
    pub fn load(target: OpenTarget, path: &Path, bytes: &[u8], s: &Session) -> Result<Self, String> {
        let stem = path.file_stem().and_then(|v| v.to_str()).unwrap_or("asset");
        let mut atlas = None;
        let content = match target {
            OpenTarget::Aseprite => {
                let a: aseprite::Atlas = serde_json::from_slice(bytes).map_err(|e| format!("Aseprite JSON: {e}"))?;
                let png = read_image(&related(path, a.image())?)?;
                let pivots = a.pivots();
                let pivot = (pivots.len() == 1).then(|| pivots[0].to_owned());
                let data = a.convert(&s.doc, stem, &png, pivot.as_deref(), false);
                atlas = Some(AtlasSource { atlas: a, picture: png, outline: false, pivot });
                data
            }
            OpenTarget::Tiled => tiled::read(path, bytes, &s.doc, stem),
            _ => return Err("Expected an Aseprite or Tiled file".into()),
        };
        Ok(Self {
            file: path.into(),
            dest: s.path.clone(),
            version: s.version,
            atlas,
            content,
            frame: 0,
            texture: None,
        })
    }

    fn apply(&mut self, s: &mut Session) -> Result<(), String> {
        if self.version != s.version || self.dest != s.path {
            return Err(
                "The destination changed. Open the import again to preview it against the current document.".into()
            );
        }
        let data = self.content.as_ref().map_err(|e| e.clone())?;
        let label = format!("Import {}", self.file.file_name().unwrap_or_default().to_string_lossy());
        let ops = Op::Batch(data.items.iter().cloned().map(|item| Op::Put { item, at: None }).collect());
        let mut checked = s.doc.clone();
        checked.apply(&ops)?;
        checked.check()?;
        if self.dest.is_none() {
            // Create a fresh editable companion; an existing file must be
            // explicitly opened before appending to it.
            let path = self.file.with_extension("zxa");
            let mut f = std::fs::File::create_new(&path)
                .map_err(|e| format!("{}: {e}. Open an existing graphics file to import into it.", path.display()))?;
            if let Err(e) = f.write_all(s.doc.to_text().as_bytes()) {
                drop(f);
                let _ = std::fs::remove_file(&path);
                return Err(format!("{}: {e}", path.display()));
            }
            s.open(&path)?;
        }
        if !s.apply(&label, ops) {
            return Err(s.status.as_ref().map(|v| v.1.clone()).unwrap_or_else(|| "Could not import".into()));
        }
        s.select(&data.selection);
        s.note(Status::Ok, format!("{label} · {}", data.selection));
        Ok(())
    }

    /// Returns true while the preview stays open.
    pub fn ui(&mut self, ui: &mut egui::Ui, s: &mut Session) -> bool {
        ui.heading(if self.atlas.is_some() { "Import Aseprite animation" } else { "Import Tiled room" });
        ui.label(self.file.display().to_string());
        if let Some(source) = &mut self.atlas {
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                ui.label("Hotspot");
                egui::ComboBox::from_id_salt("aseprite-pivot")
                    .selected_text(source.pivot.as_deref().unwrap_or("Centre"))
                    .show_ui(ui, |ui| {
                        changed |= ui.selectable_value(&mut source.pivot, None, "Centre").changed();
                        for p in source.atlas.pivots() {
                            changed |= ui.selectable_value(&mut source.pivot, Some(p.to_owned()), p).changed();
                        }
                    });
                changed |= ui.checkbox(&mut source.outline, "Generate outline mask").changed();
            });
            ui.label("Black becomes paper and other opaque colours become ink. PNG alpha supplies the mask. An outline rebuilds the mask from the ink.");
            if changed {
                let base = self.file.file_stem().and_then(|v| v.to_str()).unwrap_or("asset");
                self.content =
                    source.atlas.convert(&s.doc, base, &source.picture, source.pivot.as_deref(), source.outline);
                self.texture = None;
            }
        }
        match &self.content {
            Ok(data) => {
                ui.label(&data.summary);
                let count = data.items.iter().filter(|i| matches!(i, Item::Image(_))).count();
                if count > 1 {
                    let mut number = self.frame + 1;
                    if ui.add(egui::Slider::new(&mut number, 1..=count).text("Frame")).changed() {
                        self.frame = number - 1;
                        self.texture = None;
                    }
                }
                if self.texture.is_none()
                    && let Some(pic) = data.preview(self.frame)
                {
                    self.texture = Some(ui.ctx().load_texture(
                        "gfx-import-preview",
                        crate::imageio::to_egui(&pic),
                        egui::TextureOptions::NEAREST,
                    ));
                }
                if let Some(tex) = &self.texture {
                    let size = tex.size_vec2();
                    let zoom = (ui.available_width() / size.x).min(200.0 / size.y).clamp(0.1, 8.0);
                    ui.image((tex.id(), size * zoom));
                }
            }
            Err(e) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        }
        let mut keep = true;
        let target = self.dest.clone().unwrap_or_else(|| self.file.with_extension("zxa"));
        ui.label(format!("Destination · {}", target.display()));
        ui.horizontal(|ui| {
            if ui.add_enabled(self.content.is_ok(), egui::Button::new("Import into editor")).clicked() {
                match self.apply(s) {
                    Ok(()) => keep = false,
                    Err(e) => s.note(Status::Error, e),
                }
            }
            if ui.button("Cancel import").clicked() {
                keep = false;
            }
        });
        keep
    }
}
