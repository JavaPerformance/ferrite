//! The common frame's tests: the session (undo, strokes, reload as an
//! undo step, save and export), the canvas's tools and transforms, the
//! Animation editor (K3's tests, moved here), the frame drawn headless,
//! and scripted UI runs through the U1-13 harness.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use zx_assets::model::{ImageItem, Item};
use zx_assets::{Op, Px, text};
use zx_gfx::Sprite;
use zx_gfx::anim::{Geom, Step};

use super::animation::{Animation, fold, ink_box};
use super::canvas::{self, CanvasState, Sel, Transform};
use super::*;
use crate::config::{TabId, UiMode};
use crate::script::Harness;

fn swarm() -> String {
    std::fs::read_to_string(format!("{}/../../games/swarm/gfx/swarm.anim", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// A project folder with Swarm's file in gfx/.
fn project(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ferrite-gfx-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("gfx")).unwrap();
    std::fs::write(d.join("gfx/swarm.anim"), swarm()).unwrap();
    d
}

fn session() -> Session {
    let mut s = Session::default();
    s.set_doc(text::parse(&swarm()).unwrap());
    s
}

fn px(x: u16, y: u16, ink: bool) -> Px {
    Px { x, y, ink, opaque: true }
}

/// K3's edits_round_trip, on the core: a stroke is one step, the mirror
/// follows, undo and redo are exact, the text reads back the same,
/// renames follow into steps and mirrors.
#[test]
fn strokes_undo_and_round_trip() {
    let mut s = session();
    let before = s.doc.clone();
    assert!(!s.dirty());
    s.select("hornet_r_a");
    for x in 0..4 {
        s.stroke("Draw", Op::Paint { item: "hornet_r_a".into(), plane: 0, pixels: vec![px(x, 9, true)] });
    }
    assert!(s.dirty(), "a stroke in progress is unsaved");
    s.end_stroke();
    assert_eq!(s.undo.done().len(), 1, "one stroke, one step");
    assert_eq!(s.undo.undo_label(), Some("Draw"));
    let after = s.doc.clone();
    assert_ne!(after, before);
    let src = s.doc.image("hornet_r_a").unwrap().base().clone();
    assert_eq!(s.doc.image("hornet_l_a").unwrap().base(), &src.flip_h(), "the mirror follows");
    assert_eq!(text::parse(&s.doc.to_text()).unwrap(), s.doc, "the text reads back the same");
    // Only the changed rows of the file change.
    let changed = swarm().lines().zip(s.doc.to_text().lines()).filter(|(a, b)| a != b).count();
    assert!((1..=2).contains(&changed), "{changed} lines changed");
    s.undo();
    assert_eq!(s.doc, before);
    assert!(!s.dirty());
    s.redo();
    assert_eq!(s.doc, after);
    assert!(s.apply("Rename", Op::Rename { from: "hornet_r_a".into(), to: "hornet_x".into() }));
    assert!(s.doc.check().is_ok());
    assert!(s.doc.anims().any(|a| a.steps.iter().any(|st| matches!(st, Step::Show(n, _) if n == "hornet_x"))));
    assert_eq!(s.doc.image("hornet_l_a").unwrap().mirror_of.as_deref(), Some("hornet_x"));
    // A refused change says why and records nothing.
    let n = s.undo.done().len();
    assert!(!s.apply("Delete", Op::Remove { name: "mite_a".into() }));
    assert_eq!(s.undo.done().len(), n);
    assert!(s.status.as_ref().is_some_and(|(st, t)| *st == Status::Error && t.contains("used")), "{:?}", s.status);
}

/// An accepted AI change written to the file comes in as one undo step
/// named after it; with unsaved edits the studio asks instead.
#[test]
fn a_change_on_disk_is_one_undo_step() {
    let dir = project("reload");
    let path = dir.join("gfx/swarm.anim");
    let mut s = Session::default();
    s.set_project(Some(&dir));
    s.open(&path).unwrap();
    let before = s.doc.clone();
    // What gfx_propose writes when the user accepts (the designer's card).
    let changed = swarm().replace("|   ##.#..#.##   |", "|   ##.####.##   |");
    assert_ne!(changed, swarm());
    std::fs::write(&path, &changed).unwrap();
    std::fs::create_dir_all(dir.join(".ferrite")).unwrap();
    std::fs::write(dir.join(zx_assets::proposal::LAST_CHANGE), "gfx/swarm.anim\nfrown on mite_a\n").unwrap();
    s.stamp = None;
    s.checked = Instant::now() - Duration::from_secs(5);
    s.poll();
    assert_eq!(s.undo.undo_label(), Some("AI: frown on mite_a"));
    assert!(s.undo.done()[0].ai);
    assert!(!s.dirty(), "the document is the file");
    assert_eq!(s.doc, text::parse(&changed).unwrap());
    s.undo();
    assert_eq!(s.doc, before, "Undo takes the AI's change back");
    assert!(s.dirty());
    // Unsaved edits: a change on disk is not read in.
    let mine = s.doc.clone();
    std::fs::write(&path, swarm()).unwrap();
    s.stamp = None;
    s.checked = Instant::now() - Duration::from_secs(5);
    s.poll();
    assert!(s.changed_on_disk);
    assert_eq!(s.doc, mine);
    // Revert reads the file as one step.
    std::fs::write(&path, &changed).unwrap();
    s.revert();
    assert_eq!(s.undo.undo_label(), Some("Revert to the file on disk"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Save writes the file and, with an export path, the assembler (what a
/// running game's live reload picks up); a new .anim is format 1.
#[test]
fn save_writes_the_file_and_its_export() {
    let dir = project("save");
    let mut s = Session::default();
    s.set_project(Some(&dir));
    s.open(&dir.join("gfx/swarm.anim")).unwrap();
    let e = zx_assets::Export { path: "gen/swarm_gfx.asm".into(), prefix: "gfx_".into() };
    assert!(s.apply("File settings", Op::Meta { target: None, export: Some(e), bank: None }));
    s.save().unwrap();
    let path = dir.join("gen/swarm_gfx.asm");
    let previous_export = std::fs::read_to_string(&path).unwrap();
    let old = s.doc.image("hornet_r_a").unwrap().base().clone();
    s.stroke("Draw", Op::Paint { item: "hornet_r_a".into(), plane: 0, pixels: (0..4).map(|x| px(x, 9, true)).collect() });
    s.end_stroke();
    assert_ne!(s.doc.image("hornet_r_a").unwrap().base(), &old);
    assert!(s.dirty());
    s.save().unwrap();
    assert!(!s.dirty());
    let asm = std::fs::read_to_string(path).unwrap();
    assert!(asm.contains("gfx_hornet_r_a"));
    assert_ne!(asm, previous_export, "the pixel stroke changes the exported assembler");
    assert!(asm.contains("gfx_mite_a"), "{}", &asm[..200.min(asm.len())]);
    let back = text::parse(&std::fs::read_to_string(dir.join("gfx/swarm.anim")).unwrap()).unwrap();
    assert_eq!(back.written_format(), 2, "file settings need format 2");
    assert_eq!(zx_assets::model::Document { format: s.doc.format, ..back }, s.doc);

    // Quitting asks about an unsaved file; Save all saves it.
    let mut host = Host::default();
    host.session.set_project(Some(&dir));
    host.open(&dir.join("gfx/swarm.anim"));
    assert_eq!(host.unsaved(), None);
    assert!(host.session.apply("Rename", Op::Rename { from: "keeper".into(), to: "guard".into() }));
    assert_eq!(host.unsaved().as_deref(), Some("gfx/swarm.anim"));
    assert!(host.save_now());
    assert_eq!(host.unsaved(), None);

    let mut n = Session::default();
    n.set_project(Some(&dir));
    n.new_file(&dir.join("gfx/hero.anim")).unwrap();
    let t = std::fs::read_to_string(dir.join("gfx/hero.anim")).unwrap();
    assert!(zx_gfx::anim::AnimFile::parse(&t).is_ok(), "K3's reader reads a new .anim:\n{t}");
    assert_eq!(n.selected.as_deref(), Some("frame0"));
    assert!(n.new_file(&dir.join("gfx/hero.anim")).is_err(), "never over a file");
    assert_eq!(project_files(&dir).len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn close_project_keeps_the_graphics_file_and_detaches_its_exports() {
    let first = project("close-project");
    let next = project("next-project");
    let mut studio = crate::ui::studio::GraphicsStudio::default();
    let asset = first.join("gfx/swarm.anim");
    let export = "gen/swarm.asm";
    let session = &mut studio.gfx.session;
    session.set_project(Some(&first));
    session.open(&asset).unwrap();
    let settings = zx_assets::Export { path: export.into(), prefix: "gfx_".into() };
    assert!(session.apply("File settings", Op::Meta { target: None, export: Some(settings), bank: None }));

    let clash = &mut studio.gfx.clash;
    clash.set_project(Some(&first));
    let plan = zx_assets::clash::Plan { field_paper: 3, ..clash.plan.clone() };
    clash.apply("Change paper", plan);
    let colour_file = first.join(zx_assets::clash::PLAN_FILE);
    assert_eq!(clash.dirty_path().as_deref(), Some(colour_file.as_path()));

    studio.project_closed(); // The user discarded the colour plan.
    assert!(!colour_file.exists());
    assert!(studio.gfx.clash.dirty_path().is_none());
    assert_eq!(studio.gfx.clash.plan, zx_assets::clash::Plan::default());
    let session = &mut studio.gfx.session;
    assert!(session.project().is_none());
    assert!(session.dirty());
    assert_eq!(session.undo.undo_label(), Some("File settings"));
    assert_eq!(session.path.as_deref(), Some(asset.as_path()));
    session.set_project(Some(&next));
    session.save().unwrap();
    assert!(!first.join(export).exists());
    assert!(!next.join(export).exists());
    assert_eq!(text::parse(&std::fs::read_to_string(asset).unwrap()).unwrap().export, session.doc.export);
    session.set_project(Some(&first.join("gfx/..")));
    session.save().unwrap();
    assert!(first.join(export).is_file());
    std::fs::remove_dir_all(first).unwrap();
    std::fs::remove_dir_all(next).unwrap();
}

#[test]
fn drawing_helpers() {
    assert_eq!(canvas::line((0, 0), (3, 1)), vec![(0, 0), (1, 0), (2, 1), (3, 1)]);
    assert_eq!(canvas::line((2, 2), (2, 2)), vec![(2, 2)]);
    let r = canvas::shape((0, 0), (3, 2), false);
    assert_eq!(r.len(), 10, "the outline of 4x3");
    let e = canvas::shape((0, 0), (8, 4), true);
    assert!(e.contains(&(0, 2)) && e.contains(&(8, 2)) && e.contains(&(4, 0)) && e.contains(&(4, 4)));
    assert!(!e.contains(&(4, 2)), "an outline");
    // Flood: the paper inside a ring of ink.
    let img = ImageItem::from_sprite("r", Sprite::from_ascii(&["#####", "#...#", "#...#", "#####"]), false);
    let f = canvas::flood(&img, 0, 2, 1);
    assert_eq!(f.len(), 6);
    // Outline images have ink only: paper and transparent both clear it.
    let o = ImageItem::new("o", 8, 8);
    assert_eq!(canvas::value_of(&o, canvas::Paint::Clear), (false, true));
    assert_eq!(canvas::value_of(&img, canvas::Paint::Clear), (false, false));
}

#[test]
fn transforms() {
    let img = ImageItem::from_sprite("t", Sprite::from_ascii(&["##..", "#...", "....", "...."]), false);
    let all = Sel { x: 0, y: 0, w: 4, h: 4 };
    let f = canvas::transformed(&img, 0, all, Transform::FlipH).unwrap();
    assert_eq!(f.to_ascii(), vec!["..##", "...#", "....", "...."]);
    let r = canvas::transformed(&img, 0, all, Transform::Rotate).unwrap();
    assert_eq!(r.to_ascii(), vec!["..##", "...#", "....", "...."], "clockwise");
    assert!(canvas::transformed(&img, 0, Sel { x: 0, y: 0, w: 4, h: 2 }, Transform::Rotate).is_none(), "square only");
    let m = canvas::transformed(&img, 0, Sel { x: 0, y: 0, w: 2, h: 2 }, Transform::Shift(1, 2)).unwrap();
    assert_eq!(m.to_ascii(), vec!["....", "....", ".##.", ".#.."]);

    // Through the session: one named step each, undoable; the selection
    // moves with a shift.
    let mut s = session();
    s.select("mite_a");
    let before = s.doc.clone();
    let mut st = CanvasState::default();
    st.selection = Some(Sel { x: 0, y: 0, w: 8, h: 8 });
    canvas::transform(&mut st, &mut s, Transform::FlipH);
    assert_eq!(s.undo.undo_label(), Some("Flip horizontally"));
    canvas::transform(&mut st, &mut s, Transform::Shift(2, 0));
    assert_eq!(st.selection, Some(Sel { x: 2, y: 0, w: 8, h: 8 }));
    s.undo();
    s.undo();
    assert_eq!(s.doc, before);
    // A mirror is not edited.
    s.select("hornet_l_a");
    canvas::transform(&mut st, &mut s, Transform::FlipV);
    assert_eq!(s.doc, before);
}

/// K3's tests, moved.
#[test]
fn preview_time_folds_into_the_loop() {
    let a = zx_assets::AnimItem::new("a", vec![Step::Show("x".into(), 5), Step::Show("y".into(), 3), Step::Show("z".into(), 2), Step::Goto(1)]);
    assert_eq!(fold(&a, 4), 4);
    assert_eq!(fold(&a, 10), 5);
    assert_eq!(fold(&a, 1_000_003), 5 + (1_000_003 - 5) % 5);
    assert_eq!(a.image_at(fold(&a, 1_000_000)), a.image_at(5));
    let once = zx_assets::AnimItem::new("b", vec![Step::Show("x".into(), 5), Step::Hide]);
    assert_eq!(fold(&once, 99), 99);
}

#[test]
fn fit_box_round_the_ink() {
    let img = ImageItem::from_sprite("i", Sprite::from_ascii(&["....", ".##.", ".#..", "...."]), false);
    let g = ink_box(&img, Geom { hot_x: 2, hot_y: 2, ..Geom::default() });
    assert_eq!((g.box_x, g.box_y, g.box_w, g.box_h), (-1, -1, 2, 2));
}

/// The onion skin: the frames before and after in the animation, round
/// its loop; `,` `.` walk the frames; Insert adds one after the selected.
#[test]
fn frames_onion_and_new_frame() {
    let mut s = session();
    let mut a = Animation::default();
    s.select("hornet_r_b");
    a.fix(&mut s);
    assert_eq!(s.context.as_deref(), Some("hornet_right"));
    assert_eq!(a.onion(&s, 3), (vec!["hornet_r_a".to_string()], vec!["hornet_r_a".to_string()]));
    a.step_frame(&mut s, 1);
    assert_eq!(s.selected.as_deref(), Some("hornet_r_a"), "next, round the loop");
    a.step_frame(&mut s, -1);
    assert_eq!(s.selected.as_deref(), Some("hornet_r_b"));
    // Selecting an animation edits its first frame.
    s.select("warden_walk");
    a.fix(&mut s);
    assert_eq!(s.selected.as_deref(), Some("warden_a"));
    assert_eq!(s.context.as_deref(), Some("warden_walk"));
    // Insert: a copy after it, shown after it; the loop still goes to the start.
    a.new_frame(&mut s);
    assert_eq!(s.undo.undo_label(), Some("New frame warden_a2"));
    assert_eq!(s.selected.as_deref(), Some("warden_a2"));
    let w = s.doc.anim("warden_walk").unwrap();
    assert_eq!(w.steps, vec![Step::Show("warden_a".into(), 8), Step::Show("warden_a2".into(), 8), Step::Show("warden_b".into(), 8), Step::Goto(0)]);
    assert!(s.doc.check().is_ok());
    s.undo();
    assert!(s.doc.image("warden_a2").is_none());
    assert_eq!(s.doc.anim("warden_walk").unwrap().steps.len(), 3);
}

/// The checks and the cost bar's numbers for a frame.
#[test]
fn checks_and_costs() {
    let mut s = session();
    s.select("mite_a");
    s.context = Some("mite_flap".into());
    let mut c = checks::Checks::default();
    let found = c.run(&s).to_vec();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].0, "mite_a");
    assert!(found[1].1.scores.frame_change > 0.0, "mite_flap's frames differ");
    let mut bar = costbar::CostBar::default();
    let r = zx_assets::cost::item_cost(&s.doc, s.selected_item().unwrap(), s.target, &s.style, zx_assets::cost::KitCosts::builtin());
    if bar.zx0(&r.data).is_none() {
        bar.settle();
    }
    let n = bar.zx0(&r.data).expect("packed on the worker");
    assert!(n > 0 && n < r.bytes, "ZX0 {n} of {}", r.bytes);
    assert_eq!(n, zx_assets::cost::zx0_size(&r.data));
}

/// Grab: a cell-aligned region of the machine's screen comes in with its
/// colours, as one undo step.
#[test]
fn grab_from_the_screen() {
    let mut scr = zx_gfx::Screen::filled(zx_gfx::Attr::new(7, 0, false, false));
    scr.set_attr(1, 1, zx_gfx::Attr::new(2, 1, true, false));
    scr.set_byte(1, 8, 0xF0);
    let mut s = session();
    let mut g = grab::Grab::default();
    (g.x, g.y, g.w, g.h, g.name) = (9, 9, 3, 3, "ship".into());
    assert_eq!(g.region(), (8, 8, 8, 8), "snapped to the cell");
    g.take(&mut s, &scr.to_scr()).unwrap();
    assert_eq!(s.selected.as_deref(), Some("ship"));
    assert_eq!(s.undo.undo_label(), Some("Grab ship from the emulator"));
    let img = s.doc.image("ship").unwrap();
    assert!(img.ink_at(0, 0) && !img.ink_at(4, 0));
    assert_eq!(img.colour_at(0, 0, 7, 0), Some(10), "bright red ink");
}

/// The whole frame draws headless (wide, narrow, comparing, the clash
/// overlay on, an item no editor edits yet) and the icons are in the
/// fonts.
#[test]
fn the_frame_draws() {
    let dir = project("draws");
    let mut host = Host::default();
    host.session.set_project(Some(&dir));
    host.open(&dir.join("gfx/swarm.anim"));
    host.compare.on = true;
    host.canvas.view.clash = true;
    host.canvas.view.colours = true;
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let env = Env { project: Some(&dir), snapshot: None, live_reads: &|_| false };
    for (w, frames) in [(1600.0, 3), (700.0, 2)] {
        for _ in 0..frames {
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, 900.0))), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                host.update(ui.ctx());
                egui::CentralPanel::default().show(ui, |ui| host.ui(ui, &env));
            });
            assert!(!out.shapes.is_empty());
            out.textures_delta.clear();
        }
    }
    assert!(host.canvas.rect.width() > 100.0);
    // A screen (no editor yet) shows read-only.
    host.session.apply("Add a screen", Op::Put { item: Item::Screen(zx_assets::model::ScreenItem::new("title", zx_assets::model::ScreenMode::Standard)), at: None });
    host.session.select("title");
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 900.0))), ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| host.ui(ui, &env));
    });
    out.textures_delta.clear();
    let mut icons: String = canvas::Tool::ALL.iter().map(|t| t.icon()).collect();
    icons += "■⬜○⬌⬍↻↩↪💾⟲▣👁⚙🎞▶⏸⏮⏶⏷✖✔⚠ℹ↔•✨📥📂⟳×·…–−";
    let missing: String = ctx.fonts_mut(|f| icons.chars().filter(|&c| !f.has_glyph(&egui::FontId::proportional(13.5), c)).collect());
    assert!(missing.is_empty(), "not in the fonts: {missing}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The studio tab in the harness (U1-13): open the Animation editor on a
/// file, compare, clash overlay, draw a pixel, undo with Ctrl+Z, add a
/// frame with Shift+N, undo with ↩.
#[test]
fn scripted_editing() {
    let dir = project("script");
    let mut h = Harness::new(UiMode::Studio);
    h.ui.studio.open_asset(&dir.join("gfx/swarm.anim"));
    h.ui.open_tab(TabId::Studio);
    h.cfg.ui.layout.left.expanded = false;
    h.cfg.ui.layout.bottom.size = 760.0;
    let _ = h.run("wait 3\n", 10);
    let s = &h.ui.studio.gfx.session;
    let img = s.selected_image().expect("a frame is selected");
    let (clash, _) = zx_assets::critique::clash(img, s.target, s.style.ink_or_default(), s.style.paper_or_default(), 0);
    assert!(clash.is_empty(), "{} clashes in {}", clash.len(), img.name);
    let failures = h.run("wait 5\nexpect text \"Animation editor\"\nexpect text \"mite_flap\"\nclick \"Compare\"\nwait 3\nexpect text \"Timex 8×1\"\nclick \"Compare\"\nwait 2\nclick \"▣ Clash\"\nwait 3\nexpect text \"no clash\"\n", 200);
    assert!(failures.is_empty(), "{failures:?}");
    let before = h.ui.studio.gfx.session.doc.clone();
    let r = h.ui.studio.gfx.canvas.rect;
    assert!(r.width() > 50.0, "{r:?}");
    let c = r.center();
    let script = format!("click {},{}\nwait 3\nkey Ctrl+Z\nwait 2\n", c.x as i32, c.y as i32);
    let failures = h.run(&script, 100);
    assert!(failures.is_empty(), "{failures:?}");
    let s = &h.ui.studio.gfx.session;
    assert_eq!(s.undo.redo_label(), Some("Draw"), "a click drew, Ctrl+Z undid it: {:?}", s.status);
    assert_eq!(s.doc, before);
    let failures = h.run(
        "wait 2\nkey Shift+N\nwait 2\nclick \"↩\"\nwait 2\nexpect text \"Undid: New frame\"\n\
         key Insert\nwait 2\nclick \"↩\"\nwait 2\nexpect text \"Undid: New frame\"\n",
        100,
    );
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(h.ui.studio.gfx.session.doc, before);
    let _ = std::fs::remove_dir_all(&dir);
}

