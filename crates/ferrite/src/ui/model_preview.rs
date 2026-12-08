//! The 3D model preview: a wireframe model (the Game Kit's text format,
//! `*.toml`, or Wavefront `.obj`) built by `zx_gfx::model::make_model`
//! and drawn by `zx_gfx::wire`, the reference renderer that equals the
//! Kit's `wire.asm` pixel for pixel: what the Spectrum would show, with
//! the model's limits, convexity warnings and cost. It turns on its own
//! (or by the sliders) and reloads the file when it changes. Opened from
//! the Files tree (an `.obj`, or "Preview 3D model" on a model's `.toml`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use egui::{Color32, RichText};
use zx_gfx::model::{make_model, parse_model, parse_obj, ModelReport, Object};
use zx_gfx::wire::{self, Drawn, Inst, Wire};

/// The picture: a whole Spectrum screen, the Kit's default view.
const VIEW: [u8; 4] = [0, 0, 255, 191];
/// Ink and paper of the picture.
const INK: Color32 = Color32::from_rgb(0, 215, 215);
const PAPER: Color32 = Color32::from_rgb(0, 0, 0);
const RELOAD: Duration = Duration::from_secs(1);

/// Whether a file looks like a model the preview takes: `.obj`, or a
/// `.toml` with a `vertices` key (Kit model files; manifests have none).
pub fn is_model(path: &Path) -> bool {
    match path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("obj") => true,
        Some("toml") => std::fs::read_to_string(path).is_ok_and(|t| t.lines().any(|l| l.trim_start().starts_with("vertices"))),
        _ => false,
    }
}

/// A model file built for the Kit: the object and make_model's report.
pub fn load(path: &Path) -> Result<(Object, ModelReport), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("model").to_string();
    let obj = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("obj"));
    let mut src = if obj { parse_obj(&text, &stem, 100.0) } else { parse_model(&text) }?;
    if src.name.is_empty() {
        src.name = stem;
    }
    make_model(&src)
}

/// The object turned (yaw, pitch, roll: 256ths of a turn) `dist` world
/// units in front of the camera, as wire.asm draws it: the screen
/// (6,144 bytes in the Spectrum's layout) and the counts.
pub fn render(obj: &Object, angles: [u8; 3], dist: i16) -> (Vec<u8>, Drawn) {
    let mut w = Wire::new(VIEW);
    w.camera(&Inst::at([0, 0, 0]));
    let mut inst = Inst::at([0, 0, dist]);
    inst.axes = wire::matrix(angles[0], angles[1], angles[2]);
    let mut buf = vec![0u8; 6144];
    let d = w.draw(obj, &inst, &mut buf);
    (buf, d)
}

/// The screen bytes as a 256 x 192 picture.
fn picture(buf: &[u8]) -> egui::ColorImage {
    let mut px = vec![PAPER; 256 * 192];
    for y in 0..192usize {
        let row = ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2);
        for xb in 0..32usize {
            let b = buf[row + xb];
            for bit in 0..8 {
                if b & (0x80 >> bit) != 0 {
                    px[y * 256 + xb * 8 + bit] = INK;
                }
            }
        }
    }
    egui::ColorImage::new([256, 192], px)
}

/// The preview window's state.
pub struct ModelPreview {
    pub open: bool,
    path: Option<PathBuf>,
    model: Option<Result<(Object, ModelReport), String>>,
    stamp: Option<SystemTime>,
    checked: Instant,
    angles: [u8; 3],
    dist: i16,
    spin: bool,
    last_spin: Instant,
    tex: Option<egui::TextureHandle>,
    key: Option<([u8; 3], i16, u64)>,
    drawn: Option<Drawn>,
    loads: u64,
}

impl Default for ModelPreview {
    fn default() -> Self {
        ModelPreview {
            open: false,
            path: None,
            model: None,
            stamp: None,
            checked: Instant::now(),
            angles: [32, 16, 0],
            dist: 1200,
            spin: true,
            last_spin: Instant::now(),
            tex: None,
            key: None,
            drawn: None,
            loads: 0,
        }
    }
}

impl ModelPreview {
    /// Show the model at `path` (the window opens).
    pub fn open(&mut self, path: &Path) {
        self.path = Some(path.to_path_buf());
        self.open = true;
        self.reload();
        if let Some(Ok((o, _))) = &self.model {
            // Far enough to see it whole: the 90-degree view's half-height
            // is 3/4 of the distance.
            self.dist = (o.world_radius() as i32 * 2 + 300).clamp(300, 16000) as i16;
        }
    }

    fn reload(&mut self) {
        let Some(p) = &self.path else { return };
        self.stamp = std::fs::metadata(p).and_then(|m| m.modified()).ok();
        self.model = Some(load(p));
        self.loads += 1;
        self.key = None;
    }

    /// The window, when open (call every frame).
    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        if self.checked.elapsed() >= RELOAD {
            self.checked = Instant::now();
            let stamp = self.path.as_ref().and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
            if stamp != self.stamp {
                self.reload();
            }
        }
        if self.spin {
            // About 25 turns of a 256th a second.
            let n = (self.last_spin.elapsed().as_millis() / 40) as u8;
            if n > 0 {
                self.angles[0] = self.angles[0].wrapping_add(n);
                self.last_spin = Instant::now();
            }
            ctx.request_repaint_after(Duration::from_millis(40));
        }
        let mut open = self.open;
        let title = match &self.path {
            Some(p) => format!("3D model: {}", p.file_name().and_then(|f| f.to_str()).unwrap_or("")),
            None => "3D model".into(),
        };
        egui::Window::new(title).id(egui::Id::unique("ferrite-model-preview")).open(&mut open).resizable(false).show(ctx, |ui| self.ui(ui));
        self.open = open;
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        let model = match &self.model {
            Some(Ok(m)) => m,
            Some(Err(e)) => {
                ui.label(RichText::new(e).color(ui.visuals().error_fg_color));
                if ui.button("Reload").clicked() {
                    self.reload();
                }
                return;
            }
            None => {
                ui.label("No model.");
                return;
            }
        };
        let (obj, rep) = (&model.0, &model.1);
        let key = (self.angles, self.dist, self.loads);
        if self.key != Some(key) || self.tex.is_none() {
            let (buf, d) = render(obj, self.angles, self.dist);
            let img = picture(&buf);
            match &mut self.tex {
                Some(t) => t.set(img, egui::TextureOptions::NEAREST),
                None => self.tex = Some(ui.ctx().load_texture("ferrite-model-preview", img, egui::TextureOptions::NEAREST)),
            }
            self.drawn = Some(d);
            self.key = Some(key);
        }
        if let Some(t) = &self.tex {
            ui.add(egui::Image::new((t.id(), t.size_vec2() * 2.0)));
        }
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.spin, "Turn");
            ui.add(egui::Slider::new(&mut self.angles[0], 0..=255).text("yaw"));
        });
        ui.horizontal(|ui| {
            ui.add(egui::Slider::new(&mut self.angles[1], 0..=255).text("pitch"));
            ui.add(egui::Slider::new(&mut self.angles[2], 0..=255).text("roll"));
        });
        ui.add(egui::Slider::new(&mut self.dist, 128..=16000).logarithmic(true).text("distance (world units)"));
        ui.separator();
        ui.label(format!(
            "{} vertices, {} faces, {} edges; shift {} (a model unit = {} world units), radius {} ({} world units)",
            obj.verts.len(),
            obj.faces.len(),
            obj.edges.len(),
            obj.shift,
            1u32 << obj.shift,
            obj.radius,
            obj.world_radius()
        ));
        if let Some(d) = &self.drawn {
            ui.label(if !d.drawn {
                "Not drawn here (behind, outside the view or out of range).".to_string()
            } else if d.dot {
                "Drawn as a dot (far away).".to_string()
            } else {
                format!(
                    "This view: {} faces seen, {} edges, {} vertices, {} near-plane cuts, {} pixels",
                    d.faces, d.edges, d.verts, d.near_cuts, d.pixels
                )
            });
        }
        ui.label(format!("About {} T-states to draw near (lines not counted).", rep.cost_estimate));
        if !rep.convex {
            ui.label(RichText::new("Not convex: hidden lines are not exact (a vertex lies beyond a face's plane).").color(ui.visuals().warn_fg_color));
        }
        for w in &rep.warnings {
            ui.label(RichText::new(w).color(ui.visuals().warn_fg_color));
        }
        ui.label(RichText::new("Drawn by zx_gfx::wire, equal to the Kit's wire.asm on the Spectrum.").small().weak());
        if ui.button("Reload").clicked() {
            self.reload();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A model file is found, built and drawn: pixels on the screen, the
    /// front faces seen; a manifest is not a model.
    #[test]
    fn models_load_and_draw() {
        let d = std::env::temp_dir().join(format!("ferrite-model-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let m = d.join("cube.toml");
        std::fs::write(&m, "name = \"cube\"\nshift = 2\nhull = true\nvertices = [[-30,-30,-30],[30,-30,-30],[30,30,-30],[-30,30,-30],[-30,-30,30],[30,-30,30],[30,30,30],[-30,30,30]]\n").unwrap();
        let g = d.join("ferrite-game.toml");
        std::fs::write(&g, "name = \"x\"\nsource = \"main.asm\"\n").unwrap();
        assert!(is_model(&m) && !is_model(&g));
        let (obj, rep) = load(&m).unwrap();
        assert!(rep.convex);
        assert_eq!((obj.verts.len(), obj.faces.len(), obj.edges.len()), (8, 6, 12));
        let (buf, drawn) = render(&obj, [20, 10, 0], 600);
        assert!(drawn.drawn && !drawn.dot && (1..=3).contains(&drawn.faces), "{drawn:?}");
        let set = buf.iter().map(|b| b.count_ones()).sum::<u32>();
        assert!(set > 0 && set <= drawn.pixels, "{set} pixels set, {} drawn", drawn.pixels);
        assert_eq!(picture(&buf).pixels.iter().filter(|p| **p == INK).count() as u32, set);
        let _ = std::fs::remove_dir_all(&d);
    }
}
