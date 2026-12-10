//! Image converter: any picture to a Spectrum screen (standard, Timex
//! hi-colour, ULAplus) with a live preview. Resampling and quantising run
//! on a worker thread (latest request wins), so sliders stay smooth.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use egui::RichText;
use zx_gfx::colour::ColourSpace;
use zx_gfx::{
    Adjust, Attributes, BrightMode, Conversion, ConvertOptions, Dither, ErrorReport, Filter, Fit, HiColourScreen,
    Image, InkRule, Prepared, Screen, UlaPlusScreen, preview,
};

use super::{CachedTexture, ExportSource, OpenTarget, Request, colour_picker, hash_of};
use crate::emu::ScreenPut;
use crate::ui::{Action, Waker};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Mode {
    Standard,
    HiColour,
    UlaPlus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FitKind {
    Contain,
    Cover,
    Stretch,
    Original,
    Crop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum View {
    Result,
    Source,
    Compare,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Overlay {
    None,
    Grid,
    Clash,
    Error,
}

#[allow(clippy::large_enum_variant)] // one at a time
enum Out {
    Standard(Conversion<Screen>),
    HiColour(Conversion<HiColourScreen>),
    UlaPlus(Conversion<UlaPlusScreen>),
}

impl Out {
    fn render(&self) -> Image {
        match self {
            Out::Standard(c) => c.result.render(false),
            Out::HiColour(c) => c.result.render(false),
            Out::UlaPlus(c) => c.result.render(),
        }
    }

    fn error(&self) -> &ErrorReport {
        match self {
            Out::Standard(c) => &c.error,
            Out::HiColour(c) => &c.error,
            Out::UlaPlus(c) => &c.error,
        }
    }

    fn total_ms(&self) -> f32 {
        let t = match self {
            Out::Standard(c) => &c.timings,
            Out::HiColour(c) => &c.timings,
            Out::UlaPlus(c) => &c.timings,
        };
        t.total().as_secs_f32() * 1000.0
    }

    fn cell_h(&self) -> usize {
        if matches!(self, Out::HiColour(_)) { 1 } else { 8 }
    }

    /// The file: .scr (6912), hi-colour (12288) or ULAplus (6976).
    fn bytes(&self) -> Vec<u8> {
        match self {
            Out::Standard(c) => c.result.to_scr(),
            Out::HiColour(c) => c.result.to_bytes(),
            Out::UlaPlus(c) => c.result.to_bytes(),
        }
    }

    fn put(&self) -> ScreenPut {
        match self {
            Out::Standard(_) => ScreenPut::Standard(self.bytes()),
            Out::HiColour(_) => ScreenPut::HiColour(self.bytes()),
            Out::UlaPlus(_) => ScreenPut::UlaPlus(self.bytes()),
        }
    }

    fn screen(&self) -> Option<&Screen> {
        match self {
            Out::Standard(c) => Some(&c.result),
            Out::UlaPlus(c) => Some(&c.result.screen),
            Out::HiColour(_) => None,
        }
    }
}

/// Cells to highlight and their colour.
type Highlight<'a> = Option<(&'a [bool], [u8; 4])>;

struct Job {
    seq: u64,
    image: Arc<Image>,
    opts: ConvertOptions,
    mode: Mode,
}

struct Done {
    seq: u64,
    out: Out,
    /// The source as resampled onto the screen (sRGB), and its clash cells.
    fitted: Arc<Image>,
    clash: Arc<Vec<bool>>,
}

struct Worker {
    tx: Sender<Job>,
    rx: Receiver<Done>,
}

fn srgb(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let e = if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (e * 255.0 + 0.5) as u8
}

fn spawn_worker(waker: Option<Waker>) -> Worker {
    let (tx, jobs) = mpsc::channel::<Job>();
    let (done, rx) = mpsc::channel();
    let r = std::thread::Builder::new().name("gfx-convert".into()).spawn(move || {
        type Key = (usize, Fit, Filter, [u8; 3]);
        type Cached = (Key, Prepared, Arc<Image>, Arc<Vec<bool>>);
        let mut cache: Option<Cached> = None;
        while let Ok(mut job) = jobs.recv() {
            while let Ok(j) = jobs.try_recv() {
                job = j;
            }
            let key = (Arc::as_ptr(&job.image) as usize, job.opts.fit, job.opts.filter, job.opts.background);
            if cache.as_ref().is_none_or(|c| c.0 != key) {
                let p = Prepared::screen(&job.image, &job.opts);
                let mut fitted = Image {
                    width: p.width(),
                    height: p.height(),
                    data: Vec::with_capacity(p.width() * p.height() * 4),
                };
                for px in p.linear() {
                    fitted.data.extend_from_slice(&[srgb(px[0]), srgb(px[1]), srgb(px[2]), 255]);
                }
                let clash = preview::clash_cells(&fitted);
                cache = Some((key, p, Arc::new(fitted), Arc::new(clash)));
            }
            let Some((_, p, fitted, clash)) = &cache else { continue };
            let out = match job.mode {
                Mode::Standard => Out::Standard(p.to_screen(&job.opts)),
                Mode::HiColour => Out::HiColour(p.to_hicolour(&job.opts)),
                Mode::UlaPlus => Out::UlaPlus(p.to_ulaplus(&job.opts)),
            };
            if done.send(Done { seq: job.seq, out, fitted: fitted.clone(), clash: clash.clone() }).is_err() {
                return;
            }
            if let Some(w) = &waker {
                w();
            }
        }
    });
    if let Err(e) = r {
        log::error!("cannot start the conversion thread: {e}");
    }
    Worker { tx, rx }
}

pub struct Converter {
    pub status: String,
    name: String,
    image: Option<Arc<Image>>,
    opts: ConvertOptions,
    mode: Mode,
    fit: FitKind,
    zoom: f32,
    cx: f32,
    cy: f32,
    worker: Option<Worker>,
    seq: u64,
    sent: Option<(ConvertOptions, Mode, usize)>,
    started: Option<Instant>,
    done: Option<Done>,
    view: View,
    overlay: Overlay,
    threshold: f32,
    scale: usize,
    tex: CachedTexture,
}

impl Default for Converter {
    fn default() -> Self {
        Converter {
            status: String::new(),
            name: String::new(),
            image: None,
            opts: ConvertOptions { dither: Dither::FloydSteinberg, ..ConvertOptions::default() },
            mode: Mode::Standard,
            fit: FitKind::Contain,
            zoom: 1.0,
            cx: 0.5,
            cy: 0.5,
            worker: None,
            seq: 0,
            sent: None,
            started: None,
            done: None,
            view: View::Result,
            overlay: Overlay::None,
            threshold: 12.0,
            scale: 2,
            tex: CachedTexture::default(),
        }
    }
}

impl Converter {
    pub fn set_source(&mut self, name: String, img: Image, waker: Option<Waker>) {
        self.status = format!("{name}: {} x {}", img.width, img.height);
        self.name = name;
        self.image = Some(Arc::new(img));
        self.done = None;
        self.sent = None;
        if self.worker.is_none() {
            self.worker = Some(spawn_worker(waker));
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(w) = &self.worker else { return };
        let mut changed = false;
        for d in w.rx.try_iter() {
            if self.done.as_ref().is_none_or(|old| d.seq >= old.seq) {
                self.done = Some(d);
                changed = true;
            }
        }
        if changed && self.done.as_ref().is_some_and(|d| d.seq == self.seq) {
            self.started = None;
        }
        if self.started.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn effective_fit(&self) -> Fit {
        match self.fit {
            FitKind::Contain => Fit::Contain,
            FitKind::Cover => Fit::Cover,
            FitKind::Stretch => Fit::Stretch,
            FitKind::Original => Fit::Original,
            FitKind::Crop => {
                let Some(img) = &self.image else { return Fit::Contain };
                let (iw, ih) = (img.width as f32, img.height as f32);
                // A 4:3 window, `zoom` times smaller than the largest that fits.
                let w = iw.min(ih * 4.0 / 3.0) / self.zoom.max(1.0);
                let h = w * 0.75;
                Fit::Region { x: self.cx * (iw - w), y: self.cy * (ih - h), width: w, height: h }
            }
        }
    }

    /// Send a job when the options changed.
    fn update(&mut self) {
        let Some(img) = self.image.clone() else { return };
        self.opts.fit = self.effective_fit();
        let key = (self.opts.clone(), self.mode, Arc::as_ptr(&img) as usize);
        if self.sent.as_ref() == Some(&key) {
            return;
        }
        let Some(w) = &self.worker else { return };
        self.seq += 1;
        let _ = w.tx.send(Job { seq: self.seq, image: img, opts: self.opts.clone(), mode: self.mode });
        self.sent = Some(key);
        self.started.get_or_insert_with(Instant::now);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, requests: &mut Vec<Request>) {
        if ui.available_width() < 560.0 {
            ui.menu_button("Image and conversion settings", |ui| self.options(ui, requests));
            self.preview(ui, actions, requests);
            self.update();
            return;
        }
        egui::Panel::left("conv-options").resizable(false).exact_size(290.0).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.options(ui, requests));
        });
        egui::CentralPanel::default_margins().show(ui, |ui| self.preview(ui, actions, requests));
        self.update();
    }

    fn options(&mut self, ui: &mut egui::Ui, requests: &mut Vec<Request>) {
        ui.horizontal(|ui| {
            if ui.button("📂 Open picture…").on_hover_text("PNG, JPEG, GIF or a Spectrum .scr").clicked() {
                requests.push(Request::Open(OpenTarget::Converter));
            }
        });
        if !self.status.is_empty() {
            ui.label(RichText::new(&self.status).small().weak());
        }
        ui.add_space(4.0);
        ui.label(RichText::new("Presets").strong());
        ui.horizontal_wrapped(|ui| {
            if ui.button("Photo").clicked() {
                self.opts = ConvertOptions { dither: Dither::FloydSteinberg, ..ConvertOptions::default() };
                self.fit = FitKind::Contain;
            }
            if ui.button("Pixel art").on_hover_text("1:1, no dithering").clicked() {
                self.opts =
                    ConvertOptions { filter: Filter::Nearest, dither: Dither::None, ..ConvertOptions::default() };
                self.fit = FitKind::Original;
            }
            if ui.button("Game screen").on_hover_text("Black paper everywhere, ordered dither").clicked() {
                self.opts = ConvertOptions { dither: Dither::Bayer4, paper: Some(0), ..ConvertOptions::default() };
            }
            if ui.button("Monochrome").on_hover_text("One ink and paper for the whole screen: no clash").clicked() {
                self.opts = ConvertOptions {
                    dither: Dither::FloydSteinberg,
                    attributes: Attributes::Global(None),
                    ..ConvertOptions::default()
                };
            }
        });
        ui.separator();
        ui.label(RichText::new("Output").strong());
        ui.radio_value(&mut self.mode, Mode::Standard, "Standard screen (8×8 attributes)");
        ui.radio_value(&mut self.mode, Mode::HiColour, "Timex hi-colour (8×1 attributes)");
        ui.radio_value(&mut self.mode, Mode::UlaPlus, "ULAplus (64-colour palette)");
        ui.separator();
        ui.label(RichText::new("Framing").strong());
        egui::ComboBox::from_id_salt("conv-fit")
            .selected_text(match self.fit {
                FitKind::Contain => "Fit (letterbox)",
                FitKind::Cover => "Fill (crop edges)",
                FitKind::Stretch => "Stretch",
                FitKind::Original => "1:1 (centred)",
                FitKind::Crop => "Custom crop",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.fit, FitKind::Contain, "Fit (letterbox)");
                ui.selectable_value(&mut self.fit, FitKind::Cover, "Fill (crop edges)");
                ui.selectable_value(&mut self.fit, FitKind::Stretch, "Stretch");
                ui.selectable_value(&mut self.fit, FitKind::Original, "1:1 (centred)");
                ui.selectable_value(&mut self.fit, FitKind::Crop, "Custom crop");
            });
        if self.fit == FitKind::Crop {
            ui.add(egui::Slider::new(&mut self.zoom, 1.0..=8.0).logarithmic(true).text("zoom"));
            ui.add(egui::Slider::new(&mut self.cx, 0.0..=1.0).text("left/right"));
            ui.add(egui::Slider::new(&mut self.cy, 0.0..=1.0).text("up/down"));
        }
        ui.horizontal(|ui| {
            ui.label("Filter");
            egui::ComboBox::from_id_salt("conv-filter").selected_text(format!("{:?}", self.opts.filter)).show_ui(
                ui,
                |ui| {
                    for f in [
                        Filter::Nearest,
                        Filter::Box,
                        Filter::Triangle,
                        Filter::CatmullRom,
                        Filter::Mitchell,
                        Filter::Lanczos3,
                    ] {
                        ui.selectable_value(&mut self.opts.filter, f, format!("{f:?}"));
                    }
                },
            );
        });
        ui.horizontal(|ui| {
            ui.label("Background");
            ui.color_edit_button_srgb(&mut self.opts.background);
        });
        ui.separator();
        egui::CollapsingHeader::new(RichText::new("Adjust").strong()).default_open(true).show(ui, |ui| {
            let a = &mut self.opts.adjust;
            ui.add(egui::Slider::new(&mut a.brightness, -1.0..=1.0).text("brightness"));
            ui.add(egui::Slider::new(&mut a.contrast, 0.0..=3.0).text("contrast"));
            ui.add(egui::Slider::new(&mut a.saturation, 0.0..=3.0).text("saturation"));
            ui.add(egui::Slider::new(&mut a.gamma, 0.25..=4.0).logarithmic(true).text("gamma"));
            if ui.small_button("Reset").clicked() {
                *a = Adjust::default();
            }
        });
        egui::CollapsingHeader::new(RichText::new("Dithering").strong()).default_open(true).show(ui, |ui| {
            egui::ComboBox::from_id_salt("conv-dither").selected_text(dither_label(self.opts.dither)).show_ui(
                ui,
                |ui| {
                    for d in [
                        Dither::None,
                        Dither::Bayer2,
                        Dither::Bayer4,
                        Dither::Bayer8,
                        Dither::FloydSteinberg,
                        Dither::Atkinson,
                    ] {
                        ui.selectable_value(&mut self.opts.dither, d, dither_label(d));
                    }
                },
            );
            if self.opts.dither != Dither::None {
                ui.add(egui::Slider::new(&mut self.opts.dither_noise, 0.0..=1.0).text("noise penalty"))
                    .on_hover_text("Higher: fewer garish mixes of distant colours");
            }
            if matches!(self.opts.dither, Dither::FloydSteinberg | Dither::Atkinson) {
                ui.add(egui::Slider::new(&mut self.opts.diffusion, 0.0..=1.0).text("diffusion"));
                ui.checkbox(&mut self.opts.serpentine, "Serpentine scan");
            }
        });
        egui::CollapsingHeader::new(RichText::new("Colours").strong()).default_open(self.mode != Mode::UlaPlus).show(
            ui,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label("Distance");
                    egui::ComboBox::from_id_salt("conv-space")
                        .selected_text(format!("{:?}", self.opts.colour_space))
                        .show_ui(ui, |ui| {
                            for c in [ColourSpace::Oklab, ColourSpace::CieLab, ColourSpace::Srgb] {
                                ui.selectable_value(&mut self.opts.colour_space, c, format!("{c:?}"));
                            }
                        });
                });
                ui.add(
                    egui::Slider::new(&mut self.opts.luma_weight, 0.25..=4.0)
                        .logarithmic(true)
                        .text("lightness weight"),
                );
                if self.mode == Mode::UlaPlus {
                    ui.add(egui::Slider::new(&mut self.opts.ulaplus_iterations, 1..=16).text("palette rounds"));
                    return;
                }
                let mut mono = matches!(self.opts.attributes, Attributes::Global(_));
                if ui.checkbox(&mut mono, "One ink and paper for the whole screen").changed() {
                    self.opts.attributes = if mono { Attributes::Global(None) } else { Attributes::PerCell };
                }
                ui.horizontal(|ui| {
                    ui.label("BRIGHT");
                    for (b, l) in [
                        (BrightMode::PerCell, "per cell"),
                        (BrightMode::Never, "never"),
                        (BrightMode::Always, "always"),
                    ] {
                        ui.radio_value(&mut self.opts.bright, b, l);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Ink is the");
                    for (r, l) in
                        [(InkRule::Minority, "minority"), (InkRule::Darker, "darker"), (InkRule::Lighter, "lighter")]
                    {
                        ui.radio_value(&mut self.opts.ink_rule, r, l);
                    }
                });
                ui.label("Allowed colours");
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for c in 0..8u8 {
                        let on = self.opts.colours & (1 << c) != 0;
                        let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 18.0), egui::Sense::click());
                        let col = super::zx_colour(c);
                        ui.painter().rect_filled(rect, 2.0, if on { col } else { col.gamma_multiply(0.15) });
                        if !on {
                            ui.painter().line_segment(
                                [rect.left_top(), rect.right_bottom()],
                                egui::Stroke::new(1.5, ui.visuals().warn_fg_color),
                            );
                        }
                        if resp.on_hover_text(super::COLOUR_NAMES[c as usize]).clicked() {
                            self.opts.colours ^= 1 << c;
                            if self.opts.colours == 0 {
                                self.opts.colours = 1 << c;
                            }
                        }
                    }
                });
                for (label, v) in [("Ink", &mut self.opts.ink), ("Paper", &mut self.opts.paper)] {
                    ui.horizontal(|ui| {
                        let mut fixed = v.is_some();
                        if ui.checkbox(&mut fixed, format!("Fixed {}", label.to_lowercase())).changed() {
                            *v = fixed.then_some(0);
                        }
                        if let Some(c) = v {
                            colour_picker(ui, c, false);
                        }
                    });
                }
            },
        );
    }

    fn preview(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, requests: &mut Vec<Request>) {
        let Some(d) = &self.done else {
            ui.centered_and_justified(|ui| {
                if self.image.is_some() {
                    ui.spinner();
                } else {
                    ui.label(RichText::new("Open a picture (PNG, JPEG, GIF or .scr) to convert it.").weak());
                }
            });
            return;
        };
        // View controls.
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.view, View::Result, "Result");
            ui.selectable_value(&mut self.view, View::Source, "Source");
            ui.selectable_value(&mut self.view, View::Compare, "Side by side");
            ui.separator();
            ui.label("Zoom");
            for s in 1..=4 {
                ui.selectable_value(&mut self.scale, s, format!("{s}×"));
            }
            ui.separator();
            ui.label("Show");
            ui.selectable_value(&mut self.overlay, Overlay::None, "nothing");
            ui.selectable_value(&mut self.overlay, Overlay::Grid, "grid");
            ui.selectable_value(&mut self.overlay, Overlay::Clash, "clash")
                .on_hover_text("Cells of the source that need more than two colours (or mix normal and bright)");
            ui.selectable_value(&mut self.overlay, Overlay::Error, "worst cells")
                .on_hover_text("Cells the conversion matched badly");
            if self.overlay == Overlay::Error {
                ui.add(egui::Slider::new(&mut self.threshold, 2.0..=40.0).text("ΔE"));
            }
        });
        let e = d.out.error();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("ΔE {:.1}", e.perceived)).strong()).on_hover_text(
                "Perceived difference from the source (mean Oklab ΔE ×100, slightly blurred). Lower is better.",
            );
            ui.label(RichText::new(format!("per pixel {:.1}", e.pixel)).weak());
            let clash = d.clash.iter().filter(|&&c| c).count();
            ui.label(RichText::new(format!("{clash} of {} cells clash in the source", d.clash.len())).weak());
            ui.label(RichText::new(format!("{:.0} ms", d.out.total_ms())).weak());
            if self.started.is_some() {
                ui.spinner();
            }
        });
        let key = hash_of(&(d.seq, self.view, self.overlay, self.threshold.to_bits(), self.scale));
        let (view, overlay, threshold, scale) = (self.view, self.overlay, self.threshold, self.scale);
        let ctx = ui.ctx().clone();
        let tex = self
            .tex
            .get(&ctx, "studio-converter", key, || {
                let cell_h = d.out.cell_h();
                let grid = Some([128, 128, 128, 110]);
                let hl = [255, 0, 255, 120];
                let errors;
                let (grid, highlight, cell_h): (_, Highlight<'_>, usize) = match overlay {
                    Overlay::None => (None, None, cell_h),
                    Overlay::Grid => (grid, None, 8),
                    Overlay::Clash => (None, Some((&d.clash[..], hl)), 8),
                    Overlay::Error => {
                        errors = preview::error_cells(e, threshold);
                        (None, Some((&errors[..], hl)), cell_h)
                    }
                };
                match view {
                    View::Result => preview::overlay(&d.out.render(), scale, cell_h, grid, highlight),
                    View::Source => preview::overlay(&d.fitted, scale, cell_h, grid, highlight),
                    View::Compare => preview::compare(&d.fitted, &d.out.render(), scale),
                }
            })
            .clone();
        egui::ScrollArea::both().id_salt("conv-preview").max_height(ui.available_height() - 40.0).show(ui, |ui| {
            let ppp = ui.ctx().pixels_per_point();
            super::show_image(ui, &tex, 1.0 / ppp, egui::Sense::hover());
        });
        ui.separator();
        let stem = self.name.rsplit_once('.').map_or(self.name.as_str(), |(s, _)| s).to_string();
        let stem = if stem.is_empty() { "picture".to_string() } else { stem };
        ui.horizontal_wrapped(|ui| {
            if ui.button("➡ Send to the emulator").on_hover_text("Put it on the Spectrum's screen").clicked() {
                actions.push(Action::PutScreen(d.out.put()));
            }
            if ui.button("Use in game…").on_hover_text("Save the converted screen in the project").clicked() {
                let ext = if matches!(d.out, Out::Standard(_)) { "scr" } else { "bin" };
                actions.push(Action::UseExportAsset { name: format!("{stem}.{ext}"), data: d.out.bytes() });
            }
            if ui.button("💾 Save .scr…").clicked() {
                actions.push(Action::SaveBytes { name: format!("{stem}.scr"), data: d.out.bytes() });
            }
            if ui.button("💾 Save PNG…").clicked() {
                actions.push(Action::SaveBytes { name: format!("{stem}-zx.png"), data: d.out.render().encode_png() });
            }
            if ui.button("📝 Export source…").clicked() {
                let label = zx_gfx::export::label(&stem);
                requests.push(Request::Export(match &d.out {
                    Out::Standard(c) => ExportSource::Screen(label, c.result.clone()),
                    out => ExportSource::Bytes(label, out.bytes()),
                }));
            }
            if let Some(s) = d.out.screen() {
                if ui.button("🗺 Cut into tiles").clicked() {
                    requests.push(Request::ScreenToTiles(s.clone()));
                }
                if ui.button("👾 Take sprites from it").clicked() {
                    requests.push(Request::ScreenToSprites(s.clone()));
                }
            }
        });
    }
}

fn dither_label(d: Dither) -> &'static str {
    match d {
        Dither::None => "None",
        Dither::Bayer2 => "Ordered 2×2",
        Dither::Bayer4 => "Ordered 4×4",
        Dither::Bayer8 => "Ordered 8×8",
        Dither::FloydSteinberg => "Floyd–Steinberg",
        Dither::Atkinson => "Atkinson",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The worker converts in the background; the latest settings win and
    /// a picture made of Spectrum colours converts exactly.
    #[test]
    fn worker_converts() {
        let mut scr = Screen::default();
        for row in 0..24 {
            for col in 0..32 {
                scr.set_attr(col, row, zx_gfx::Attr::new((col % 8) as u8, (row % 8) as u8, row % 2 == 1, false));
            }
        }
        for y in 0..192 {
            for x in 0..256 {
                scr.set_pixel(x, y, (x + y) % 3 == 0);
            }
        }
        let img = scr.render(false);
        let mut c = Converter::default();
        c.set_source("t.png".into(), img, None);
        c.opts.dither = Dither::None;
        c.fit = FitKind::Original;
        c.update();
        c.mode = Mode::HiColour;
        c.update();
        let ctx = egui::Context::default();
        let t0 = Instant::now();
        while c.done.as_ref().is_none_or(|d| d.seq != c.seq) {
            assert!(t0.elapsed().as_secs() < 30, "no result");
            std::thread::sleep(std::time::Duration::from_millis(5));
            c.poll(&ctx);
        }
        let d = c.done.as_ref().unwrap();
        assert!(matches!(d.out, Out::HiColour(_)));
        assert!(d.out.error().perceived < 0.01, "{}", d.out.error().perceived);
        assert_eq!(d.out.bytes().len(), 12288);
        assert!(matches!(d.out.put(), ScreenPut::HiColour(_)));
        c.mode = Mode::Standard;
        c.update();
        while c.done.as_ref().is_none_or(|d| d.seq != c.seq) {
            assert!(t0.elapsed().as_secs() < 30, "no result");
            std::thread::sleep(std::time::Duration::from_millis(5));
            c.poll(&ctx);
        }
        let d = c.done.as_ref().unwrap();
        // Exact: the same screen back (the cells' orientation may differ).
        assert!(d.out.error().perceived < 0.01);
        assert_eq!(d.out.render().data, scr.render(false).data);
    }
}
