//! U5.3's animation studio: a path exported to K3's tables replays in the
//! engine (a copy of Swarm, built and run headless; games/ is only read)
//! within a pixel of the curve, at the game's rate; the preview's clock;
//! the studio's views draw; keys are edited on the timeline as undo steps.

use std::path::{Path, PathBuf};

use zx_assets::path::{self, PathItem};

use super::anim::{self, Studio, View};
use super::*;
use crate::script::Harness;
use crate::config::{TabId, UiMode};

const DEMO: &str = include_str!("../../../../zx-assets/tests/fixtures/animation/u53.zxa");

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (p, name) = (e.path(), e.file_name());
        let n = name.to_string_lossy();
        if p.is_dir() {
            if n != "build" && n != "tests" {
                copy_dir(&p, &to.join(&name));
            }
        } else if !n.ends_with(".tap") && !n.ends_with(".tzx") {
            std::fs::copy(&p, to.join(&name)).unwrap();
        }
    }
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ferrite-u53-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The demo's swoop path.
fn swoop() -> PathItem {
    let doc = zx_assets::text::parse(DEMO).unwrap();
    zx_assets::anim::path_item(&doc, "swoop").unwrap()
}

/// A copy of Swarm (and the Kit beside it) whose arrivals fly the
/// exported path: the C tables the studio writes go in before Swarm's own
/// arrivals, and the round starts the exported wave instead.
pub(crate) fn swarm_with_path(root: &Path, e: &path::Export) -> PathBuf {
    let games = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
    copy_dir(&games.join("kit"), &root.join("kit"));
    copy_dir(&games.join("swarm"), &root.join("swarm"));
    let dir = root.join("swarm");
    let mut src = std::fs::read_to_string(dir.join("main.c")).unwrap();
    let at = "/* The arrivals: a drone every 6 frames from beyond the top corners. */";
    assert_eq!(src.matches(at).count(), 1);
    src = src.replacen(at, &format!("/* U5.3: the animation studio's export of the path swoop. */\n{}\n{at}", e.c), 1);
    assert_eq!(src.matches("kit_act_wave(arrivals);").count(), 1);
    src = src.replacen("kit_act_wave(arrivals);", "kit_act_wave(swoop_wave);", 1);
    std::fs::write(dir.join("main.c"), src).unwrap();
    dir
}

#[test]
fn a_path_exported_to_k3_replays_in_the_engine_within_a_pixel() {
    let p = swoop();
    let e = path::export(&p);
    let root = tmp("swarm");
    let dir = swarm_with_path(&root, &e);
    let g = super::clash::build_game(&dir).unwrap();
    // 120 s from the tape, no keys: the attract mode plays its rounds.
    let c = anim::engine_check(&g.tap_name, &g.tap, g.model, &g.symbols, &p, &e, 6000, 3).unwrap();
    eprintln!(
        "engine (Swarm copy, {:?}): {} flights, {} actor-updates measured; drawn pixel vs curve max {:.3} px, mean {:.3}; {:.3} path updates a frame; tables at {:04X?}; table {} + {} steps, {} + {} bytes, wave {} bytes",
        g.model,
        c.flights,
        c.measured,
        c.max_err,
        c.mean_err,
        c.updates_per_frame,
        c.table_at,
        e.fit.steps.len(),
        e.mirror.as_ref().unwrap().steps.len(),
        e.fit.bytes(),
        e.mirror.as_ref().unwrap().bytes(),
        e.wave_bytes
    );
    assert!(c.max_err <= 1.0, "{c:?}");
    assert!(c.flights >= 8, "every drone of the formation flew: {c:?}");
    assert!(c.measured > 8 * 100, "{c:?}");
    // The engine agrees with the studio's model of it to the pixel.
    assert!((c.max_err - e.fit.max_err.max(e.mirror.as_ref().unwrap().max_err)).abs() < 1e-9, "{c:?}");
    // The game's rate: one path update a frame (Swarm runs at 50 fps).
    assert!((c.updates_per_frame - 1.0).abs() < 1e-9, "{c:?}");
    assert_eq!(c.table_at.len(), 2);
    // The same tape on the 128K (Swarm double-buffers there): the same.
    let c128 = anim::engine_check(&g.tap_name, &g.tap, zx::Model::Spectrum128k, &g.symbols, &p, &e, 6000, 3).unwrap();
    eprintln!("engine (Swarm copy, 128K): {} flights, {} measured, max {:.3} px, {:.3} updates a frame", c128.flights, c128.measured, c128.max_err, c128.updates_per_frame);
    assert!(c128.max_err <= 1.0 && c128.flights >= 8 && (c128.updates_per_frame - 1.0).abs() < 1e-9, "{c128:?}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_preview_runs_at_the_games_rate() {
    assert_eq!(anim::ticks_after(50, 1.0), 50);
    assert_eq!(anim::ticks_after(25, 1.0), 25);
    assert_eq!(anim::ticks_after(17, 3.0), 50, "16.7 fps: an update every third 50 Hz frame");
    assert_eq!(anim::ticks_after(17, 0.06), 1);
    assert_eq!(anim::ticks_after(25, 0.039), 0);
    let mut st = Studio::default();
    st.go_to(10);
    st.playing = true;
    st.clock = Some(2.0);
    assert_eq!(st.now(25), 60);
    assert_eq!(st.now(50), 110);
    assert!((anim::rate(17) - 50.0 / 3.0).abs() < 1e-12);
}

fn project(name: &str) -> PathBuf {
    let dir = tmp(name);
    std::fs::create_dir_all(dir.join("gfx")).unwrap();
    std::fs::write(dir.join("gfx/u53.zxa"), DEMO).unwrap();
    dir
}

/// Every view draws headless at two widths, and its icons are in the
/// fonts.
#[test]
fn every_view_of_the_studio_draws() {
    let dir = project("draws");
    let mut host = Host::default();
    host.session.set_project(Some(&dir));
    host.open(&dir.join("gfx/u53.zxa"));
    host.motion.open = true;
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let env = Env { project: Some(&dir), snapshot: None, live_reads: &|_| false };
    for view in View::ALL {
        host.motion.view = view;
        for seq in ["kid_jump", "moth_fly"] {
            host.motion.seq = Some(seq.into());
            for (w, frames) in [(1600.0, 2), (900.0, 2)] {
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
        }
    }
    let mut icons: String = View::ALL.iter().map(|v| v.title().chars().next().unwrap()).collect();
    icons += "🎬◆✖▶⏸⏮📋✨";
    let missing: String = ctx.fonts_mut(|f| icons.chars().filter(|&c| !f.has_glyph(&egui::FontId::proportional(13.5), c)).collect());
    assert!(missing.is_empty(), "not in the fonts: {missing}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// In the harness: open the studio on the demo, add a key at the
/// playhead (one undo step), undo it; a new sequence from a template.
#[test]
fn scripted_keyframes() {
    let dir = project("script");
    let mut h = Harness::new(UiMode::Studio);
    h.ui.studio.open_asset(&dir.join("gfx/u53.zxa"));
    h.ui.studio.gfx.motion.open = true;
    h.ui.studio.gfx.motion.seq = Some("kid_jump".into());
    h.ui.studio.gfx.motion.key = Some(("arc".into(), 16));
    h.ui.studio.gfx.motion.go_to(8);
    h.ui.open_tab(TabId::Studio);
    h.cfg.ui.layout.left.expanded = false;
    h.cfg.ui.layout.bottom.size = 760.0;
    let failures = h.run("wait 5\nexpect text \"Animation studio\"\nexpect text \"Key at 16 on y arc\"\nclick \"◆ Key\"\nwait 3\n", 100);
    assert!(failures.is_empty(), "{failures:?}");
    let s = &h.ui.studio.gfx.session;
    assert_eq!(s.undo.undo_label(), Some("Key 8 on arc"));
    let a = s.doc.anim("kid_jump").unwrap();
    let arc = a.tracks.iter().find(|t| t.name == "arc").unwrap();
    assert_eq!(arc.keys.iter().map(|k| k.t).collect::<Vec<_>>(), [0, 8, 16, 31]);
    // The new key holds the value the curve had there: nothing moves.
    let before = zx_assets::text::parse(DEMO).unwrap();
    assert_eq!(zx_assets::anim::evaluate(&s.doc, a, 8).y, zx_assets::anim::evaluate(&before, before.anim("kid_jump").unwrap(), 8).y);
    let failures = h.run("wait 2\nclick \"↩\"\nwait 3\nclick \"+ Sequence\"\nwait 3\nclick \"walk\"\nwait 3\n", 100);
    assert!(failures.is_empty(), "{failures:?}");
    let s = &h.ui.studio.gfx.session;
    assert!(s.doc.anim("kid_walk_2").is_some() || s.doc.anims().any(|a| a.name.starts_with("kid_walk")), "a walk sequence");
    assert!(s.undo.undo_label().is_some_and(|l| l.starts_with("New sequence")), "{:?}", s.undo.undo_label());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Dragging a node on the playfield is one undo step and moves the path.
#[test]
fn a_node_drag_is_one_step() {
    let dir = project("drag");
    let mut s = Session::default();
    s.open(&dir.join("gfx/u53.zxa")).unwrap();
    let mut st = Studio::default();
    st.fix(&s);
    let p0 = anim::paths(&s)[0].clone();
    let mut q = p0.clone();
    for k in 1..=5 {
        q.nodes[1].x = p0.nodes[1].x + k as f64;
        s.stroke("Move node 1", zx_assets::Op::Put { item: zx_assets::model::Item::Stub(q.to_stub()), at: None });
    }
    s.end_stroke();
    assert_eq!(s.undo.undo_label(), Some("Move node 1"));
    assert_eq!(anim::paths(&s)[0].nodes[1].x, p0.nodes[1].x + 5.0);
    let e = st.export(&s).unwrap();
    assert!(e.fit.max_err <= 1.0);
    s.undo();
    assert_eq!(anim::paths(&s)[0], p0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The rig view: the demo's bot is found, baking is one undo step (its
/// frames and the looping sequence), undone whole.
#[test]
fn baking_a_rig_is_one_step() {
    let dir = project("rig");
    let mut s = Session::default();
    s.open(&dir.join("gfx/u53.zxa")).unwrap();
    let rs = super::rig::rigs(&s);
    assert_eq!(rs.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["bot"]);
    let before = s.doc.clone();
    let fixed = super::rig::bake_into(&mut s, &rs[0], 8, true);
    assert!(fixed > 0);
    assert_eq!(s.undo.undo_label(), Some("Bake bot into 8 frames"));
    assert!(s.doc.anim("bot_cycle").is_some() && (0..8).all(|k| s.doc.image(&format!("bot_cycle_{k}")).is_some()));
    // The same frames as zx-assets bakes (the editor adds nothing).
    let (imgs, _, _) = zx_assets::rig::bake(&rs[0], "bot_cycle", 8, true);
    assert_eq!(s.doc.image("bot_cycle_3"), Some(&imgs[3]));
    s.undo();
    assert_eq!(s.doc.items, before.items);
    let _ = std::fs::remove_dir_all(&dir);
}
