//! The graphics studio tools (gfx_*) on a project, as a model would call
//! them: no model involved (the calls are scripted), no network.

use std::path::PathBuf;

use ferrite_ai::tools::{ApprovalKind, Effect, Registry};
use ferrite_ai::{Content, Workspace};
use serde_json::{Value, json};

fn tmp(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-assets-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn swarm() -> String {
    std::fs::read_to_string(format!("{}/../../games/swarm/gfx/swarm.anim", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn call(r: &Registry, ws: &mut Workspace, name: &str, input: Value) -> ferrite_ai::ToolOutput {
    let out = r.call(ws, name, &input);
    eprintln!("--- {name} {input}\n{}", out.text_content());
    out
}

fn ok(r: &Registry, ws: &mut Workspace, name: &str, input: Value) -> ferrite_ai::ToolOutput {
    let out = call(r, ws, name, input);
    assert!(!out.is_error, "{name} failed: {}", out.text_content());
    out
}

fn png_size(out: &ferrite_ai::ToolOutput) -> (u32, u32) {
    let png = out.images().next().expect("an image");
    let img = zx_gfx::Image::decode_png(png).unwrap();
    for c in &out.content {
        if let Content::Image { width, height, .. } = c {
            assert_eq!((*width, *height), (img.width as u32, img.height as u32));
        }
    }
    (img.width as u32, img.height as u32)
}

fn project() -> (PathBuf, Workspace) {
    // A folder per call: the tests run in parallel.
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = tmp(&format!("p{}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::create_dir_all(dir.join("gfx")).unwrap();
    std::fs::write(dir.join("gfx/swarm.anim"), swarm()).unwrap();
    std::fs::write(dir.join("gfx/style.txt"), "format 1\ntarget 48k\nsprite 16x16\noutline mask\nlight top-left\npaper 0\nink 7\nbudget draw 5%\n").unwrap();
    let ws = Workspace::new(&dir).unwrap();
    (dir, ws)
}

#[test]
fn the_tools_are_registered_with_their_effects() {
    let r = Registry::new();
    for (n, e) in [("gfx_list", Effect::ReadOnly), ("gfx_read", Effect::ReadOnly), ("gfx_render", Effect::ReadOnly), ("gfx_critique", Effect::ReadOnly), ("gfx_propose", Effect::Writes)] {
        let t = r.get(n).unwrap_or_else(|| panic!("{n} missing"));
        assert_eq!(t.effect, e, "{n}");
        assert_eq!(t.schema.get("additionalProperties"), Some(&json!(false)));
    }
    // An invalid proposal asks nothing (the tool fails and says why).
    let (_, ws) = project();
    assert!(r.approvals(&ws, "gfx_propose", &json!({"file": "gfx/swarm.anim", "summary": "x"})).is_empty());
}

#[test]
fn list_read_render_critique() {
    let r = Registry::new();
    let (_, mut ws) = project();
    let l = ok(&r, &mut ws, "gfx_list", json!({})).text_content();
    assert!(l.contains("gfx/swarm.anim: format 1"), "{l}");
    assert!(l.contains("image keeper 16x12"), "{l}");
    assert!(l.contains("anim mite_flap"), "{l}");
    assert!(l.contains("Style sheet gfx/style.txt") && l.contains("light from the top-left"), "{l}");

    let t = ok(&r, &mut ws, "gfx_read", json!({"file": "gfx/swarm.anim", "items": ["mite_a"]})).text_content();
    assert!(t.starts_with("image mite_a 16 8 hot 8 4"), "{t}");
    assert_eq!(t.lines().filter(|l| l.starts_with('|')).count(), 8);
    let whole = ok(&r, &mut ws, "gfx_read", json!({"file": "gfx/swarm.anim"})).text_content();
    assert_eq!(whole, swarm(), "the whole file, as it is");
    assert!(call(&r, &mut ws, "gfx_read", json!({"file": "gfx/swarm.anim", "items": ["nope"]})).is_error);
    assert!(call(&r, &mut ws, "gfx_read", json!({"file": "../x.anim"})).is_error);

    let img = ok(&r, &mut ws, "gfx_render", json!({"file": "gfx/swarm.anim", "item": "keeper", "scale": 2}));
    assert_eq!(png_size(&img), (32, 24));
    // Side by side: 48K, Timex hi-colour, hi-res (whole cells, a gap of 4x scale).
    let cmp = ok(&r, &mut ws, "gfx_render", json!({"file": "gfx/swarm.anim", "item": "keeper", "scale": 2, "compare": ["48k", "timex-hicolour", "timex-hires"]}));
    assert!(cmp.text_content().contains("Timex TC2048"), "{}", cmp.text_content());
    assert_eq!(png_size(&cmp), (16 * 2 * 3 + 2 * 8, 16 * 2));
    let anim = ok(&r, &mut ws, "gfx_render", json!({"file": "gfx/swarm.anim", "item": "mite_flap", "scale": 1, "vision": "deuteranopia"}));
    assert!(anim.text_content().contains("mite_a (4 frames)") && anim.text_content().contains("Deuteranopia"));
    assert_eq!(png_size(&anim), (16 + 4 + 16, 8));

    let c = ok(&r, &mut ws, "gfx_critique", json!({"file": "gfx/swarm.anim", "item": "mite_flap"})).text_content();
    assert!(c.contains("clash: 0 of"), "{c}");
    assert!(c.contains("frame change"), "{c}");
    assert!(c.contains("draw: ") && c.contains("69,888 T frame"), "{c}");
    assert!(c.contains("ZX0"), "{c}");
    let c = ok(&r, &mut ws, "gfx_critique", json!({"file": "gfx/swarm.anim", "item": "warden_a", "target": "pentagon"})).text_content();
    assert!(c.contains("71,680 T frame"), "{c}");
    // spr2_blit's cost line (K4): 24 x 16 at a shifted position.
    assert!(c.contains("3,948-4,064 T each frame it is drawn"), "{c}");
}

#[test]
fn a_proposal_is_shown_before_it_is_written() {
    let r = Registry::new();
    let (dir, mut ws) = project();
    let before = std::fs::read_to_string(dir.join("gfx/swarm.anim")).unwrap();
    let items = "image mite_a 16 8 hot 8 4 box -6 -3 12 7 shifts 4 outline
|##            ##|
| ##   ####   ## |
|  ## #....# ##  |
|   ##.####.##   |
|    #.#..#.#    |
|     #....#     |
|      ####      |
|       ##       |
";
    let input = json!({"file": "gfx/swarm.anim", "summary": "frown on mite_a", "items": items});
    // What the designer's approval card gets: the text diff and pictures.
    let reqs = r.approvals(&ws, "gfx_propose", &input);
    assert_eq!(reqs.len(), 1);
    let q = &reqs[0];
    assert_eq!(q.kind, ApprovalKind::OverwriteFile { path: "gfx/swarm.anim".into() });
    assert!(q.summary.contains("frown on mite_a") && q.summary.contains("changed mite_a: 2 pixels"), "{}", q.summary);
    let p = q.proposal.as_ref().expect("a proposal");
    assert_eq!(p.before.as_deref(), Some(before.as_bytes()));
    let after = String::from_utf8(p.after.clone()).unwrap();
    // Only mite_a's changed row differs: comments and layout stay.
    let changed: Vec<(&str, &str)> = before.lines().zip(after.lines()).filter(|(a, b)| a != b).collect();
    assert_eq!(changed, vec![("|   ##.#..#.##   |", "|   ##.####.##   |")]);
    assert_eq!(p.pictures.len(), 1);
    let pic = &p.pictures[0];
    assert_eq!(pic.label, "mite_a (changed)");
    assert!(pic.note.starts_with("2 pixels; +0 bytes"), "{}", pic.note);
    let (b, a) = (zx_gfx::Image::decode_png(pic.before.as_ref().unwrap()).unwrap(), zx_gfx::Image::decode_png(pic.after.as_ref().unwrap()).unwrap());
    assert_eq!((b.width, b.height, a.width, a.height), (64, 32, 64, 32));
    assert_eq!(std::fs::read_to_string(dir.join("gfx/swarm.anim")).unwrap(), before, "asking changes nothing");

    // Accepted: the tool runs and writes exactly what the card showed.
    let out = ok(&r, &mut ws, "gfx_propose", input.clone()).text_content();
    assert!(out.contains("Changed gfx/swarm.anim: frown on mite_a"), "{out}");
    assert_eq!(std::fs::read_to_string(dir.join("gfx/swarm.anim")).unwrap(), after);

    // Mistakes come back to the model; nothing is asked or written.
    for bad in [
        json!({"file": "gfx/swarm.anim", "summary": "drop a used frame", "remove": ["mite_b"]}),
        json!({"file": "gfx/swarm.anim", "summary": "huge", "items": "image big 99 8 hot 0 0 box 0 0 1 1 shifts 8\n"}),
        json!({"file": "gfx/notes.txt", "summary": "x", "items": ""}),
        json!({"file": "../out.zxa", "summary": "x", "items": ""}),
    ] {
        assert!(r.approvals(&ws, "gfx_propose", &bad).is_empty());
        let o = call(&r, &mut ws, "gfx_propose", bad);
        assert!(o.is_error);
    }
    assert_eq!(std::fs::read_to_string(dir.join("gfx/swarm.anim")).unwrap(), after);

    // A new file (a picture with no before), and a rename.
    let input = json!({"file": "gfx/new.zxa", "summary": "a spark", "items": "image spark 8 4 hot 4 2 box -3 -1 6 3 shifts 8\n|...##...|\n|..####..|\n|..####..|\n|...##...|\n", "preview": true});
    let q = &r.approvals(&ws, "gfx_propose", &input)[0];
    assert_eq!(q.kind, ApprovalKind::CreateFile { path: "gfx/new.zxa".into() });
    let p = q.proposal.as_ref().unwrap();
    assert!(p.before.is_none() && p.pictures[0].before.is_none() && p.pictures[0].label == "spark (added)");
    let out = ok(&r, &mut ws, "gfx_propose", input);
    assert!(out.images().next().is_some());
    let l = ok(&r, &mut ws, "gfx_list", json!({})).text_content();
    assert!(l.contains("gfx/new.zxa: format 2") && l.contains("image spark 8x4"), "{l}");
    ok(&r, &mut ws, "gfx_propose", json!({"file": "gfx/swarm.anim", "summary": "clearer name", "rename": [{"from": "keeper", "to": "hive_keeper"}]}));
    let t = ok(&r, &mut ws, "gfx_read", json!({"file": "gfx/swarm.anim", "items": ["hive_keeper"]})).text_content();
    assert!(t.starts_with("image hive_keeper 16 12"), "{t}");
}

/// U5.1: the pixel editor's operations through gfx_pixel_info and
/// gfx_edit (approval card, then one write), on the U5.1 demo file
/// (original art, crates/zx-assets/tests/fixtures/pixel).
#[test]
fn pixel_editor_operations() {
    let r = Registry::new();
    let demo = format!("{}/../zx-assets/tests/fixtures/pixel", env!("CARGO_MANIFEST_DIR"));
    let dir = tmp("pixel");
    std::fs::create_dir_all(dir.join("gfx")).unwrap();
    std::fs::copy(format!("{demo}/u51.zxa"), dir.join("gfx/u51.zxa")).unwrap();
    std::fs::copy(format!("{demo}/sunset.png"), dir.join("gfx/sunset.png")).unwrap();
    let mut ws = Workspace::new(&dir).unwrap();
    assert_eq!(r.get("gfx_pixel_info").unwrap().effect, Effect::ReadOnly);
    assert_eq!(r.get("gfx_edit").unwrap().effect, Effect::Writes);
    let info = |ws: &mut Workspace, item: &str| ok(&r, ws, "gfx_pixel_info", json!({"file": "gfx/u51.zxa", "item": item})).text_content();
    let t = info(&mut ws, "robot_a");
    assert!(t.contains("8 pre-shifted copies") && t.contains("784 bytes"), "{t}");
    let t = info(&mut ws, "walls");
    assert!(t.contains("3 duplicates") && t.contains("tile 1 is tile 0"), "{t}");
    let t = info(&mut ws, "title");
    assert!(t.contains("768 bytes") && t.contains("33:"), "{t}");
    let t = info(&mut ws, "loading");
    assert!(t.contains("6912 bytes as a file") && t.contains("loads from tape in"), "{t}");

    let file = || std::fs::read_to_string(dir.join("gfx/u51.zxa")).unwrap();
    let before = file();
    // A flip (the robot is symmetric left-right: upside down): the card
    // first (with pictures), nothing written yet.
    let flip = json!({"file": "gfx/u51.zxa", "item": "robot_a", "op": "flip_v"});
    let q = r.approvals(&ws, "gfx_edit", &flip);
    assert_eq!(q.len(), 1, "{}", call(&r, &mut ws, "gfx_edit", flip.clone()).text_content());
    assert!(q[0].summary.contains("robot_a: flip_v"), "{}", q[0].summary);
    assert_eq!(q[0].proposal.as_ref().unwrap().pictures.len(), 1);
    assert_eq!(file(), before);
    ok(&r, &mut ws, "gfx_edit", flip.clone());
    assert_ne!(file(), before);
    ok(&r, &mut ws, "gfx_edit", flip);
    // Flipped twice: the same items (an outline image's rows are written
    // again with '.' only where the ink encloses paper: the same mask).
    let parse = |t: &str| zx_assets::text::parse(t).unwrap().items;
    assert_eq!(parse(&file()), parse(&before), "flipped twice: as it was");
    // Wrap a glyph, colour a tile, remove the duplicates, a mask.
    ok(&r, &mut ws, "gfx_edit", json!({"file": "gfx/u51.zxa", "item": "title", "op": "wrap", "plane": 65, "dx": 1}));
    ok(&r, &mut ws, "gfx_edit", json!({"file": "gfx/u51.zxa", "item": "walls", "op": "colour", "plane": 4, "ink": 2, "bright": true}));
    ok(&r, &mut ws, "gfx_edit", json!({"file": "gfx/u51.zxa", "item": "walls", "op": "dedupe_tiles"}));
    // The stone in red is no longer its upside-down twin: 4 tiles stay.
    let t = info(&mut ws, "walls");
    assert!(t.contains("4 tiles of 8x8, 0 duplicates"), "{t}");
    ok(&r, &mut ws, "gfx_edit", json!({"file": "gfx/u51.zxa", "item": "robot_c", "op": "mask", "mask": "ink"}));
    // A picture to a screen, then its SCREEN$ read back.
    ok(&r, &mut ws, "gfx_edit", json!({"file": "gfx/u51.zxa", "item": "sunset", "op": "convert_picture", "from": "gfx/sunset.png", "dither": "auto"}));
    let t = info(&mut ws, "sunset");
    assert!(t.contains("0 clash cells"), "{t}");
    let out = ok(&r, &mut ws, "gfx_edit", json!({"file": "gfx/u51.zxa", "item": "sky", "op": "cut_tiles", "from": "loading"})).text_content();
    assert!(out.contains("tiles cut from loading (768 map cells)"), "{out}");
    assert!(info(&mut ws, "sky").contains(", 0 duplicates"));
    // Mistakes come back; nothing is asked.
    for bad in [
        json!({"file": "gfx/u51.zxa", "item": "nothing", "op": "flip_h"}),
        json!({"file": "gfx/u51.zxa", "item": "walls", "op": "mask"}),
        json!({"file": "gfx/u51.zxa", "item": "walls", "op": "dedupe_tiles"}),
        json!({"file": "gfx/u51.zxa", "item": "loading", "op": "convert_picture", "from": "gfx/sunset.png"}),
        json!({"file": "gfx/u51.zxa", "item": "robot_a", "op": "colour"}),
    ] {
        assert!(r.approvals(&ws, "gfx_edit", &bad).is_empty(), "{bad}");
        assert!(call(&r, &mut ws, "gfx_edit", bad).is_error);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
