//! U5.2's clash studio on a copy of Swarm (games/ is only read): the plan
//! the studio writes is what the engine reads (build and run the copy),
//! the heat map of a recorded session is deterministic, the optimiser's
//! best plan scores no worse than the current one, and the studio's view
//! draws every page.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use zx_assets::clash::{By, Obj};

use super::*;

const EDITS: &str = include_str!("../../../../zx-assets/tests/fixtures/clash/swarm-plan.edits");
const PLAN: &str = include_str!("../../../../zx-assets/tests/fixtures/clash/swarm-colours.asm");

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

/// The edits of `swarm-plan.edits`: (old, new) texts.
fn edits() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let (mut old, mut new, mut mode) = (Vec::new(), Vec::new(), 0);
    for line in EDITS.lines() {
        match line {
            "@@ old" => {
                old.clear();
                new.clear();
                mode = 1;
            }
            "@@ new" => mode = 2,
            "@@ end" => {
                out.push((old.join("\n") + "\n", new.join("\n") + "\n"));
                mode = 0;
            }
            l if mode == 1 => old.push(l),
            l if mode == 2 => new.push(l),
            _ => {}
        }
    }
    out
}

/// A copy of Swarm (and the Kit beside it) whose colours come from its
/// colour plan, `colours.asm`, under `root`.
pub(crate) fn swarm_copy(root: &Path) -> PathBuf {
    let games = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games");
    copy_dir(&games.join("kit"), &root.join("kit"));
    copy_dir(&games.join("swarm"), &root.join("swarm"));
    let dir = root.join("swarm");
    let mut src = std::fs::read_to_string(dir.join("main.c")).unwrap();
    for (old, new) in edits() {
        assert_eq!(src.matches(&old).count(), 1, "{old}");
        src = src.replacen(&old, &new, 1);
    }
    std::fs::write(dir.join("main.c"), src).unwrap();
    let man = std::fs::read_to_string(dir.join("ferrite-game.toml")).unwrap();
    let old = r#"sources  = ["data.asm", "mirror.asm", "cold.asm"]"#;
    assert!(man.contains(old));
    std::fs::write(dir.join("ferrite-game.toml"), man.replace(old, r#"sources  = ["data.asm", "mirror.asm", "cold.asm", "colours.asm"]"#)).unwrap();
    std::fs::write(dir.join(PLAN_FILE), PLAN).unwrap();
    dir
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ferrite-u52-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Does every object of the session wear the plan's colours (the keeper's
/// hurt blink aside)? Count those that do not.
fn off_plan(plan: &Plan, frames: &[Frame]) -> usize {
    let mut bad = 0;
    for f in frames {
        for o in &f.objs {
            let Some(s) = plan.class_of(&o.image) else { continue };
            let ok_mask = o.and == s.own.and_mask();
            let ok_ink = s.own == Own::Never && o.or == 0 || s.ink == GAME_OWN || o.or == s.ink || (s.class == "keeper" && o.or == 0x42);
            if !(ok_mask && ok_ink) {
                bad += 1;
            }
        }
    }
    bad
}

#[test]
fn swarm_copy_reads_its_plan_and_the_optimiser_lowers_its_clash() {
    let root = tmp("swarm");
    let dir = swarm_copy(&root);
    let cancel = AtomicBool::new(false);
    // The current plan: Swarm's own colours.
    let t = Instant::now();
    let g = build_game(&dir).unwrap();
    let build_ms = t.elapsed().as_millis();
    let current = Plan::parse(PLAN).unwrap();
    assert_eq!(g.plan, current);
    assert_eq!(g.model, zx::Model::Spectrum48k);
    assert!(g.probe.at.is_some(), "the probe stops after the engine drew");
    // The frames and the XOR graphics (shot, bomb) are all gfx_ labels.
    assert_eq!(classes(&g.probe.images()), ["bomb", "hornet", "keeper", "mite", "shot", "warden"]);
    // Record 60 s of the attract mode; replay it twice: the same heat map.
    let t = Instant::now();
    let fzr = record(&g, RECORD_FRAMES, None, &cancel).unwrap();
    let rec_ms = t.elapsed().as_millis();
    let t = Instant::now();
    let (frames, hz) = replay(&fzr, &g.probe, false, &cancel).unwrap();
    let replay_ms = t.elapsed().as_millis();
    let (again, _) = replay(&fzr, &g.probe, false, &cancel).unwrap();
    assert!((hz - 50.08).abs() < 0.01, "the 48K's frame rate: {hz}");
    assert_eq!(frames, again, "the replay is deterministic");
    let heat = Heat::of_session(&frames, &g.plan);
    assert_eq!(heat, Heat::of_session(&again, &g.plan), "the heat map is deterministic");
    let shown: usize = frames.iter().map(|f| f.objs.len()).sum();
    assert!(frames.len() > 1500 && shown > 2000, "{} frames, {shown} sprites", frames.len());
    assert!(heat.clash_frames > 0 && heat.total > 0, "Swarm clashes somewhere: {}", heat.report(hz));
    assert_eq!(off_plan(&g.plan, &frames), 0, "the engine wears the current plan");
    // The model agrees with the machine on the cells the sprites colour.
    let (mut same, mut all) = (0usize, 0usize);
    for f in &frames {
        let c = g.plan.colour(&g.plan, f, 8);
        for (i, b) in c.by.iter().enumerate() {
            if *b != By::Background {
                all += 1;
                same += (c.attrs[i] == f.attrs[i]) as usize;
            }
        }
    }
    let agree = 100.0 * same as f64 / all.max(1) as f64;
    // Optimise on the recorded frames.
    let model_now = clash::score(&current, &current, &frames);
    let o = clash::optimise(&current, &frames, BUDGET);
    assert_eq!(o.current, model_now);
    assert!(!o.plans.is_empty(), "plans proposed");
    let best = o.plans[0].clone();
    assert!(best.score <= o.current, "the best plan clashes no more than the current one");
    assert!(o.millis <= 12_000, "bounded: {} ms", o.millis);
    // Write it through the studio's plan page and build the copy again:
    // the engine reads what the page wrote.
    let mut studio = ClashStudio::default();
    studio.set_project(Some(&dir));
    assert_eq!(studio.plan, current);
    studio.apply(&format!("Plan: {}", best.title), best.plan.clone());
    assert!(studio.dirty());
    studio.save().unwrap();
    let text = std::fs::read_to_string(dir.join(PLAN_FILE)).unwrap();
    assert_eq!(Plan::parse(&text).unwrap(), best.plan);
    assert!(text.contains("; These are Swarm's own colours, as its main.c chose them."), "the file's other lines are kept");
    let g2 = build_game(&dir).unwrap();
    assert_eq!(g2.plan, best.plan);
    let fzr2 = record(&g2, RECORD_FRAMES, None, &cancel).unwrap();
    let (frames2, _) = replay(&fzr2, &g2.probe, false, &cancel).unwrap();
    assert_eq!(off_plan(&best.plan, &frames2), 0, "the rebuilt engine wears the new plan");
    for f in frames2.iter().step_by(97) {
        for (i, a) in f.bg.iter().enumerate() {
            if !best.plan.is_hud(i / 32) && best.plan.lock_at(i % 32, i / 32).is_none() {
                assert_eq!((a >> 3) & 7, best.plan.field_paper, "the playfield's PAPER at cell {i}");
            }
        }
    }
    let real_before = Heat::of_session(&frames, &current);
    let real_after = Heat::of_session(&frames2, &best.plan);
    eprintln!(
        "U5.2 Swarm copy: build {build_ms} ms, record 3000 frames {rec_ms} ms, replay {replay_ms} ms; {} frames, {shown} sprites; \
         model agrees with the machine on {agree:.1} % of sprite-coloured cells; \
         model score {} -> {} ({}), {} plans scored in {} ms; measured on the rebuilt game: {} -> {} clashing cell-frames ({} -> {} frames)\n\
         plans: {:#?}\nmeasured after:\n{}",
        frames.len(),
        o.current,
        best.score,
        best.title,
        o.tried,
        o.millis,
        real_before.total,
        real_after.total,
        real_before.clash_frames,
        real_after.clash_frames,
        o.plans.iter().map(|c| (c.title.clone(), c.score, c.changes.clone())).collect::<Vec<_>>(),
        real_after.report(hz)
    );
    assert!(agree > 90.0, "model and machine agree on {agree:.1} %");
    assert!(real_after.total <= real_before.total, "measured: {} -> {}", real_before.total, real_after.total);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_plan_page_undoes_saves_and_makes_a_new_plan() {
    let root = tmp("page");
    let dir = root.join("game");
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = ClashStudio::default();
    s.set_project(Some(&dir));
    assert!(!s.exists && s.plan.sprites.is_empty() && !s.dirty());
    // No game here: the build says why (on the worker; the view waits).
    s.build();
    s.wait();
    assert!(s.status.as_ref().unwrap().1.starts_with("The build failed"), "{:?}", s.status);
    // No game built: a new plan asks for the build.
    s.new_plan();
    assert!(s.status.as_ref().unwrap().1.contains("Build the game first"));
    let mut p = s.plan.clone();
    p.sprites.push(SpritePlan { class: "ship".into(), ink: 0x46, own: Own::Ink });
    s.apply("New colour plan", p.clone());
    let mut q = p.clone();
    q.field_paper = 1;
    s.apply("Playfield PAPER", q.clone());
    assert_eq!(s.undo_label(), Some("Playfield PAPER"));
    s.undo();
    assert_eq!(s.plan, p);
    s.redo();
    assert_eq!(s.plan, q);
    let path = s.save().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("; colours.asm: game's colour plan"));
    assert_eq!(Plan::parse(&text).unwrap(), q);
    assert!(!s.dirty());
    // Edits keep the file's own lines.
    std::fs::write(&path, format!("{text}; my note\n")).unwrap();
    s.reload();
    let mut r = s.plan.clone();
    r.sprites[0].own = Own::Never;
    s.apply("ship ownership", r.clone());
    s.save().unwrap();
    let t2 = std::fs::read_to_string(&path).unwrap();
    assert!(t2.ends_with("; my note\n") && t2.contains("CP_OWN_SHIP      equ $FF"));
    // The ULAplus palette block.
    s.palette.0[5] = 0xE3;
    let pp = s.export_palette().unwrap();
    let back = Palette::from_asm(&std::fs::read_to_string(pp).unwrap(), "up_palette").unwrap();
    assert_eq!(back, s.palette);
    assert_eq!(replay_files(&dir), Vec::<PathBuf>::new());
    let _ = std::fs::remove_dir_all(&root);
}

/// Every page draws (empty and with a session), at two widths.
#[test]
fn the_pages_draw() {
    let p = Plan::parse(PLAN).unwrap();
    let mut f = Frame { n: 5, bg: vec![0x07; 768], bg_ink: vec![false; 768], attrs: vec![0x07; 768], owner: vec![0; 768], bitmap: vec![0x55; 6144], ..Default::default() };
    f.objs.push(Obj { slot: 0, image: "keeper".into(), x: 40, y: 40, w: 16, h: 8, ink: vec![true; 128], cells: [5, 5, 3, 1], and: 0xF8, or: 0x47 });
    f.bg_ink[5 * 32 + 7] = true;
    for c in 5..8 {
        f.attrs[5 * 32 + c] = 0x47;
        f.owner[5 * 32 + c] = 1;
    }
    let frames = vec![f.clone(), Frame { n: 6, ..f.clone() }];
    let root = tmp("draw");
    let mut s = ClashStudio::default();
    s.set_project(Some(&root));
    s.plan = p.clone();
    s.open = true;
    let ctx = egui::Context::default();
    crate::ui::style(&ctx);
    let env = Env { project: Some(&root), snapshot: None, live_reads: &|_| false };
    for with_session in [false, true] {
        if with_session {
            s.heat = Some(Heat::of_session(&frames, &p));
            s.session = Some(Arc::new(Session { frames: frames.clone(), hz: 50.0, fzr: root.join("x.fzr"), base: p.clone() }));
            s.found = Some(clash::optimise(&p, &frames, BUDGET));
            s.live = true;
        }
        for page in [Page::Plan, Page::Heat, Page::Optimise, Page::Machines, Page::Palette] {
            s.page = page;
            for w in [1600.0, 700.0] {
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, 1000.0))), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| s.ui(ui, &env));
                });
                assert!(!out.shapes.is_empty());
                out.textures_delta.clear();
            }
        }
    }
    assert_eq!(s.heat.as_ref().unwrap().total, 2, "one clash cell in each frame");
    assert!(s.shown_frame().is_some());
    let _ = std::fs::remove_dir_all(&root);
}

/// The AI's clash tools on a built copy of Swarm (the Kit inside the
/// project: the AI's builds read nothing outside it): the report, the
/// optimiser's plan through the approval card, the write.
#[test]
fn the_ai_reports_clash_and_proposes_the_optimisers_plan() {
    use ferrite_ai::tools::{ApprovalKind, Registry};
    let root = tmp("ai");
    let dir = swarm_copy(&root);
    copy_dir(&root.join("kit"), &dir.join("kit"));
    let man = std::fs::read_to_string(dir.join("ferrite-game.toml")).unwrap();
    std::fs::write(dir.join("ferrite-game.toml"), man.replace("path    = \"../kit\"", "path    = \"kit\"")).unwrap();
    let cold = std::fs::read_to_string(dir.join("cold.asm")).unwrap();
    std::fs::write(dir.join("cold.asm"), cold.replace("include \"../kit/", "include \"kit/")).unwrap();
    crate::project::ensure_generated(&dir, "swarm").unwrap();
    let r = Registry::new();
    let mut ws = ferrite_ai::Workspace::new(&dir).unwrap();
    let out = r.call(&mut ws, "clash_report", &serde_json::json!({"record": true, "frames": 3000}));
    let t = out.text_content();
    assert!(!out.is_error, "{t}");
    assert!(t.contains("Session: a new 60 s recording") && t.contains("Clash in ") && t.contains("Who clashed"), "{t}");
    assert_eq!(out.images().count(), 1);
    // The studio's recording of the same tape: the same numbers.
    let g = build_game(&dir).unwrap();
    let fzr = record(&g, RECORD_FRAMES, None, &AtomicBool::new(false)).unwrap();
    let (frames, hz) = replay(&fzr, &g.probe, false, &AtomicBool::new(false)).unwrap();
    let heat = Heat::of_session(&frames, &g.plan);
    assert!(t.contains(heat.report(hz).lines().next().unwrap()), "the studio and the AI agree:\n{t}\n{}", heat.report(hz));
    std::fs::create_dir_all(dir.join("build/clash")).unwrap();
    std::fs::write(dir.join("build/clash/session.fzr"), &fzr).unwrap();
    // The optimiser's best plan, approved first.
    let input = serde_json::json!({"optimise": true, "choice": 1, "summary": "less clash"});
    let a = r.approvals(&ws, "propose_colour_plan", &input);
    assert_eq!(a.len(), 1);
    assert!(matches!(&a[0].kind, ApprovalKind::OverwriteFile { path } if path == "colours.asm"));
    assert!(a[0].summary.contains("plan 1: ") && a[0].summary.contains("clash on the session: "), "{}", a[0].summary);
    let prop = a[0].proposal.as_ref().unwrap();
    assert_eq!(prop.pictures.len(), 1, "the worst frame, before and after");
    let out = r.call(&mut ws, "propose_colour_plan", &input);
    assert!(!out.is_error, "{}", out.text_content());
    let written = std::fs::read_to_string(dir.join(PLAN_FILE)).unwrap();
    assert_eq!(written.as_bytes(), &prop.after[..]);
    let best = clash::optimise(&g.plan, &frames, BUDGET).plans[0].plan.clone();
    assert_eq!(Plan::parse(&written).unwrap(), best);
    eprintln!("AI: {}\n{}", a[0].summary, out.text_content());
    let _ = std::fs::remove_dir_all(&root);
}
