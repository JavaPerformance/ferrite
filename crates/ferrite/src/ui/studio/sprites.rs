//! Sprite editor: pixels, mask and attributes, with undo, transforms,
//! pre-shift and animation previews, and import from pictures or the
//! converter's screen.

use std::time::Instant;

use egui::{Color32, RichText};
use zx_gfx::{Attr, Image, MaskKind, PixelRules, Screen, Sprite};

use super::{CachedTexture, ExportSource, OpenTarget, Request, colour_picker, hash_of};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Tool {
    Pen,
    Fill,
    Mask,
    Attr,
}

#[allow(clippy::large_enum_variant)]
enum ImportSource {
    Image(String, Image),
    Screen(Screen, Image),
}

impl ImportSource {
    fn image(&self) -> &Image {
        match self {
            ImportSource::Image(_, i) | ImportSource::Screen(_, i) => i,
        }
    }
}

const PAPER_RGB: [u8; 4] = [205, 205, 205, 255];
const INK_RGB: [u8; 4] = [0, 0, 0, 255];
const UNDO_LIMIT: usize = 200;

pub struct SpriteEditor {
    sprites: Vec<(String, Sprite)>,
    current: usize,
    zoom: f32,
    tool: Tool,
    ink: u8,
    paper: u8,
    bright: bool,
    flash: bool,
    grid: bool,
    undo: Vec<(usize, Sprite)>,
    redo: Vec<(usize, Sprite)>,
    /// A paint stroke in progress: the value painted, the last pixel.
    stroke: Option<(bool, Option<(usize, usize)>)>,
    new_w: usize,
    new_h: usize,
    preshift: usize,
    animate: bool,
    fps: f32,
    started: Instant,
    import: Option<ImportSource>,
    pub import_open: bool,
    rect: [usize; 4],
    frames: [usize; 2],
    pick: bool,
    rule_ink: [u8; 3],
    use_paper: bool,
    rule_paper: [u8; 3],
    use_key: bool,
    rule_key: [u8; 3],
    tolerance: u8,
    double: bool,
    with_attrs: bool,
    status: String,
    canvas: CachedTexture,
    shifts: CachedTexture,
    anim: CachedTexture,
    import_tex: CachedTexture,
    import_preview: CachedTexture,
}

impl Default for SpriteEditor {
    fn default() -> Self {
        SpriteEditor {
            sprites: vec![("sprite1".into(), Sprite::new(16, 16))],
            current: 0,
            zoom: 20.0,
            tool: Tool::Pen,
            ink: 0,
            paper: 7,
            bright: false,
            flash: false,
            grid: true,
            undo: Vec::new(),
            redo: Vec::new(),
            stroke: None,
            new_w: 16,
            new_h: 16,
            preshift: 0,
            animate: true,
            fps: 6.0,
            started: Instant::now(),
            import: None,
            import_open: false,
            rect: [0, 0, 16, 16],
            frames: [1, 1],
            pick: false,
            rule_ink: [255, 255, 255],
            use_paper: false,
            rule_paper: [0, 0, 0],
            use_key: false,
            rule_key: [255, 0, 255],
            tolerance: 16,
            double: false,
            with_attrs: false,
            status: String::new(),
            canvas: CachedTexture::default(),
            shifts: CachedTexture::default(),
            anim: CachedTexture::default(),
            import_tex: CachedTexture::default(),
            import_preview: CachedTexture::default(),
        }
    }
}

/// Draw a sprite `scale` times enlarged: its attributes' colours (or
/// black on grey), transparent pixels as a checkerboard.
pub(crate) fn render(s: &Sprite, scale: usize) -> Image {
    let scale = scale.max(2);
    let (w, h) = (s.width * scale, s.height * scale);
    let mut img = Image { width: w.max(1), height: h.max(1), data: vec![0; w.max(1) * h.max(1) * 4] };
    for y in 0..s.height {
        for x in 0..s.width {
            let set = s.pixel(x, y);
            let opaque = s.mask.is_none() || s.opaque(x, y) || set;
            let (ink, paper) = match s.attr_at(x, y) {
                Some(a) => {
                    let (i, p) = Attr(a).colours(false);
                    let c = |k: u8| {
                        let [r, g, b] = zx_gfx::palette::PALETTE[k as usize];
                        [r, g, b, 255]
                    };
                    (c(i), c(p))
                }
                None => (INK_RGB, PAPER_RGB),
            };
            for dy in 0..scale {
                for dx in 0..scale {
                    let c = if opaque {
                        if set { ink } else { paper }
                    } else if ((dx * 2 / scale) + (dy * 2 / scale)).is_multiple_of(2) {
                        [150, 150, 150, 255]
                    } else {
                        [110, 110, 110, 255]
                    };
                    let i = ((y * scale + dy) * w + x * scale + dx) * 4;
                    img.data[i..i + 4].copy_from_slice(&c);
                }
            }
        }
    }
    img
}

/// Several sprites side by side with a gap.
fn strip(list: &[Sprite], scale: usize) -> Image {
    let gap = 6;
    let w: usize = list.iter().map(|s| s.width * scale + gap).sum::<usize>().max(1);
    let h = list.iter().map(|s| s.height * scale).max().unwrap_or(1).max(1);
    let mut out = Image { width: w, height: h, data: vec![0; w * h * 4] };
    let mut x = 0;
    for s in list {
        let r = render(s, scale);
        for y in 0..r.height {
            let d = (y * w + x) * 4;
            out.data[d..d + r.width * 4].copy_from_slice(&r.data[y * r.width * 4..(y + 1) * r.width * 4]);
        }
        x += r.width + gap;
    }
    out
}

fn resized(s: &Sprite, w: usize, h: usize) -> Sprite {
    let mut n = Sprite::new(w, h);
    if s.mask.is_some() {
        n.mask = Some(vec![0; n.stride() * h]);
    }
    if s.attrs.is_some() {
        n.attrs = Some(vec![0x38; n.cell_columns() * n.cell_rows()]);
    }
    for y in 0..h.min(s.height) {
        for x in 0..w.min(s.width) {
            n.set_pixel(x, y, s.pixel(x, y));
            if s.mask.is_some() {
                n.set_opaque(x, y, s.opaque(x, y));
            }
        }
    }
    if let (Some(src), Some(dst)) = (&s.attrs, &mut n.attrs) {
        let (sc, dc) = (s.cell_columns(), w.div_ceil(8));
        for cy in 0..h.div_ceil(8).min(s.cell_rows()) {
            for cx in 0..dc.min(sc) {
                dst[cy * dc + cx] = src[cy * sc + cx];
            }
        }
    }
    n
}

/// Move every pixel by (dx, dy), wrapping round.
fn rolled(s: &Sprite, dx: isize, dy: isize) -> Sprite {
    let mut n = s.clone();
    let (w, h) = (s.width as isize, s.height as isize);
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = ((x - dx).rem_euclid(w) as usize, (y - dy).rem_euclid(h) as usize);
            n.set_pixel(x as usize, y as usize, s.pixel(sx, sy));
            if s.mask.is_some() {
                n.set_opaque(x as usize, y as usize, s.opaque(sx, sy));
            }
        }
    }
    n
}

fn flood(s: &mut Sprite, x: usize, y: usize, value: bool) {
    let target = s.pixel(x, y);
    if target == value {
        return;
    }
    let mut stack = vec![(x, y)];
    while let Some((x, y)) = stack.pop() {
        if s.pixel(x, y) != target {
            continue;
        }
        s.set_pixel(x, y, value);
        if x > 0 {
            stack.push((x - 1, y));
        }
        if y > 0 {
            stack.push((x, y - 1));
        }
        if x + 1 < s.width {
            stack.push((x + 1, y));
        }
        if y + 1 < s.height {
            stack.push((x, y + 1));
        }
    }
}

impl SpriteEditor {
    pub fn add(&mut self, name: String, s: Sprite) {
        let name = self.unique_name(&name);
        self.sprites.push((name, s));
        self.current = self.sprites.len() - 1;
        let s = &self.sprites[self.current].1;
        (self.new_w, self.new_h) = (s.width, s.height);
    }

    fn unique_name(&self, base: &str) -> String {
        let base = zx_gfx::export::label(base);
        if !self.sprites.iter().any(|(n, _)| *n == base) {
            return base;
        }
        (2..).map(|i| format!("{base}_{i}")).find(|n| !self.sprites.iter().any(|(m, _)| m == n)).unwrap_or(base)
    }

    pub fn set_import_image(&mut self, name: String, img: Image) {
        self.rect = [0, 0, img.width.min(16), img.height.min(16)];
        self.import = Some(ImportSource::Image(name, img));
        self.import_open = true;
    }

    pub fn set_import_screen(&mut self, s: Screen) {
        let img = s.render(false);
        self.rect = [0, 0, 16, 16];
        self.import = Some(ImportSource::Screen(s, img));
        self.import_open = true;
    }

    pub fn current_sprite(&self) -> (String, Sprite) {
        self.sprites[self.current].clone()
    }

    fn sprite(&self) -> &Sprite {
        &self.sprites[self.current].1
    }

    /// Change the current sprite (with undo).
    fn edit(&mut self, f: impl FnOnce(&Sprite) -> Sprite) {
        let old = self.sprite().clone();
        let new = f(&old);
        if new != old {
            self.push_undo(old);
            self.sprites[self.current].1 = new;
        }
    }

    fn push_undo(&mut self, old: Sprite) {
        self.undo.push((self.current, old));
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn undo(&mut self) {
        if let Some((i, s)) = self.undo.pop()
            && i < self.sprites.len()
        {
            let cur = std::mem::replace(&mut self.sprites[i].1, s);
            self.redo.push((i, cur));
            self.current = i;
        }
    }

    fn redo(&mut self) {
        if let Some((i, s)) = self.redo.pop()
            && i < self.sprites.len()
        {
            let cur = std::mem::replace(&mut self.sprites[i].1, s);
            self.undo.push((i, cur));
            self.current = i;
        }
    }

    fn attr(&self) -> u8 {
        Attr::new(self.ink, self.paper, self.bright, self.flash).0
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, requests: &mut Vec<Request>) {
        // Ctrl+Z / Ctrl+Y while the studio has the pointer.
        if ui.ui_contains_pointer() {
            let (z, y) = ui.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z),
                    i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y)
                        || i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Z),
                )
            });
            if z {
                self.undo();
            }
            if y {
                self.redo();
            }
        }
        if ui.available_width() < 680.0 {
            ui.horizontal_wrapped(|ui| {
                ui.menu_button("Sprite list", |ui| self.list(ui, requests));
                ui.menu_button("Drawing tools", |ui| self.tools(ui, requests));
            });
            self.canvas(ui);
            return;
        }
        egui::Panel::left("spr-list").resizable(false).exact_size(200.0).show(ui, |ui| self.list(ui, requests));
        egui::Panel::right("spr-tools").resizable(false).exact_size(270.0).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.tools(ui, requests));
        });
        egui::CentralPanel::default_margins().show(ui, |ui| self.canvas(ui));
    }

    fn list(&mut self, ui: &mut egui::Ui, requests: &mut Vec<Request>) {
        ui.label(RichText::new("Sprites").strong());
        egui::ScrollArea::vertical().id_salt("spr-names").max_height(ui.available_height() * 0.45).show(ui, |ui| {
            for i in 0..self.sprites.len() {
                let (name, s) = &self.sprites[i];
                let text = format!("{name}  {}×{}", s.width, s.height);
                if ui.selectable_label(i == self.current, text).clicked() {
                    self.current = i;
                    (self.new_w, self.new_h) = (s.width, s.height);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Name");
            let name = &mut self.sprites[self.current].0;
            if ui.text_edit_singleline(name).lost_focus() {
                *name = zx_gfx::export::label(name);
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("New").clicked() {
                let n = self.unique_name("sprite");
                self.sprites.push((n, Sprite::new(self.new_w.max(1), self.new_h.max(1))));
                self.current = self.sprites.len() - 1;
            }
            if ui.button("Duplicate").clicked() {
                let (n, s) = self.sprites[self.current].clone();
                self.add(n, s);
            }
            if ui.add_enabled(self.sprites.len() > 1, egui::Button::new("Delete")).clicked() {
                self.sprites.remove(self.current);
                self.current = self.current.min(self.sprites.len() - 1);
                self.undo.clear();
                self.redo.clear();
            }
        });
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut self.new_w).range(1..=256).suffix(" w"));
            ui.add(egui::DragValue::new(&mut self.new_h).range(1..=192).suffix(" h"));
            if ui.button("Resize").on_hover_text("Keep the top-left corner").clicked() {
                let (w, h) = (self.new_w, self.new_h);
                self.edit(|s| resized(s, w, h));
            }
        });
        ui.separator();
        if ui.button("🖼 Import from a picture…").clicked() {
            requests.push(Request::Open(OpenTarget::SpriteImport));
        }
        if self.import.is_some() && ui.button("Show the Import sprites tab").clicked() {
            self.import_open = true;
        }
        if self.sprites.len() > 1 {
            ui.separator();
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.animate, "Animate");
                ui.add(egui::DragValue::new(&mut self.fps).range(1.0..=50.0).suffix(" fps"));
            });
            if self.animate {
                let n = self.sprites.len();
                let frame = ((self.started.elapsed().as_secs_f32() * self.fps) as usize) % n;
                let s = &self.sprites[frame].1;
                let key = hash_of(&(frame, s));
                let ctx = ui.ctx().clone();
                let tex = self.anim.get(&ctx, "spr-anim", key, || render(s, 4)).clone();
                let scale = (180.0 / tex.size_vec2().x).min(1.0);
                super::show_image(ui, &tex, scale, egui::Sense::hover());
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32(1.0 / self.fps));
            }
        }
    }

    fn tools(&mut self, ui: &mut egui::Ui, requests: &mut Vec<Request>) {
        ui.label(RichText::new("Tool").strong());
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tool, Tool::Pen, "✏ Pen").on_hover_text("Left: ink. Right: paper.");
            ui.selectable_value(&mut self.tool, Tool::Fill, "◼ Fill");
            ui.selectable_value(&mut self.tool, Tool::Mask, "🎭 Mask")
                .on_hover_text("Left: opaque. Right: transparent (checkerboard).");
            ui.selectable_value(&mut self.tool, Tool::Attr, "🎨 Attributes").on_hover_text("Click a cell to colour it");
        });
        ui.horizontal(|ui| {
            if ui.add_enabled(!self.undo.is_empty(), egui::Button::new("↩ Undo")).clicked() {
                self.undo();
            }
            if ui.add_enabled(!self.redo.is_empty(), egui::Button::new("↪ Redo")).clicked() {
                self.redo();
            }
            ui.checkbox(&mut self.grid, "Grid");
        });
        ui.separator();
        ui.label(RichText::new("Colours").strong());
        ui.horizontal(|ui| {
            ui.label("Ink  ");
            colour_picker(ui, &mut self.ink, self.bright);
        });
        ui.horizontal(|ui| {
            ui.label("Paper");
            colour_picker(ui, &mut self.paper, self.bright);
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.bright, "BRIGHT");
            ui.checkbox(&mut self.flash, "FLASH");
        });
        ui.horizontal(|ui| {
            let has = self.sprite().attrs.is_some();
            if !has && ui.button("Add attributes").clicked() {
                let a = self.attr();
                self.edit(|s| {
                    let mut n = s.clone();
                    n.attrs = Some(vec![a; s.cell_columns() * s.cell_rows()]);
                    n
                });
            }
            if has && ui.button("Fill all cells").clicked() {
                let a = self.attr();
                self.edit(|s| {
                    let mut n = s.clone();
                    n.attrs = Some(vec![a; s.cell_columns() * s.cell_rows()]);
                    n
                });
            }
            if has && ui.button("Remove").clicked() {
                self.edit(|s| Sprite { attrs: None, ..s.clone() });
            }
        });
        ui.separator();
        ui.label(RichText::new("Transform").strong());
        ui.horizontal_wrapped(|ui| {
            if ui.button("Clear").clicked() {
                self.edit(|s| Sprite { data: vec![0; s.data.len()], ..s.clone() });
            }
            if ui.button("Invert").clicked() {
                self.edit(|s| {
                    let mut n = s.clone();
                    for y in 0..s.height {
                        for x in 0..s.width {
                            n.set_pixel(x, y, !s.pixel(x, y));
                        }
                    }
                    n
                });
            }
            if ui.button("⬌ Flip").clicked() {
                self.edit(Sprite::flip_h);
            }
            if ui.button("⬍ Flip").clicked() {
                self.edit(Sprite::flip_v);
            }
            if ui.button("⟳ 90°").clicked() {
                self.edit(Sprite::rotate_cw);
            }
            if ui.button("⟲ 90°").clicked() {
                self.edit(Sprite::rotate_ccw);
            }
            if ui.button("180°").clicked() {
                self.edit(Sprite::rotate_180);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Scroll");
            for (l, dx, dy) in [("⬅", -1, 0), ("➡", 1, 0), ("⬆", 0, -1), ("⬇", 0, 1)] {
                if ui.button(l).clicked() {
                    self.edit(|s| rolled(s, dx, dy));
                }
            }
        });
        ui.separator();
        ui.label(RichText::new("Mask").strong());
        ui.horizontal_wrapped(|ui| {
            for (kind, l, tip) in [
                (MaskKind::Ink, "From ink", "Opaque exactly where ink is set"),
                (MaskKind::Filled, "Filled", "Ink plus the paper it encloses"),
                (MaskKind::Outline, "Outline", "Filled, grown by one pixel: a paper border round the sprite"),
            ] {
                if ui.button(l).on_hover_text(tip).clicked() {
                    self.edit(|s| {
                        let mut n = s.clone();
                        n.generate_mask(kind);
                        n
                    });
                }
            }
            if self.sprite().mask.is_some() && ui.button("Remove").clicked() {
                self.edit(|s| Sprite { mask: None, ..s.clone() });
            }
            if ui.button("Pad 1 px").on_hover_text("Room for an outline mask").clicked() {
                self.edit(|s| s.padded(1, 1, 1, 1));
            }
        });
        ui.separator();
        ui.label(RichText::new("Pre-shifted copies").strong());
        ui.horizontal(|ui| {
            for (n, l) in [(0, "off"), (2, "2"), (4, "4"), (8, "8")] {
                ui.radio_value(&mut self.preshift, n, l);
            }
        });
        if self.preshift > 0 {
            let s = self.sprite().clone();
            let key = hash_of(&(&s, self.preshift));
            let ctx = ui.ctx().clone();
            let n = self.preshift;
            let tex = self.shifts.get(&ctx, "spr-shifts", key, || strip(&s.preshifts(n), 2)).clone();
            let scale = (ui.available_width() / tex.size_vec2().x).min(1.0);
            super::show_image(ui, &tex, scale, egui::Sense::hover())
                .on_hover_text("Each copy is a byte wider; a routine draws copy x & 7 at byte x / 8");
        }
        ui.separator();
        ui.label(RichText::new("Export").strong());
        ui.horizontal_wrapped(|ui| {
            if ui.button("📝 This sprite…").clicked() {
                let (n, s) = self.sprites[self.current].clone();
                requests.push(Request::Export(ExportSource::Sprites(vec![(n, s)])));
            }
            if self.sprites.len() > 1 && ui.button("📝 All sprites…").clicked() {
                requests.push(Request::Export(ExportSource::Sprites(self.sprites.clone())));
            }
        });
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Zoom");
            ui.add(egui::Slider::new(&mut self.zoom, 2.0..=40.0).logarithmic(true));
            let s = self.sprite();
            let mut info = format!("{}×{} pixels, {} bytes per line", s.width, s.height, s.stride());
            if s.mask.is_some() {
                info += ", masked";
            }
            if s.attrs.is_some() {
                info += ", attributes";
            }
            ui.label(RichText::new(info).weak());
        });
        if !self.status.is_empty() {
            ui.label(RichText::new(&self.status).small().weak());
        }
        let s = self.sprite().clone();
        let key = hash_of(&s);
        let ctx = ui.ctx().clone();
        let tex = self.canvas.get(&ctx, "spr-canvas", key, || render(&s, 4)).clone();
        let zoom = self.zoom;
        egui::ScrollArea::both().id_salt("spr-canvas").auto_shrink([false, false]).show(ui, |ui| {
            let size = egui::vec2(s.width as f32 * zoom, s.height as f32 * zoom);
            let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
            ui.painter().image(
                tex.id(),
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            if self.grid {
                let p = ui.painter();
                let faint = egui::Stroke::new(1.0, Color32::from_black_alpha(40));
                let cell = egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(40, 90, 200, 160));
                for x in 0..=s.width {
                    let fx = rect.left() + x as f32 * zoom;
                    if x % 8 == 0 || zoom >= 6.0 {
                        p.line_segment(
                            [egui::pos2(fx, rect.top()), egui::pos2(fx, rect.bottom())],
                            if x % 8 == 0 { cell } else { faint },
                        );
                    }
                }
                for y in 0..=s.height {
                    let fy = rect.top() + y as f32 * zoom;
                    if y % 8 == 0 || zoom >= 6.0 {
                        p.line_segment(
                            [egui::pos2(rect.left(), fy), egui::pos2(rect.right(), fy)],
                            if y % 8 == 0 { cell } else { faint },
                        );
                    }
                }
            }
            let (primary, secondary) = ui.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down()));
            if !(primary || secondary) {
                self.stroke = None;
            }
            if resp.is_pointer_button_down_on()
                && let Some(pos) = ui.input(|i| i.pointer.interact_pos())
            {
                let px = ((pos.x - rect.left()) / zoom).floor();
                let py = ((pos.y - rect.top()) / zoom).floor();
                if px >= 0.0 && py >= 0.0 && (px as usize) < s.width && (py as usize) < s.height {
                    self.paint(px as usize, py as usize, primary);
                }
            }
            if let Some(pos) = resp.hover_pos() {
                let (x, y) = (((pos.x - rect.left()) / zoom) as usize, ((pos.y - rect.top()) / zoom) as usize);
                resp.on_hover_text_at_pointer(format!("{x}, {y} (cell {}, {})", x / 8, y / 8));
            }
        });
    }

    fn paint(&mut self, x: usize, y: usize, primary: bool) {
        let starting = self.stroke.is_none();
        if starting {
            let old = self.sprite().clone();
            self.push_undo(old);
            self.stroke = Some((primary, None));
        }
        let Some((value, last)) = self.stroke else { return };
        let tool = self.tool;
        let attr = self.attr();
        let s = &mut self.sprites[self.current].1;
        match tool {
            Tool::Fill => {
                if starting {
                    flood(s, x, y, value);
                }
            }
            Tool::Attr => {
                let (cols, rows) = (s.cell_columns(), s.cell_rows());
                let attrs = s.attrs.get_or_insert_with(|| vec![0x38; cols * rows]);
                if let Some(a) = attrs.get_mut((y / 8) * cols + x / 8) {
                    *a = attr;
                }
            }
            Tool::Pen | Tool::Mask => {
                if tool == Tool::Mask && s.mask.is_none() {
                    s.mask = Some(vec![0xFF; s.stride() * s.height]);
                }
                // A line from the last point, so fast strokes have no gaps.
                let (x0, y0) = last.unwrap_or((x, y));
                let (dx, dy) = (x as isize - x0 as isize, y as isize - y0 as isize);
                let n = dx.abs().max(dy.abs()).max(1);
                for i in 0..=n {
                    let px = (x0 as isize + dx * i / n) as usize;
                    let py = (y0 as isize + dy * i / n) as usize;
                    if tool == Tool::Pen {
                        s.set_pixel(px, py, value);
                    } else {
                        s.set_opaque(px, py, value);
                    }
                }
            }
        }
        self.stroke = Some((value, Some((x, y))));
    }

    /// The Import sprites tab (a picture or a screen to cut sprites from).
    pub fn import_tab(&mut self, ui: &mut egui::Ui, requests: &mut Vec<Request>) {
        let Some(src) = self.import.take() else {
            ui.label(RichText::new("Nothing to import: open a picture in the Sprites tab first.").weak());
            return;
        };
        self.import_ui(ui, &src, requests);
        self.import = Some(src);
    }

    fn rules(&self) -> PixelRules {
        let mut r = PixelRules::new().tolerance(self.tolerance).scale(if self.double { 2 } else { 1 });
        if self.pick {
            r = r.ink(self.rule_ink);
            if self.use_paper {
                r = r.paper(self.rule_paper);
            }
        }
        if self.use_key {
            r = r.transparent(self.rule_key);
        }
        if self.with_attrs {
            r = r.with_attributes();
        }
        r
    }

    /// The sprites the current settings cut (frames across, then down).
    fn cut(&self, src: &ImportSource) -> Result<Vec<Sprite>, String> {
        let [x, y, w, h] = self.rect;
        let mut out = Vec::new();
        for fy in 0..self.frames[1].max(1) {
            for fx in 0..self.frames[0].max(1) {
                let (sx, sy) = (x + fx * w, y + fy * h);
                let s = match src {
                    ImportSource::Image(_, img) => {
                        let k = if self.double { 2 } else { 1 };
                        if (sx + w) * k > img.width || (sy + h) * k > img.height {
                            return Err("the frames run off the picture".into());
                        }
                        Sprite::from_image(img, sx * k, sy * k, w, h, &self.rules())
                    }
                    ImportSource::Screen(screen, _) => {
                        Sprite::from_screen(screen, sx, sy, w, h).map_err(|e| format!("{e:?}"))?
                    }
                };
                out.push(s);
            }
        }
        Ok(out)
    }

    fn import_ui(&mut self, ui: &mut egui::Ui, src: &ImportSource, requests: &mut Vec<Request>) {
        let img = src.image();
        let screen = matches!(src, ImportSource::Screen(..));
        let k = if self.double && !screen { 2 } else { 1 };
        ui.label(
            RichText::new(match src {
                ImportSource::Image(n, i) => format!("{n}: {} × {}", i.width, i.height),
                ImportSource::Screen(..) => "The converter's screen (exact: bitmap and attributes)".into(),
            })
            .weak(),
        );
        ui.horizontal_wrapped(|ui| {
            let (mw, mh) = (img.width / k, img.height / k);
            ui.label("x");
            ui.add(egui::DragValue::new(&mut self.rect[0]).range(0..=mw.saturating_sub(1)));
            ui.label("y");
            ui.add(egui::DragValue::new(&mut self.rect[1]).range(0..=mh.saturating_sub(1)));
            ui.label("width");
            ui.add(egui::DragValue::new(&mut self.rect[2]).range(1..=mw.max(1)));
            ui.label("height");
            ui.add(egui::DragValue::new(&mut self.rect[3]).range(1..=mh.max(1)));
            ui.label("frames across");
            ui.add(egui::DragValue::new(&mut self.frames[0]).range(1..=64));
            ui.label("down");
            ui.add(egui::DragValue::new(&mut self.frames[1]).range(1..=64));
        });
        if screen {
            ui.label(RichText::new("On a screen, x and the width must be multiples of 8.").small().weak());
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.pick, "Ink colour");
                if self.pick {
                    ui.color_edit_button_srgb(&mut self.rule_ink);
                    ui.checkbox(&mut self.use_paper, "mask colour");
                    if self.use_paper {
                        ui.color_edit_button_srgb(&mut self.rule_paper);
                    }
                }
                ui.checkbox(&mut self.use_key, "Transparent colour");
                if self.use_key {
                    ui.color_edit_button_srgb(&mut self.rule_key);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::Slider::new(&mut self.tolerance, 0..=64).text("tolerance"));
                ui.checkbox(&mut self.double, "Double-size picture");
                ui.checkbox(&mut self.with_attrs, "Attributes from the colours");
            });
            if !self.pick {
                ui.label(
                    RichText::new("Unconfigured: the most common colour is paper, the rest ink. Alpha is transparent.")
                        .small()
                        .weak(),
                );
            }
        }
        // The source with the frames outlined; click to move the origin.
        let tex = self
            .import_tex
            .get(
                ui.ctx(),
                "spr-import-src",
                hash_of(&(img.width, img.height, &img.data[..img.data.len().min(4096)], img.data.len())),
                || img.clone(),
            )
            .clone();
        let scale =
            ((ui.available_width() - 8.0) / img.width as f32).clamp(0.25, 3.0).min(360.0 / img.height as f32 * 1.5);
        let resp = super::show_image(ui, &tex, scale, egui::Sense::click());
        let r = resp.rect;
        let px = scale * k as f32;
        let [x, y, w, h] = self.rect;
        for fy in 0..self.frames[1].max(1) {
            for fx in 0..self.frames[0].max(1) {
                let min = r.min + egui::vec2((x + fx * w) as f32 * px, (y + fy * h) as f32 * px);
                let rr = egui::Rect::from_min_size(min, egui::vec2(w as f32 * px, h as f32 * px));
                ui.painter().rect_stroke(
                    rr,
                    0.0,
                    egui::Stroke::new(1.5, Color32::from_rgb(255, 60, 200)),
                    egui::StrokeKind::Inside,
                );
            }
        }
        if let Some(pos) = resp.interact_pointer_pos()
            && resp.clicked()
        {
            let mut nx = ((pos.x - r.left()) / px) as usize;
            let ny = ((pos.y - r.top()) / px) as usize;
            if screen {
                nx &= !7;
            }
            self.rect[0] = nx;
            self.rect[1] = ny;
        }
        match self.cut(src) {
            Ok(list) => {
                let key = hash_of(&list);
                let t = self.import_preview.get(ui.ctx(), "spr-import-preview", key, || strip(&list, 3)).clone();
                let sc = (ui.available_width() / t.size_vec2().x).min(1.0);
                super::show_image(ui, &t, sc, egui::Sense::hover());
                let n = list.len();
                if ui.button(format!("Add {n} sprite{}", if n == 1 { "" } else { "s" })).clicked() {
                    let base = match src {
                        ImportSource::Image(name, _) => {
                            name.rsplit_once('.').map_or(name.as_str(), |(s, _)| s).to_string()
                        }
                        ImportSource::Screen(..) => "screen".into(),
                    };
                    for s in list {
                        requests.push(Request::NewSprite(base.clone(), s));
                    }
                    self.status = format!("Imported {n} sprite{}", if n == 1 { "" } else { "s" });
                }
            }
            Err(e) => {
                ui.label(RichText::new(e).color(ui.visuals().warn_fg_color));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_undo_roll_resize() {
        let mut ed = SpriteEditor::default();
        ed.paint(3, 4, true);
        ed.stroke = None;
        assert!(ed.sprite().pixel(3, 4));
        ed.edit(|s| rolled(s, 1, 0));
        assert!(ed.sprite().pixel(4, 4) && !ed.sprite().pixel(3, 4));
        ed.undo();
        assert!(ed.sprite().pixel(3, 4));
        ed.undo();
        assert!(!ed.sprite().pixel(3, 4));
        ed.redo();
        assert!(ed.sprite().pixel(3, 4));
        // A line stroke has no gaps.
        ed.tool = Tool::Pen;
        ed.paint(0, 0, true);
        ed.paint(10, 5, true);
        ed.stroke = None;
        let n = (0..16).flat_map(|y| (0..16).map(move |x| (x, y))).filter(|&(x, y)| ed.sprite().pixel(x, y)).count();
        assert!(n >= 11, "{n}");
        // Fill, mask, attributes.
        ed.edit(|s| Sprite { data: vec![0; s.data.len()], ..s.clone() });
        ed.tool = Tool::Fill;
        ed.paint(5, 5, true);
        ed.stroke = None;
        assert!(ed.sprite().data.iter().all(|&b| b == 0xFF));
        ed.tool = Tool::Mask;
        ed.paint(1, 1, false);
        ed.stroke = None;
        assert!(!ed.sprite().opaque(1, 1) && ed.sprite().opaque(2, 2));
        ed.tool = Tool::Attr;
        ed.ink = 2;
        ed.paper = 0;
        ed.paint(9, 1, true);
        ed.stroke = None;
        assert_eq!(ed.sprite().attrs.as_ref().unwrap()[1], 2);
        let r = resized(ed.sprite(), 24, 8);
        assert_eq!((r.width, r.height), (24, 8));
        assert!(r.pixel(5, 5) && !r.opaque(1, 1));
        assert_eq!(r.attrs.as_ref().unwrap()[1], 2);
        let img = render(&r, 4);
        assert_eq!((img.width, img.height), (96, 32));
    }

    #[test]
    fn import_frames() {
        // Two 8x8 frames side by side: white squares on black.
        let mut img = Image { width: 16, height: 8, data: vec![0; 16 * 8 * 4] };
        for y in 0..8 {
            for x in 0..16 {
                let on = (x % 8) < 3;
                let v = if on { 255 } else { 0 };
                let i = (y * 16 + x) * 4;
                img.data[i..i + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        let mut ed = SpriteEditor::default();
        ed.set_import_image("sheet.png".into(), img);
        ed.rect = [0, 0, 8, 8];
        ed.frames = [2, 1];
        let src = ed.import.take().unwrap();
        let list = ed.cut(&src).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].data, vec![0xE0; 8]);
        assert_eq!(list[1].data, vec![0xE0; 8]);
        ed.frames = [3, 1];
        assert!(ed.cut(&src).is_err());
    }
}
