//! The clash studio's tools (U5.2) as a model would call them: scripted
//! calls, no model, no network. These need no game build; the studio's
//! tests run them on a built copy of Swarm (crates/ferrite/src/ui/gfx/
//! clash_tests.rs).

use std::path::PathBuf;

use ferrite_ai::tools::{ApprovalKind, Effect, Registry};
use ferrite_ai::Workspace;
use serde_json::{Value, json};
use zx_assets::clash::{Own, Plan};
use zx_assets::ulaplus::Palette;

fn project(name: &str) -> (PathBuf, Workspace) {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-clash-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let ws = Workspace::new(&d).unwrap();
    (d, ws)
}

fn call(r: &Registry, ws: &mut Workspace, name: &str, input: Value) -> ferrite_ai::ToolOutput {
    let out = r.call(ws, name, &input);
    eprintln!("--- {name} {input}\n{}", out.text_content());
    out
}

#[test]
fn the_tools_are_registered_with_their_effects() {
    let r = Registry::new();
    for (n, e) in [("clash_report", Effect::ReadOnly), ("propose_colour_plan", Effect::Writes), ("ulaplus_palette", Effect::Writes)] {
        let t = r.get(n).unwrap_or_else(|| panic!("{n} missing"));
        assert_eq!(t.effect, e, "{n}");
        assert_eq!(t.schema.get("additionalProperties"), Some(&json!(false)));
    }
    let (_, ws) = project("reg");
    // Recording asks first (the emulator runs 2 × the frames).
    let a = r.approvals(&ws, "clash_report", &json!({"record": true, "frames": 3000}));
    assert!(matches!(a[0].kind, ApprovalKind::LongRun { frames: 6000 }), "{a:?}");
    assert!(r.approvals(&ws, "clash_report", &json!({})).is_empty());
}

#[test]
fn a_plan_is_proposed_approved_and_written_where_the_game_reads_it() {
    let r = Registry::new();
    let (dir, mut ws) = project("plan");
    // No plan yet: a new colours.asm.
    let input = json!({"field_paper": 1, "hud_top": 2, "sprites": [{"class": "ship", "ink": 70, "own": "whole"}], "locks": [{"col": 3, "row": 4, "attr": 7}], "summary": "blue sky"});
    let a = r.approvals(&ws, "propose_colour_plan", &input);
    assert_eq!(a.len(), 1);
    assert!(matches!(&a[0].kind, ApprovalKind::CreateFile { path } if path == "colours.asm"), "{a:?}");
    assert!(a[0].summary.contains("playfield PAPER black → blue"), "{}", a[0].summary);
    let after = String::from_utf8(a[0].proposal.as_ref().unwrap().after.clone()).unwrap();
    let out = call(&r, &mut ws, "propose_colour_plan", input);
    assert!(!out.is_error, "{}", out.text_content());
    let text = std::fs::read_to_string(dir.join("colours.asm")).unwrap();
    assert_eq!(text, after, "what was approved is written");
    let p = Plan::parse(&text).unwrap();
    assert_eq!((p.field_paper, p.hud_top, p.sprites[0].ink, p.sprites[0].own, p.locks.len()), (1, 2, 70, Own::Whole, 1));
    // A change keeps the file's other lines; the approval overwrites.
    std::fs::write(dir.join("colours.asm"), format!("{text}; the designer's note\n")).unwrap();
    let input = json!({"sprites": [{"class": "ship", "own": "never"}], "unlock": [{"col": 3, "row": 4}]});
    let a = r.approvals(&ws, "propose_colour_plan", &input);
    assert!(matches!(&a[0].kind, ApprovalKind::OverwriteFile { path } if path == "colours.asm"));
    assert!(a[0].summary.contains("the ship never colours a cell") && a[0].summary.contains("unlock"), "{}", a[0].summary);
    assert!(!call(&r, &mut ws, "propose_colour_plan", input).is_error);
    let text = std::fs::read_to_string(dir.join("colours.asm")).unwrap();
    assert!(text.ends_with("; the designer's note\n"));
    let p = Plan::parse(&text).unwrap();
    assert_eq!((p.sprites[0].own, p.locks.len()), (Own::Never, 0));
    // Nothing to change, a bad class, bad regions: errors, no approval.
    for bad in [json!({"field_paper": 1}), json!({"sprites": [{"class": "a b"}]}), json!({"hud_top": 20, "hud_bottom": 10})] {
        assert!(r.approvals(&ws, "propose_colour_plan", &bad).is_empty(), "{bad}");
        assert!(call(&r, &mut ws, "propose_colour_plan", bad).is_error);
    }
    // The optimiser needs the game: here there is none to build.
    let out = call(&r, &mut ws, "propose_colour_plan", json!({"optimise": true}));
    assert!(out.is_error);
    assert!(call(&r, &mut ws, "clash_report", json!({})).is_error);
}

#[test]
fn the_ulaplus_palette_is_read_and_changed_as_the_kits_block() {
    let r = Registry::new();
    let (dir, mut ws) = project("palette");
    let out = call(&r, &mut ws, "ulaplus_palette", json!({"set": 1}));
    assert!(!out.is_error);
    let t = out.text_content();
    assert!(t.contains("No palette.asm yet") && t.contains("set 1 (BRIGHT):"), "{t}");
    assert!(t.contains("26 set 1 (BRIGHT) PAPER 2 (red)"), "{t}");
    assert_eq!(out.images().count(), 1);
    assert!(r.approvals(&ws, "ulaplus_palette", &json!({"set": 0})).is_empty(), "reading asks nothing");
    let input = json!({"entries": [{"index": 5, "grb": 227}, {"set": 2, "paper": true, "colour": 1, "grb": 3}]});
    let a = r.approvals(&ws, "ulaplus_palette", &input);
    assert!(matches!(&a[0].kind, ApprovalKind::CreateFile { path } if path == "palette.asm"));
    assert!(a[0].summary.contains("2 ULAplus entries"), "{}", a[0].summary);
    assert_eq!(a[0].proposal.as_ref().unwrap().pictures.len(), 1);
    assert!(!call(&r, &mut ws, "ulaplus_palette", input).is_error);
    let p = Palette::from_asm(&std::fs::read_to_string(dir.join("palette.asm")).unwrap(), "up_palette").unwrap();
    let mut want = Palette::default();
    want.0[5] = 227;
    want.0[Palette::index(2, true, 1)] = 3;
    assert_eq!(p, want);
    // A broken block is an error that says why.
    std::fs::write(dir.join("palette.asm"), "up_palette:\n        db 1,2,3\n").unwrap();
    let out = call(&r, &mut ws, "ulaplus_palette", json!({}));
    assert!(out.is_error && out.text_content().contains("3 entries, a palette has 64"), "{}", out.text_content());
}
