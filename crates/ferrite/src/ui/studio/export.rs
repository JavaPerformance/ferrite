//! The export dialog: assembler source or raw bytes for sprites, tiles,
//! fonts and screens, with the byte layout chosen to suit the drawing
//! routine. The source is checked with Ferrite's own assembler.

use egui::RichText;
use zx_gfx::export::{self, AsmOptions, Layout, MaskPlacement, MaskPolarity, Order, Radix};
use zx_gfx::{Font, Screen, Sprite};
use zx_gfx::{TileMap, TileSet};

use super::hash_of;
use crate::ui::Action;
use crate::ui::assembler::Assembler;

/// What to export.
#[allow(clippy::large_enum_variant)]
pub enum ExportSource {
    /// Sprites with their names (one, or all of the editor's).
    Sprites(Vec<(String, Sprite)>),
    Tiles(String, TileSet, TileMap),
    Font(String, Font),
    Screen(String, Screen),
    /// Any data (hi-colour and ULAplus screens).
    Bytes(String, Vec<u8>),
}

impl ExportSource {
    fn name(&self) -> &str {
        match self {
            ExportSource::Sprites(v) if v.len() == 1 => &v[0].0,
            ExportSource::Sprites(_) => "sprites",
            ExportSource::Tiles(n, ..)
            | ExportSource::Font(n, _)
            | ExportSource::Screen(n, _)
            | ExportSource::Bytes(n, _) => n,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            ExportSource::Sprites(v) if v.len() == 1 => "sprite",
            ExportSource::Sprites(_) => "sprites",
            ExportSource::Tiles(..) => "tile set and map",
            ExportSource::Font(..) => "font",
            ExportSource::Screen(..) => "screen",
            ExportSource::Bytes(..) => "data",
        }
    }

    fn has_layout(&self) -> bool {
        matches!(self, ExportSource::Sprites(_) | ExportSource::Tiles(..))
    }
}

struct Output {
    text: String,
    bytes: Vec<u8>,
    /// Second binary (a tile map).
    extra: Option<Vec<u8>>,
    check: String,
    ok: bool,
}

pub struct ExportDialog {
    pub open: bool,
    source: Option<ExportSource>,
    label: String,
    layout: Layout,
    radix: Radix,
    comments: bool,
    one_line_per_row: bool,
    preshift: usize,
    map_flags: bool,
    out: Option<(u64, Output)>,
    status: String,
}

impl Default for ExportDialog {
    fn default() -> Self {
        ExportDialog {
            open: false,
            source: None,
            label: String::new(),
            layout: Layout::PLAIN,
            radix: Radix::BinarySuffix,
            comments: true,
            one_line_per_row: true,
            preshift: 1,
            map_flags: false,
            out: None,
            status: String::new(),
        }
    }
}

fn order_label(o: Order) -> &'static str {
    match o {
        Order::RowMajor => "Row by row",
        Order::ColumnMajor => "Column by column",
        Order::Cells => "8×8 cells",
        Order::ScreenOrder => "Screen-memory order",
        Order::Zigzag => "Zigzag rows",
    }
}

fn mask_label(m: MaskPlacement) -> &'static str {
    match m {
        MaskPlacement::None => "No mask",
        MaskPlacement::Interleaved => "Interleaved mask, data",
        MaskPlacement::InterleavedDataFirst => "Interleaved data, mask",
        MaskPlacement::MaskFirst => "Whole mask first",
        MaskPlacement::MaskAfter => "Whole mask after",
    }
}

fn radix_label(r: Radix) -> &'static str {
    match r {
        Radix::BinarySuffix => "Binary (01011010b)",
        Radix::Binary => "Binary (%01011010)",
        Radix::Hex => "Hex ($5A)",
        Radix::Decimal => "Decimal",
    }
}

impl ExportDialog {
    pub fn show(&mut self, source: ExportSource) {
        self.label = export::label(source.name());
        if matches!(source, ExportSource::Screen(..) | ExportSource::Bytes(..)) {
            self.radix = Radix::Hex;
        }
        if let ExportSource::Sprites(v) = &source
            && v.iter().any(|(_, s)| s.mask.is_some())
            && self.layout.mask == MaskPlacement::None
        {
            self.layout = Layout::MASKED;
        }
        self.source = Some(source);
        self.out = None;
        self.status.clear();
        self.open = true;
    }

    fn options(&self) -> AsmOptions {
        AsmOptions {
            label: self.label.clone(),
            layout: self.layout,
            radix: self.radix,
            per_line: if self.one_line_per_row { 0 } else { 8 },
            comments: self.comments,
        }
    }

    fn generate(&self, src: &ExportSource) -> Output {
        let o = self.options();
        let mut extra = None;
        let (text, bytes, exact) = match src {
            ExportSource::Sprites(list) => {
                let mut text = String::new();
                let mut bytes = Vec::new();
                for (i, (name, s)) in list.iter().enumerate() {
                    let label = if list.len() == 1 {
                        self.label.clone()
                    } else {
                        export::label(&format!("{}_{}", self.label, name))
                    };
                    let o = AsmOptions { label, ..o.clone() };
                    if i > 0 {
                        text.push('\n');
                    }
                    if self.preshift > 1 {
                        text += &export::preshifted_asm(s, self.preshift, &o);
                        bytes.extend(export::preshifted_bytes(s, self.preshift, &self.layout));
                    } else {
                        text += &export::sprite_asm(s, &o);
                        bytes.extend(export::sprite_bytes(s, &self.layout));
                    }
                }
                (text, bytes, self.preshift <= 1)
            }
            ExportSource::Tiles(_, t, m) => {
                let mut text = export::tileset_asm(t, &o);
                let map = export::tilemap_asm(m, &format!("{}_map", self.label), self.radix, self.map_flags);
                let map_bytes = export::tilemap_bytes(m, self.map_flags);
                match (map, map_bytes) {
                    (Ok(a), Ok(b)) => {
                        text += "\n";
                        text += &a;
                        extra = Some(b);
                    }
                    (Err(e), _) | (_, Err(e)) => text += &format!("\n; map not exported: {e:?}\n"),
                }
                let bytes = export::tileset_bytes(t, &self.layout);
                (text, bytes, false)
            }
            ExportSource::Font(_, f) => (export::font_asm(f, &o), f.to_bytes(), true),
            ExportSource::Screen(_, s) => (export::screen_asm(s, &self.label), s.to_scr(), true),
            ExportSource::Bytes(_, b) => (
                export::bytes_asm(&self.label, b, self.radix, 16, Some(&format!("{} bytes", b.len()))),
                b.clone(),
                true,
            ),
        };
        // Check it with Ferrite's assembler.
        let total = bytes.len() + extra.as_ref().map_or(0, |e| e.len());
        let (check, ok) = match z80_asm::assemble(&text) {
            Ok(a) => {
                let mut out = Vec::new();
                for (_, c) in &a.chunks {
                    out.extend_from_slice(c);
                }
                if exact && out != bytes {
                    (format!("assembles to {} bytes, which differ from the binary", out.len()), false)
                } else if exact {
                    (format!("✔ assembles to exactly the binary ({} bytes)", out.len()), true)
                } else {
                    (format!("✔ assembles ({} bytes; binary {total})", out.len()), true)
                }
            }
            Err(e) => (format!("does not assemble: {}", e.first().map(|e| e.to_string()).unwrap_or_default()), false),
        };
        Output { text, bytes, extra, check, ok }
    }

    pub fn title(&self) -> String {
        self.source.as_ref().map_or_else(|| "Export".into(), |s| format!("Export {}", s.kind()))
    }

    /// The Export tab.
    pub fn ui(&mut self, ui: &mut egui::Ui, assembler: &mut Assembler, actions: &mut Vec<Action>) {
        let Some(src) = self.source.take() else {
            ui.label(RichText::new("Nothing to export: use Export in a graphics studio tab.").weak());
            return;
        };
        self.contents(ui, &src, assembler, actions);
        self.source = Some(src);
    }

    fn contents(
        &mut self,
        ui: &mut egui::Ui,
        src: &ExportSource,
        assembler: &mut Assembler,
        actions: &mut Vec<Action>,
    ) {
        egui::Grid::new("export-opts").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
            ui.label("Label");
            ui.text_edit_singleline(&mut self.label);
            ui.end_row();
            if src.has_layout() {
                ui.label("Byte order");
                egui::ComboBox::from_id_salt("exp-order").selected_text(order_label(self.layout.order)).show_ui(
                    ui,
                    |ui| {
                        for o in [Order::RowMajor, Order::ColumnMajor, Order::Cells, Order::ScreenOrder, Order::Zigzag]
                        {
                            ui.selectable_value(&mut self.layout.order, o, order_label(o));
                        }
                    },
                );
                ui.end_row();
                ui.label("Mask");
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("exp-mask").selected_text(mask_label(self.layout.mask)).show_ui(
                        ui,
                        |ui| {
                            for m in [
                                MaskPlacement::None,
                                MaskPlacement::Interleaved,
                                MaskPlacement::InterleavedDataFirst,
                                MaskPlacement::MaskFirst,
                                MaskPlacement::MaskAfter,
                            ] {
                                ui.selectable_value(&mut self.layout.mask, m, mask_label(m));
                            }
                        },
                    );
                    if self.layout.mask != MaskPlacement::None {
                        ui.radio_value(&mut self.layout.polarity, MaskPolarity::And, "AND (1 = transparent)");
                        ui.radio_value(&mut self.layout.polarity, MaskPolarity::Opaque, "1 = opaque");
                    }
                });
                ui.end_row();
                ui.label("Attributes");
                ui.checkbox(&mut self.layout.attrs, "Append the cell attributes");
                ui.end_row();
            }
            if matches!(src, ExportSource::Sprites(_)) {
                ui.label("Pre-shifted");
                ui.horizontal(|ui| {
                    for (n, l) in [(1, "no"), (2, "2 copies"), (4, "4 copies"), (8, "8 copies")] {
                        ui.radio_value(&mut self.preshift, n, l);
                    }
                });
                ui.end_row();
            }
            if matches!(src, ExportSource::Tiles(..)) {
                ui.label("Map");
                ui.checkbox(&mut self.map_flags, "Mirror flags in bits 6-7 (else one index byte per cell)");
                ui.end_row();
            }
            ui.label("Numbers");
            egui::ComboBox::from_id_salt("exp-radix").selected_text(radix_label(self.radix)).show_ui(ui, |ui| {
                for r in [Radix::BinarySuffix, Radix::Binary, Radix::Hex, Radix::Decimal] {
                    ui.selectable_value(&mut self.radix, r, radix_label(r));
                }
            });
            ui.end_row();
            ui.label("Format");
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.comments, "Comments and pictures");
                if src.has_layout() {
                    ui.checkbox(&mut self.one_line_per_row, "One DB per pixel row");
                }
            });
            ui.end_row();
        });
        if self.radix == Radix::Binary {
            ui.label(
                RichText::new(
                    "Note: Ferrite's assembler does not read % right after DB yet; the b suffix works everywhere.",
                )
                .small()
                .color(ui.visuals().warn_fg_color),
            );
        }
        let key = hash_of(&(
            &self.label,
            self.layout,
            self.radix,
            self.comments,
            self.one_line_per_row,
            self.preshift,
            self.map_flags,
            src_key(src),
        ));
        if self.out.as_ref().is_none_or(|(k, _)| *k != key) {
            self.out = Some((key, self.generate(src)));
        }
        let Some((_, out)) = &self.out else { return };
        ui.horizontal(|ui| {
            let c = if out.ok { ui.visuals().text_color() } else { ui.visuals().warn_fg_color };
            ui.label(RichText::new(&out.check).color(c));
            ui.label(RichText::new(format!("· {} lines", out.text.lines().count())).weak());
        });
        let name = export::label(&self.label);
        ui.horizontal_wrapped(|ui| {
            if ui.button("📋 Copy").clicked() {
                ui.ctx().copy_text(out.text.clone());
                self.status = "Copied to the clipboard".into();
            }
            if ui.button("➡ Insert into the assembler").clicked() {
                assembler.insert_text(&out.text);
                self.status = "Appended to the assembler's source".into();
            }
            if ui.button("Use in game…").on_hover_text("Save the exported bytes in the project and give them a game label").clicked() {
                actions.push(Action::UseExportAsset { name: format!("{name}.bin"), data: out.bytes.clone() });
            }
            if ui.button("💾 Save .asm…").clicked() {
                actions.push(Action::SaveBytes { name: format!("{name}.asm"), data: out.text.clone().into_bytes() });
            }
            if ui.button("💾 Save binary…").on_hover_text(format!("{} bytes", out.bytes.len())).clicked() {
                actions.push(Action::SaveBytes { name: format!("{name}.bin"), data: out.bytes.clone() });
            }
            if let Some(map) = &out.extra
                && ui.button("Use tile map in game…").clicked()
            {
                actions.push(Action::UseExportAsset { name: format!("{name}_map.bin"), data: map.clone() });
            }
            if let Some(m) = &out.extra
                && ui.button("💾 Save map binary…").on_hover_text(format!("{} bytes", m.len())).clicked()
            {
                actions.push(Action::SaveBytes { name: format!("{name}_map.bin"), data: m.clone() });
            }
            if !self.status.is_empty() {
                ui.label(RichText::new(&self.status).weak());
            }
        });
        ui.separator();
        egui::ScrollArea::both().auto_shrink([false, false]).max_height(380.0).show(ui, |ui| {
            let mut text = out.text.as_str();
            ui.add(egui::TextEdit::multiline(&mut text).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
        });
    }
}

/// A cheap identity for the source (its content hash).
fn src_key(src: &ExportSource) -> u64 {
    match src {
        ExportSource::Sprites(v) => hash_of(v),
        ExportSource::Tiles(n, t, m) => {
            hash_of(&(n, &t.tiles, t.tile_width, t.tile_height, m.width, m.height, &m.cells))
        }
        ExportSource::Font(n, f) => hash_of(&(n, f.first, &f.glyphs)),
        ExportSource::Screen(n, s) => hash_of(&(n, s)),
        ExportSource::Bytes(n, b) => hash_of(&(n, b)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_assemble() {
        let mut d = ExportDialog::default();
        let mut s = Sprite::from_ascii(&["..####..", ".#....#.", "#.#..#.#", "#......#", ".######."]);
        s.generate_mask(zx_gfx::MaskKind::Outline);
        d.show(ExportSource::Sprites(vec![("ship".into(), s.clone())]));
        let src = d.source.take().unwrap();
        for order in [Order::RowMajor, Order::ColumnMajor, Order::Cells, Order::ScreenOrder, Order::Zigzag] {
            d.layout.order = order;
            let o = d.generate(&src);
            assert!(o.ok, "{order:?}: {}", o.check);
            assert!(o.text.contains("ship:"));
        }
        d.preshift = 8;
        let o = d.generate(&src);
        assert!(o.ok, "{}", o.check);
        let font = zx_gfx::Font::from_bytes(32, &[0x55; 768]);
        for src in [
            ExportSource::Font("font".into(), font),
            ExportSource::Screen("pic".into(), zx_gfx::Screen::default()),
            ExportSource::Bytes("hi".into(), vec![1, 2, 3, 250]),
        ] {
            d.label = "data".into();
            let o = d.generate(&src);
            assert!(o.ok && o.check.contains("exactly"), "{}", o.check);
        }
        let (set, map) =
            zx_gfx::TileSet::from_screen(&zx_gfx::Screen::default(), 16, 16, zx_gfx::Mirroring::Both).unwrap();
        let o = d.generate(&ExportSource::Tiles("t".into(), set, map));
        assert!(o.ok, "{}", o.check);
        assert_eq!(o.extra.as_ref().map(Vec::len), Some(16 * 12));
    }
}
