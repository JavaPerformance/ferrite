//! U5.1's pixel editor in the common frame: the canvas on tiles, glyphs
//! and screens (tools, colours, wrap), undo and the History's visual
//! diffs, the converter's worker, the loading preview, the views drawn
//! headless and a scripted run through the harness. The demo file is
//! original art made by crates/zx-assets/tests/fixtures/pixel/make-demo.py.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use zx_assets::model::Item;
use zx_assets::{Op, Px, text};

use super::canvas::{self, Transform};
use super::pixel::{self, Pixel, View};
use super::*;
use crate::config::{TabId, UiMode};
use crate::script::Harness;

fn demo_text() -> String {
    std::fs::read_to_string(format!("{}/../zx-assets/tests/fixtures/pixel/u51.zxa", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// A scratch project with the demo file, removed when dropped (a failing
/// test too).
struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Project {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

fn project(name: &str) -> Project {
    let d = std::env::temp_dir().join(format!("ferrite-u51-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("gfx")).unwrap();
    std::fs::write(d.join("gfx/u51.zxa"), demo_text()).unwrap();
    Project(d)
}

fn session() -> Session {
    let mut s = Session::default();
    s.set_doc(text::parse(&demo_text()).unwrap());
    s
}

#[test]
fn the_demo_file_reads_and_writes_back() {
    let t = demo_text();
    let d = text::parse(&t).unwrap();
    assert_eq!(d.to_text(), t, "unchanged, written byte for byte");
    let Some(Item::Tiles(w)) = d.get("walls") else { panic!() };
    assert_eq!(w.tiles.len(), 6);
    assert_eq!(zx_assets::pixel::tile_duplicates(w, true).len(), 3, "mirrored brick, repeated grass, upside-down stone");
}

#[test]
fn the_canvas_paints_tiles_glyphs_and_screens() {
    let mut s = session();
    let before = s.doc.clone();
    let mut st = canvas::CanvasState::default();
    // Tile 4 of the set: the canvas sees an 8x8 picture with its colours.
    s.select("walls");
    s.layer = 4;
    s.fix_selection();
    let (img, layer, plane) = canvas::view(&s).unwrap();
    assert_eq!((img.width(), img.height(), layer, plane), (8, 8, 0, 4));
    assert_eq!(img.attrs.as_ref().map(|a| a.bytes.clone()), Some(vec![0x07]));
    canvas::transform(&mut st, &mut s, Transform::Wrap(1, 0));
    assert_eq!(s.undo.undo_label(), Some("Shift with wrap"));
    let Some(Item::Tiles(w)) = s.doc.get("walls") else { panic!() };
    assert_eq!(w.tiles[4].sprite.data[0], before_tile(&before, 4)[0].rotate_right(1));
    // A glyph: 'F' (code 70) flipped.
    s.select("title");
    s.layer = 70 - 32;
    let (g, _, p) = canvas::view(&s).unwrap();
    assert_eq!((g.width(), p), (8, 38));
    canvas::transform(&mut st, &mut s, Transform::FlipH);
    assert_eq!(s.undo.undo_label(), Some("Flip horizontally"));
    // The screen: a stroke of pixels, then colours.
    s.select("loading");
    let (sc, _, p) = canvas::view(&s).unwrap();
    assert_eq!((sc.width(), sc.height(), p), (256, 192, 0));
    assert_eq!(sc.attrs.as_ref().unwrap().cell_h, 8);
    s.stroke("Draw", Op::Paint { item: "loading".into(), plane: 0, pixels: vec![Px { x: 5, y: 5, ink: true, opaque: true }] });
    s.stroke("Draw", Op::Paint { item: "loading".into(), plane: 0, pixels: vec![Px { x: 6, y: 5, ink: true, opaque: true }] });
    s.end_stroke();
    let op = zx_assets::pixel::attr_op(&s.doc, "loading", 0, &[(0, 0)], st.attr, 8, 0x38).unwrap();
    assert!(s.apply("Colour", op));
    let Some(Item::Screen(scr)) = s.doc.get("loading") else { panic!() };
    assert_eq!(scr.bitmap.attrs[0] & 0x3F, (7 << 3) | 2, "ink red, paper white");
    // Every step undone: the file as it was.
    assert_eq!(s.undo.done().len(), 4);
    while s.undo.can_undo() {
        s.undo();
    }
    assert_eq!(s.doc, before);
    while s.undo.can_redo() {
        s.redo();
    }
    // The History shows each step before and after.
    for k in 0..4 {
        let pic = step_picture(&s, k).expect("a picture");
        assert!(pic.width > pic.height, "step {k}: before and after side by side");
    }
}

fn before_tile(d: &zx_assets::Document, i: usize) -> Vec<u8> {
    let Some(Item::Tiles(w)) = d.get("walls") else { panic!() };
    w.tiles[i].sprite.data.clone()
}

#[test]
fn the_converter_runs_on_a_worker_in_bounded_time() {
    let mut p = Pixel::default();
    // A big generated picture (gradient and a disc).
    let (w, h) = (3000, 2000);
    let mut img = zx_gfx::Image::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let inside = (x as i64 - 1500).pow(2) + (y as i64 - 900).pow(2) < 400 * 400;
            let c = if inside { [250, 220, 40, 255] } else { [(x * 255 / w) as u8, 60, (y * 255 / h) as u8, 255] };
            img.set(x, y, c);
        }
    }
    let t0 = Instant::now();
    p.convert_picture("big.png", img);
    let ctx = egui::Context::default();
    // The view asks for the conversion; the UI is not blocked meanwhile.
    let mut s = session();
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))), ..Default::default() };
    let mut cs = canvas::CanvasState::default();
    let mut out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            p.central(ui, &mut s, &mut cs);
        });
    });
    out.textures_delta.clear();
    p.conv.wait();
    let r = p.conv.result.clone().expect("converted");
    assert!(t0.elapsed() < Duration::from_secs(60), "{:?}", t0.elapsed());
    assert_eq!(r.methods.len(), 768);
    assert_eq!(zx_assets::pixel::clash_cells(&r.screen, zx_assets::Target::Zx48), 0);
    assert_eq!(p.conv.clash, 0, "the status line's count");
    assert_eq!(p.view, View::Convert);
}

#[test]
fn the_pixel_views_draw() {
    let dir = project("draws");
    let mut host = Host::default();
    host.session.set_project(Some(&dir));
    host.open(&dir.join("gfx/u51.zxa"));
    std::fs::copy(format!("{}/../zx-assets/tests/fixtures/pixel/sunset.png", env!("CARGO_MANIFEST_DIR")), dir.join("gfx/sunset.png")).unwrap();
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let env = Env { project: Some(&dir), snapshot: None, live_reads: &|_| false };
    let frame = |host: &mut Host, w: f32| {
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, 900.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            host.update(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| host.ui(ui, &env));
        });
        assert!(!out.shapes.is_empty());
        out.textures_delta.clear();
    };
    host.canvas.view.clash = true;
    for item in ["robot_a", "walls", "title", "loading"] {
        host.session.select(item);
        for w in [1600.0, 700.0] {
            frame(&mut host, w);
            frame(&mut host, w);
        }
    }
    // The loading preview and the converter (opened from any editor).
    host.session.select("loading");
    host.session.open_converter = true;
    frame(&mut host, 1600.0);
    let img = crate::imageio::decode(&std::fs::read(dir.join("gfx/sunset.png")).unwrap()).unwrap();
    host.convert_picture("gfx/sunset.png", img);
    for _ in 0..3 {
        frame(&mut host, 1600.0);
    }
    let mut icons: String = canvas::Tool::ALL.iter().map(|t| t.icon()).collect();
    icons += "←→↑↓📼🖼➕⎘🗑💾▶⏸⏮✖✂📝📂";
    let missing: String = ctx.fonts_mut(|f| icons.chars().filter(|&c| !f.has_glyph(&egui::FontId::proportional(13.5), c)).collect());
    assert!(missing.is_empty(), "not in the fonts: {missing}");
}

/// The studio tab in the harness: pick the tile set, draw on a tile,
/// colour a cell with the colour tool, undo both; the loading preview's
/// jumps and its line order in words.
#[test]
fn scripted_pixel_editing() {
    let dir = project("script");
    let mut h = Harness::new(UiMode::Studio);
    h.ui.studio.open_asset(&dir.join("gfx/u51.zxa"));
    h.ui.open_tab(TabId::Studio);
    h.cfg.ui.layout.left.expanded = false;
    h.cfg.ui.layout.bottom.size = 760.0;
    let failures = h.run("wait 5\nexpect text \"Animation editor\"\nexpect text \"Mask and pre-shifts\"\nclick \"walls\"\nwait 3\nexpect text \"Pixel editor\"\nexpect text \"Duplicates (3)\"\n", 300);
    assert!(failures.is_empty(), "{failures:?}");
    // The tile grid is painted (no text to click): pick tile 4 as a click there does.
    h.ui.studio.gfx.session.layer = 4;
    let _ = h.run("wait 2\n", 10);
    assert_eq!(h.ui.studio.gfx.session.layer, 4);
    let before = h.ui.studio.gfx.session.doc.clone();
    let r = h.ui.studio.gfx.canvas.rect;
    assert!(r.width() > 50.0, "{r:?}");
    let c = r.center();
    let script = format!("click {x},{y}\nwait 3\nkey A\nwait 1\nclick {x},{y}\nwait 3\n", x = c.x as i32, y = c.y as i32);
    let failures = h.run(&script, 100);
    assert!(failures.is_empty(), "{failures:?}");
    let s = &h.ui.studio.gfx.session;
    let labels: Vec<&str> = s.undo.done().iter().map(|st| st.label.as_str()).collect();
    assert_eq!(labels, vec!["Draw", "Colour"], "{:?}", s.status);
    assert_ne!(s.doc, before);
    let failures = h.run("key Ctrl+Z\nwait 2\nkey Ctrl+Z\nwait 2\n", 50);
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(h.ui.studio.gfx.session.doc, before);
    // The loading preview.
    let failures = h.run(
        "wait 2\nclick \"loading\"\nwait 3\nclick \"📼 Loading preview\"\nwait 3\nclick \"middle third\"\nwait 3\nexpect text \"bitmap: third 2\"\nclick \"colours\"\nwait 3\nexpect text \"attributes: character row 1 of 24\"\n",
        200,
    );
    assert!(failures.is_empty(), "{failures:?}");
    // The screen cut into tiles: a new tile set, selected, one undo step.
    let failures = h.run("wait 2\nclick \"✂ Cut into 8×8 tiles\"\nwait 3\nexpect text \"loading_tiles\"\n", 50);
    assert!(failures.is_empty(), "{failures:?}");
    let s = &h.ui.studio.gfx.session;
    assert_eq!(s.selected.as_deref(), Some("loading_tiles"));
    assert_eq!(s.undo.undo_label(), Some("Cut loading into tiles"));
    // Its export: the studio's export dialog opens on it.
    assert!(!*h.ui.studio.export_open());
    // The Graphics workspace already gives the editor the full window height.
    let failures = h.run("wait 2\nclick \"📝 Export…\"\nwait 3\n", 50);
    assert!(failures.is_empty(), "{failures:?}");
    assert!(*h.ui.studio.export_open());
    assert!(h.ui.studio.export_title().contains("tile set"), "{}", h.ui.studio.export_title());
}

#[test]
fn font_files() {
    let rom: Vec<u8> = (0..768).map(|i| (i * 7 % 256) as u8).collect();
    let f = pixel::font_from_file(&rom).unwrap();
    assert_eq!((f.first, f.glyphs.len()), (32, 96));
    assert_eq!(f.glyphs[1].to_vec(), rom[8..16].to_vec());
    assert!(pixel::font_from_file(&[0; 5]).is_err());
    assert_eq!(pixel::font_from_file(&[0; 64]).unwrap().glyphs.len(), 8);
}

#[test]
fn every_kind_goes_to_the_export_dialog() {
    use crate::ui::studio::ExportSource as E;
    let s = session();
    let src = |n: &str| pixel::export_source(&s.doc, s.doc.get(n).unwrap()).expect(n);
    assert!(matches!(src("robot_a"), E::Sprites(v) if v.len() == 1 && v[0].1.mask.is_some()));
    assert!(matches!(src("walk"), E::Sprites(v) if v.len() == 3));
    assert!(matches!(src("walls"), E::Tiles(_, t, m) if t.tiles.len() == 6 && m.cells.len() == 6));
    assert!(matches!(src("title"), E::Font(_, f) if f.glyphs.len() == 96));
    let E::Screen(_, scr) = src("loading") else { panic!("a SCREEN$") };
    let Some(Item::Screen(sc)) = s.doc.get("loading") else { panic!() };
    assert_eq!(scr.to_scr().to_vec(), zx_assets::pixel::screen_to_bytes(sc).unwrap());
}
