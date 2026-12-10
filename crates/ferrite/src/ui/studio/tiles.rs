//! Tile cutter: a picture or screen cut into tiles, deduplicated (also
//! mirrored copies), with the tile map that rebuilds it.

use egui::RichText;
use zx_gfx::preview::{self, Backdrop, SpriteView};
use zx_gfx::{ConvertOptions, Dither, Image, Mirroring, Screen, TileMap, TileSet};

use super::{CachedTexture, ExportSource, OpenTarget, Request, hash_of};

#[allow(clippy::large_enum_variant)]
enum Source {
    Image(String, Image),
    Screen(Screen),
}

type Cut = Result<(TileSet, TileMap), String>;

const SHEET_COLUMNS: usize = 16;
const SPACING: usize = 2;

pub struct TileCutter {
    source: Option<Source>,
    tw: usize,
    th: usize,
    mirroring: Mirroring,
    dither: bool,
    /// The cut for a settings key.
    result: Option<(u64, Cut)>,
    selected: Option<usize>,
    scale: usize,
    sheet: CachedTexture,
    map: CachedTexture,
}

impl Default for TileCutter {
    fn default() -> Self {
        TileCutter {
            source: None,
            tw: 16,
            th: 16,
            mirroring: Mirroring::Both,
            dither: false,
            result: None,
            selected: None,
            scale: 2,
            sheet: CachedTexture::default(),
            map: CachedTexture::default(),
        }
    }
}

fn mirroring_label(m: Mirroring) -> &'static str {
    match m {
        Mirroring::None => "No mirroring",
        Mirroring::Horizontal => "Left-right mirrors",
        Mirroring::Vertical => "Up-down mirrors",
        Mirroring::Both => "Both mirrors",
    }
}

impl TileCutter {
    pub fn set_image(&mut self, name: String, img: Image) {
        self.source = Some(Source::Image(name, img));
        self.result = None;
        self.selected = None;
    }

    pub fn set_screen(&mut self, s: Screen) {
        self.source = Some(Source::Screen(s));
        self.result = None;
        self.selected = None;
    }

    fn name(&self) -> String {
        match &self.source {
            Some(Source::Image(n, _)) => n.rsplit_once('.').map_or(n.as_str(), |(s, _)| s).to_string(),
            _ => "tiles".into(),
        }
    }

    fn cut(&mut self) {
        let Some(src) = &self.source else { return };
        let key = hash_of(&(
            self.tw,
            self.th,
            self.mirroring,
            self.dither,
            match src {
                Source::Image(n, i) => hash_of(&(n, i.width, i.height, &i.data)),
                Source::Screen(s) => hash_of(s),
            },
        ));
        if self.result.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let r = match src {
            Source::Image(_, img) => {
                let opts = ConvertOptions {
                    dither: if self.dither { Dither::FloydSteinberg } else { Dither::None },
                    ..ConvertOptions::default()
                };
                TileSet::from_image(img, self.tw, self.th, self.mirroring, &opts)
            }
            Source::Screen(s) => TileSet::from_screen(s, self.tw, self.th, self.mirroring),
        };
        self.result = Some((key, r.map_err(|e| format!("{e:?}"))));
        self.selected = None;
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, requests: &mut Vec<Request>) {
        self.cut();
        if ui.available_width() < 500.0 {
            ui.menu_button("Tile settings", |ui| self.options(ui, requests));
            self.view(ui);
            return;
        }
        egui::Panel::left("tiles-opts").resizable(false).exact_size(250.0).show(ui, |ui| self.options(ui, requests));
        egui::CentralPanel::default_margins().show(ui, |ui| self.view(ui));
    }

    fn options(&mut self, ui: &mut egui::Ui, requests: &mut Vec<Request>) {
        if ui.button("📂 Open picture…").on_hover_text("A level map, a tile sheet or a screen (.scr)").clicked() {
            requests.push(Request::Open(OpenTarget::Tiles));
        }
        match &self.source {
            Some(Source::Image(n, i)) => ui.label(RichText::new(format!("{n}: {} × {}", i.width, i.height)).weak()),
            Some(Source::Screen(_)) => ui.label(RichText::new("The converter's screen").weak()),
            None => ui.label(RichText::new("Open a picture, or use “Cut into tiles” in the converter.").weak()),
        };
        ui.separator();
        ui.label(RichText::new("Tile size").strong());
        for (v, l) in [(0, "width"), (1, "height")] {
            ui.horizontal(|ui| {
                ui.label(l);
                let x = if v == 0 { &mut self.tw } else { &mut self.th };
                for n in [8, 16, 24, 32] {
                    ui.selectable_value(x, n, n.to_string());
                }
            });
        }
        egui::ComboBox::from_id_salt("tiles-mirror")
            .selected_text(mirroring_label(self.mirroring))
            .show_ui(ui, |ui| {
                for m in [Mirroring::None, Mirroring::Horizontal, Mirroring::Vertical, Mirroring::Both] {
                    ui.selectable_value(&mut self.mirroring, m, mirroring_label(m));
                }
            })
            .response
            .on_hover_text("Mirrored copies of a tile count as the same tile (the map flags them)");
        if matches!(self.source, Some(Source::Image(..))) {
            ui.checkbox(&mut self.dither, "Dither (photos; off for pixel art)");
        }
        let Some((_, Ok((set, map)))) = &self.result else {
            if let Some((_, Err(e))) = &self.result {
                ui.label(RichText::new(e).color(ui.visuals().warn_fg_color));
            }
            return;
        };
        ui.separator();
        ui.label(RichText::new("Result").strong());
        let cells = map.width * map.height;
        let unique = set.tiles.len();
        let tile_bytes = zx_gfx::export::tileset_bytes(set, &zx_gfx::export::Layout::PLAIN).len() / unique.max(1);
        egui::Grid::new("tiles-stats").num_columns(2).show(ui, |ui| {
            ui.label("Map");
            ui.label(format!("{} × {} tiles", map.width, map.height));
            ui.end_row();
            ui.label("Unique tiles");
            ui.label(format!("{unique} of {cells}"));
            ui.end_row();
            ui.label("Saved");
            ui.label(format!("{:.0} %", 100.0 * (1.0 - unique as f32 / cells.max(1) as f32)));
            ui.end_row();
            ui.label("Tiles");
            ui.label(format!("{} bytes ({tile_bytes} each)", unique * tile_bytes));
            ui.end_row();
            ui.label("Map data");
            ui.label(format!("{cells} bytes"));
            ui.end_row();
            ui.label("Whole picture");
            ui.label(format!("{} bytes as tiles+map", unique * tile_bytes + cells));
            ui.end_row();
        });
        if unique > 256 {
            ui.label(
                RichText::new("More than 256 tiles: the map needs 2-byte indices.").color(ui.visuals().warn_fg_color),
            );
        } else if unique > 64 {
            ui.label(RichText::new("More than 64 tiles: no room for mirror flags in a map byte.").small().weak());
        }
        ui.separator();
        let name = self.name();
        if ui.button("📝 Export tiles and map…").clicked() {
            requests.push(Request::Export(ExportSource::Tiles(name.clone(), set.clone(), map.clone())));
        }
        if let Some(i) = self.selected
            && let Some(t) = set.tiles.get(i)
            && ui.button(format!("👾 Edit tile {i} as a sprite")).clicked()
        {
            requests.push(Request::NewSprite(format!("{name}_{i}"), t.clone()));
        }
    }

    fn view(&mut self, ui: &mut egui::Ui) {
        let Some((key, Ok((set, map)))) = &self.result else { return };
        ui.horizontal(|ui| {
            ui.label("Zoom");
            for s in 1..=4 {
                ui.selectable_value(&mut self.scale, s, format!("{s}×"));
            }
            ui.label(RichText::new("Click a tile to see where the map uses it.").weak());
        });
        let v = SpriteView {
            scale: self.scale,
            attributes: true,
            transparent: Backdrop::Colour([40, 40, 40, 255]),
            grid: None,
            ..SpriteView::default()
        };
        let ctx = ui.ctx().clone();
        let sheet = self
            .sheet
            .get(&ctx, "tiles-sheet", hash_of(&(key, self.scale)), || preview::tileset(set, SHEET_COLUMNS, SPACING, &v))
            .clone();
        let sel = self.selected;
        let map_img = || {
            let img = preview::tilemap(map, set, &SpriteView { grid: Some([255, 255, 255, 50]), ..v });
            let Some(sel) = sel else { return img };
            let (tw, th) = (set.tile_width * v.scale, set.tile_height * v.scale);
            let mut img = img;
            for ty in 0..map.height {
                for tx in 0..map.width {
                    if map.get(tx, ty).index as usize == sel {
                        for y in 0..th {
                            for x in 0..tw {
                                if x < 2 || y < 2 || x + 2 >= tw || y + 2 >= th {
                                    img.blend(tx * tw + x, ty * th + y, [255, 0, 200, 230]);
                                }
                            }
                        }
                    }
                }
            }
            img
        };
        let map_tex = self.map.get(&ctx, "tiles-map", hash_of(&(key, self.scale, sel)), map_img).clone();
        let ppp = ui.ctx().pixels_per_point();
        let mut clicked = None;
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            ui.label(RichText::new(format!("Tile set ({} tiles)", set.tiles.len())).strong());
            let r = super::show_image(ui, &sheet, 1.0 / ppp, egui::Sense::click());
            if r.clicked()
                && let Some(p) = r.interact_pointer_pos()
            {
                let px = (p - r.rect.min) * ppp / v.scale as f32;
                let (cx, cy) =
                    ((px.x as usize) / (set.tile_width + SPACING), (px.y as usize) / (set.tile_height + SPACING));
                let cols = SHEET_COLUMNS.min(set.tiles.len().max(1));
                let i = cy * cols + cx;
                if cx < cols && i < set.tiles.len() {
                    clicked = Some(i);
                }
            }
            ui.add_space(8.0);
            ui.label(RichText::new("Rebuilt from the tiles").strong());
            super::show_image(ui, &map_tex, 1.0 / ppp, egui::Sense::hover());
        });
        if let Some(i) = clicked {
            self.selected = if self.selected == Some(i) { None } else { Some(i) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_a_screen() {
        // A screen of one repeated 16x16 pattern plus its mirror image.
        let mut s = Screen::default();
        for y in 0..192 {
            for x in 0..256 {
                let (tx, lx, ly) = (x / 16, x % 16, y % 16);
                let on = if tx % 2 == 0 { lx < ly } else { 15 - lx < ly };
                s.set_pixel(x, y, on);
            }
        }
        let mut t = TileCutter::default();
        t.set_screen(s);
        t.mirroring = Mirroring::Horizontal;
        t.cut();
        let Some((_, Ok((set, map)))) = &t.result else {
            panic!("{:?}", t.result.as_ref().map(|r| r.1.as_ref().err()))
        };
        assert_eq!((map.width, map.height), (16, 12));
        assert_eq!(set.tiles.len(), 1, "mirrors deduplicated");
        t.mirroring = Mirroring::None;
        t.cut();
        let Some((_, Ok((set, _)))) = &t.result else { panic!() };
        assert_eq!(set.tiles.len(), 2);
    }
}
