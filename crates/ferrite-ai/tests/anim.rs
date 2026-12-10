//! The animation studio's tools (U5.3) on the demo project, as a model
//! would call them: scripted calls, no model, no network. Every change is
//! an approval card first (nothing written), then one write.

use std::path::PathBuf;

use ferrite_ai::Workspace;
use ferrite_ai::tools::{Effect, Registry};
use serde_json::{Value, json};
use zx_assets::model::{Item, Kind};

const DEMO: &str = include_str!("../../zx-assets/tests/fixtures/animation/u53.zxa");
const FILE: &str = "gfx/u53.zxa";

fn tmp(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-anim-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("gfx")).unwrap();
    std::fs::write(d.join(FILE), DEMO).unwrap();
    d
}

fn call(r: &Registry, ws: &mut Workspace, name: &str, input: Value) -> ferrite_ai::ToolOutput {
    let out = r.call(ws, name, &input);
    eprintln!("--- {name} {input}\n{}", out.text_content());
    out
}

fn ok(r: &Registry, ws: &mut Workspace, name: &str, input: Value) -> String {
    let out = call(r, ws, name, input);
    assert!(!out.is_error, "{name} failed: {}", out.text_content());
    out.text_content()
}

fn doc(dir: &std::path::Path) -> zx_assets::Document {
    zx_assets::text::parse(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap()
}

/// A change: its card first (one, nothing written), then the write.
fn approved(r: &Registry, ws: &mut Workspace, dir: &std::path::Path, name: &str, input: Value) -> (String, String) {
    let before = std::fs::read_to_string(dir.join(FILE)).unwrap();
    let q = r.approvals(ws, name, &input);
    assert_eq!(q.len(), 1, "{name}: one card: {}", call(r, ws, name, input.clone()).text_content());
    assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), before, "{name}: nothing written before the approval");
    let summary = q[0].summary.clone();
    let out = ok(r, ws, name, input);
    assert_ne!(std::fs::read_to_string(dir.join(FILE)).unwrap(), before, "{name}: written");
    (summary, out)
}

#[test]
fn the_tools_are_registered() {
    let r = Registry::new();
    for (n, e) in [("make_inbetweens", Effect::Writes), ("make_cycle", Effect::Writes), ("smooth_path", Effect::Writes), ("formation", Effect::Writes), ("critique_animation", Effect::ReadOnly)] {
        assert_eq!(r.get(n).unwrap_or_else(|| panic!("{n}")).effect, e, "{n}");
    }
}

#[test]
fn critique_names_the_motion_and_the_cost() {
    let r = Registry::new();
    let dir = tmp("critique");
    let mut ws = Workspace::new(&dir).unwrap();
    let t = ok(&r, &mut ws, "critique_animation", json!({"file": FILE, "sequence": "moth_fly"}));
    assert!(t.contains("path swoop: sharpest turn") && t.contains("cost:") && t.contains("T an update"), "{t}");
    let t = ok(&r, &mut ws, "critique_animation", json!({"file": FILE, "sequence": "kid_jump"}));
    assert!(t.contains("motion:") && t.contains("path steps") && t.contains("bytes as exported"), "{t}");
    assert!(call(&r, &mut ws, "critique_animation", json!({"file": FILE, "sequence": "nope"})).is_error);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn smoothing_and_a_formation_are_approved_changes() {
    let r = Registry::new();
    let dir = tmp("paths");
    let mut ws = Workspace::new(&dir).unwrap();
    // A jerky path first (the demo's is smooth): a zig-zag of corners.
    let mut d = doc(&dir);
    let mut p = zx_assets::anim::path_item(&d, "swoop").unwrap();
    for n in &mut p.nodes {
        n.hin = (0.0, 0.0);
        n.hout = (0.0, 0.0);
    }
    let jerky = zx_assets::path::jerk(&p);
    d.apply(&zx_assets::Op::Put { item: Item::Stub(p.to_stub()), at: None }).unwrap();
    std::fs::write(dir.join(FILE), d.to_text()).unwrap();
    let (card, out) = approved(&r, &mut ws, &dir, "smooth_path", json!({"file": FILE, "path": "swoop"}));
    assert!(card.contains("smooth swoop") && card.contains("path steps"), "{card}");
    assert!(out.contains("Changed gfx/u53.zxa"), "{out}");
    let smooth = zx_assets::anim::path_item(&doc(&dir), "swoop").unwrap();
    assert!(zx_assets::path::jerk(&smooth) < jerky, "{} < {jerky}", zx_assets::path::jerk(&smooth));
    assert_eq!(smooth.nodes.iter().map(|n| (n.x, n.y)).collect::<Vec<_>>(), p.nodes.iter().map(|n| (n.x, n.y)).collect::<Vec<_>>(), "the nodes stay");

    let (card, _) = approved(&r, &mut ws, &dir, "formation", json!({"file": FILE, "path": "swoop", "n": 5, "spacing": 10, "mirror": false, "type": 2}));
    assert!(card.contains("formation of 5 on swoop, 10 updates apart") && card.contains("wave"), "{card}");
    let f = zx_assets::anim::path_item(&doc(&dir), "swoop").unwrap().formation;
    assert_eq!((f.n, f.spacing, f.mirror, f.ty), (5, 10, false, 2));
    let e = zx_assets::path::export(&zx_assets::anim::path_item(&doc(&dir), "swoop").unwrap());
    assert_eq!(e.wave.len(), 5);
    assert!(e.mirror.is_none() && e.fit.max_err <= 1.0);
    // Bad input asks nothing and fails.
    assert!(r.approvals(&ws, "formation", &json!({"file": FILE, "path": "nope", "n": 2, "spacing": 4})).is_empty());
    assert!(call(&r, &mut ws, "formation", json!({"file": FILE, "path": "nope", "n": 2, "spacing": 4})).is_error);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn in_betweens_and_cycles_are_deterministic() {
    let r = Registry::new();
    let run = |name: &str| {
        let dir = tmp(name);
        let mut ws = Workspace::new(&dir).unwrap();
        // Pictures: two in-betweens of the kid's first two walk frames.
        let (card, _) = approved(&r, &mut ws, &dir, "make_inbetweens", json!({"file": FILE, "from": "kid_0", "to": "kid_2", "count": 2}));
        assert!(card.contains("2 in-betweens from kid_0 to kid_2"), "{card}");
        let d = doc(&dir);
        let (a, b) = (d.image("kid_0_ib_1").unwrap(), d.image("kid_0_ib_2").unwrap());
        assert_eq!((a.width(), a.height()), (d.image("kid_0").unwrap().width(), d.image("kid_0").unwrap().height()));
        assert_ne!(a.flattened(), b.flattened(), "two different in-betweens");
        // Again: the names are taken.
        assert!(call(&r, &mut ws, "make_inbetweens", json!({"file": FILE, "from": "kid_0", "to": "kid_2", "count": 2})).is_error);
        // A rig: poses between 0 and 4.
        let poses = |d: &zx_assets::Document| d.items.iter().find_map(|i| if let Item::Stub(s) = i { (s.kind == Kind::Rig).then(|| zx_assets::rig::Rig::from_stub(s).unwrap().poses.len()) } else { None }).unwrap();
        let n0 = poses(&doc(&dir));
        approved(&r, &mut ws, &dir, "make_inbetweens", json!({"file": FILE, "rig": "bot", "from": 0, "to": 4, "count": 1}));
        assert_eq!(poses(&doc(&dir)), n0 + 1);
        // A run cycle, baked.
        let (card, _) = approved(&r, &mut ws, &dir, "make_cycle", json!({"file": FILE, "rig": "bot", "kind": "run", "bake": true, "count": 6}));
        assert!(card.contains("a run cycle for bot") && card.contains("baked to 6 frames"), "{card}");
        let d = doc(&dir);
        let seq = d.anim("bot_cycle").expect("the sequence");
        assert_eq!(zx_assets::anim::frames_of(seq).len(), 6);
        assert!(call(&r, &mut ws, "make_cycle", json!({"file": FILE, "rig": "bot", "kind": "dance"})).is_error);
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        text
    };
    assert_eq!(run("one"), run("two"), "the same calls write the same bytes");
}
