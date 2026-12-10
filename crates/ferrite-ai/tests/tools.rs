//! The tool registry against the real emulator and the real build chain.

use std::path::PathBuf;

use ferrite_ai::tools::{ApprovalKind, ApprovalRequest, Registry};
use ferrite_ai::{Content, Workspace};
use serde_json::{Value, json};

fn tmp(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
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

fn png_size(png: &[u8]) -> (u32, u32) {
    assert_eq!(&png[1..4], b"PNG");
    (u32::from_be_bytes(png[16..20].try_into().unwrap()), u32::from_be_bytes(png[20..24].try_into().unwrap()))
}

#[test]
fn every_schema_is_strict() {
    let r = Registry::new();
    fn check(v: &Value, at: &str) {
        if let Some(o) = v.as_object() {
            if o.get("type") == Some(&json!("object")) || o.get("type").and_then(Value::as_array).is_some_and(|a| a.contains(&json!("object"))) {
                assert_eq!(o.get("additionalProperties"), Some(&json!(false)), "{at} lacks additionalProperties: false");
            }
            for (k, x) in o {
                check(x, &format!("{at}.{k}"));
            }
        } else if let Some(a) = v.as_array() {
            for x in a {
                check(x, at);
            }
        }
    }
    let mut names = std::collections::HashSet::new();
    for t in r.tools() {
        assert!(names.insert(t.name), "duplicate {}", t.name);
        assert!(t.description.len() > 40, "{} needs a real description", t.name);
        assert!(t.name.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
        check(&t.schema, t.name);
    }
    assert!(r.tools().len() >= 25);
}

#[test]
fn studio_manual_lists_bundled_topics_and_pages_the_real_reference() {
    let r = Registry::new();
    let mut ws = Workspace::new(tmp("manual")).unwrap();
    let list = ok(&r, &mut ws, "read_manual", json!({}));
    for topic in ["studio", "music", "graphics", "project", "compiler", "debugger", "c-user", "c-reference", "basic-user", "basic-reference", "kit-user", "kit-reference"] {
        assert!(list.contains(topic));
    }
    let page = ok(&r, &mut ws, "read_manual", json!({"topic":"music", "start_line":1, "line_count":1}));
    assert!(page.contains("(lines 1–1 of ") && page.ends_with("# zx-music\n"));
    assert!(r.call(&mut ws, "read_manual", &json!({"topic":"../private.txt"})).is_error);
    assert!(r.call(&mut ws, "read_manual", &json!({"topic":"music", "start_line":100000})).is_error);
}

#[test]
fn studio_view_uses_only_the_current_message_attachment() {
    let r = Registry::new();
    let mut ws = Workspace::new(tmp("studio-view")).unwrap();
    let view = |ws: &mut Workspace| r.call(ws, "studio_view", &json!({}));
    assert!(view(&mut ws).text_content().contains("No Studio window"));
    let png = zx_gfx::Image::filled(5, 3, [13, 59, 31, 255]).encode_png();
    ws.set_studio_view(Some(png.clone()));
    let out = view(&mut ws);
    assert!(!out.is_error);
    assert!(matches!(out.content.last(), Some(Content::Image { png: bytes, width: 5, height: 3 }) if bytes == &png));
    ws.set_studio_view(None);
    assert_eq!(view(&mut ws).images().count(), 0);
    ws.set_studio_view(Some(vec![0; 24]));
    assert!(view(&mut ws).is_error);
}

#[test]
fn invalid_input_is_an_error_result() {
    let r = Registry::new();
    let mut ws = Workspace::new(tmp("invalid")).unwrap();
    let out = r.call(&mut ws, "run_frames", &json!({"frames": "ten"}));
    assert!(out.is_error);
    assert!(out.text_content().contains("expected integer"));
    let out = r.call(&mut ws, "run_frames", &json!({"frames": 1, "bogus": 1}));
    assert!(out.is_error && out.text_content().contains("unknown field 'bogus'"));
    let out = r.call(&mut ws, "no_such_tool", &json!({}));
    assert!(out.is_error);
}

#[test]
fn basic_print_2_plus_2() {
    let r = Registry::new();
    let mut ws = Workspace::new(tmp("basic")).unwrap();
    let t = ok(&r, &mut ws, "type_text", json!({"text": "PRINT 2+2"}));
    assert!(t.lines().any(|l| l.trim_end().ends_with("|4")), "{t}");
    assert!(t.contains("0 OK"), "{t}");
    let t = ok(&r, &mut ws, "screen_text", json!({}));
    assert!(t.contains(" 0|4"), "{t}");
    // A small program with FOR/TO/NEXT, strings and keywords.
    ok(&r, &mut ws, "type_text", json!({"text": "10 FOR i=1 TO 3: PRINT \"Hi \";i: NEXT i\nRUN"}));
    let t = ok(&r, &mut ws, "screen_text", json!({}));
    assert!(t.contains("Hi 1") && t.contains("Hi 3"), "{t}");
    // Statements must start with a keyword on the 48K.
    assert!(call(&r, &mut ws, "type_text", json!({"text": "a=1"})).is_error);
}

#[test]
fn basic_on_the_128k() {
    let r = Registry::new();
    let mut ws = Workspace::new(tmp("basic128")).unwrap();
    ok(&r, &mut ws, "machine_reset", json!({"model": "128k"}));
    ok(&r, &mut ws, "run_frames", json!({"frames": 120}));
    // type_text chooses 128 BASIC from the menu by itself.
    let t = ok(&r, &mut ws, "type_text", json!({"text": "print 6*7"}));
    assert!(t.contains("selected 128 BASIC"), "{t}");
    assert!(t.contains("42"), "{t}");
    let t = ok(&r, &mut ws, "type_text", json!({"text": "print \"Ok \";2*3"}));
    assert!(t.contains("Ok 6"), "{t}");
}

#[test]
fn minimal_project_end_to_end() {
    let r = Registry::new();
    let dir = tmp("minimal");
    let mut ws = Workspace::new(&dir).unwrap();
    let t = ok(&r, &mut ws, "new_project", json!({"name": "dodger", "title": "Dodger", "template": "minimal"}));
    assert!(t.contains("the template builds"), "{t}");
    assert!(dir.join("ferrite-game.toml").is_file() && dir.join("game.asm").is_file() && dir.join("DESIGN.md").is_file());
    // A second new_project refuses to overwrite.
    assert!(call(&r, &mut ws, "new_project", json!({"name": "x"})).is_error);

    let t = ok(&r, &mut ws, "assemble", json!({"listing": {"from_line": 1, "to_line": 20}}));
    assert!(t.contains("entry 8000 (start)"), "{t}");
    assert!(t.contains("main_loop"), "{t}");

    let t = ok(&r, &mut ws, "build", json!({}));
    assert!(t.contains("build/dodger.tap") && t.contains("build/dodger.tzx"), "{t}");
    assert!(dir.join("build/dodger.tap").is_file());

    let out = call(&r, &mut ws, "run_build", json!({"frames_after": 60, "screenshot": true}));
    let t = out.text_content();
    assert!(!out.is_error, "{t}");
    assert!(t.contains("entry 8000 reached"), "{t}");
    assert!(t.contains("DODGER"), "{t}");
    assert!(t.contains("Q A O P TO MOVE"), "{t}");
    let png = out.images().next().expect("screenshot");
    assert_eq!(png_size(png), (352, 296), "screenshots are 1x by default");
    // The picture shows the game: the bright yellow title on row 0 and
    // the bright cyan player in cell (15, 12) (1x scale, 48-pixel border).
    let img = zx_gfx::Image::decode_png(png).unwrap();
    let has = |x0: usize, y0: usize, w: usize, h: usize, rgb: [u8; 3]| {
        (y0..y0 + h).any(|y| (x0..x0 + w).any(|x| img.rgb(x, y) == rgb))
    };
    assert!(has(48, 48, 256, 8, [255, 255, 0]), "no yellow title");
    assert!(has(48 + 15 * 8, 48 + 12 * 8, 8, 8, [0, 255, 255]), "no cyan player");
    assert!(!has(48, 48 + 8, 256, 8 * 11, [0, 255, 255]), "cyan above the player");
    // Bigger on request, for every tool that takes a screenshot.
    let out = call(&r, &mut ws, "screenshot", json!({"scale": 2}));
    assert_eq!(png_size(out.images().next().unwrap()), (704, 592));
    let out = call(&r, &mut ws, "run_frames", json!({"frames": 1, "screenshot": true, "scale": 3}));
    assert_eq!(png_size(out.images().next().unwrap()), (1056, 888));
    let out = call(&r, &mut ws, "run_frames", json!({"frames": 1, "screenshot": true}));
    assert_eq!(png_size(out.images().next().unwrap()), (352, 296));

    // Play: hold P for a while, the player moves right (its attribute
    // cell, bright cyan, moves from column 15).
    let attr_col = |ws: &Workspace| (0..32).find(|c| ws.machine.peek(0x5800 + 12 * 32 + c) == 0x45);
    assert_eq!(attr_col(&ws), Some(15));
    ok(&r, &mut ws, "run_frames", json!({"frames": 40, "inputs": [{"keys": ["P"], "frames": 40}]}));
    let c = attr_col(&ws).unwrap();
    assert!(c > 15, "player at column {c}");

    // The frame budget of a HALT-synchronised loop: mostly halted.
    let t = ok(&r, &mut ws, "frame_budget", json!({"frames": 50, "inputs": [{"keys": ["O"], "frames": 50}]}));
    assert!(t.contains("50 frames measured (69888 T-states each)"), "{t}");
    assert!(t.contains("frames with no HALT at all: 0"), "{t}");
    let busy: f64 = t.split("busy: avg ").nth(1).unwrap().split('%').next().unwrap().parse().unwrap();
    assert!(busy > 0.5 && busy < 30.0, "busy {busy}%");

    // Debugging with labels from the build.
    let t = ok(&r, &mut ws, "debug_run", json!({"breakpoints": ["main_loop"], "max_frames": 5}));
    assert!(t.contains("breakpoint at"), "{t}");
    assert!(t.contains("PC=") && t.contains("(main_loop)"), "{t}");
    let t = ok(&r, &mut ws, "step", json!({"count": 3}));
    assert!(t.contains("HALT"), "{t}");
    // Step over: HALT and CALL read_keys each count as one step.
    ok(&r, &mut ws, "debug_run", json!({"breakpoints": ["main_loop"], "max_frames": 5}));
    let t = ok(&r, &mut ws, "step", json!({"count": 2, "over": true}));
    assert!(t.contains("HALT") && t.contains("CALL"), "{t}");
    let after_call = ws.symbol("main_loop").unwrap() + 1 + 3;
    assert_eq!(ws.machine.cpu().pc, after_call, "{t}");
    // until_text stops a run early.
    let t = ok(&r, &mut ws, "run_frames", json!({"frames": 500, "until_text": "TO MOVE"}));
    assert!(t.contains("ran 5 of 500 frames") && t.contains("appeared"), "{t}");
    let t = ok(&r, &mut ws, "read_memory", json!({"address": "px", "length": 2}));
    assert!(t.contains("; px"), "{t}");
    let t = ok(&r, &mut ws, "disassemble", json!({"address": "start", "count": 4}));
    assert!(t.contains("start:") && t.contains("XOR A"), "{t}");
    ok(&r, &mut ws, "write_memory", json!({"address": "px", "bytes": [3]}));
    assert_eq!(ws.machine.peek(ws.symbol("px").unwrap()), 3);

    // Save, change, restore.
    ok(&r, &mut ws, "save_state", json!({"name": "before", "file": "snap/before.szx"}));
    assert!(dir.join("snap/before.szx").is_file());
    let frame = ws.machine.frame_count();
    ok(&r, &mut ws, "run_frames", json!({"frames": 25}));
    ok(&r, &mut ws, "restore_state", json!({"name": "before"}));
    assert_eq!(ws.machine.frame_count(), frame);
    assert!(call(&r, &mut ws, "restore_state", json!({"name": "nope"})).is_error);

    let t = ok(&r, &mut ws, "registers", json!({}));
    assert!(t.contains("IM=1"), "{t}");
    let t = ok(&r, &mut ws, "project_info", json!({}));
    assert!(t.contains("dodger") && t.contains("game.asm"), "{t}");
}

#[test]
fn assembler_errors_point_at_the_file_and_line() {
    let r = Registry::new();
    let dir = tmp("errors");
    let mut ws = Workspace::new(&dir).unwrap();
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(dir.join("main.asm"), "  org $8000\nstart: call helper\n  ret\n  include \"lib/util.asm\"\n  end start\n").unwrap();
    std::fs::write(dir.join("lib/util.asm"), "helper:\n  ld a,1\n  ldd a,(hl)\n  include \"more.asm\"\n").unwrap();
    std::fs::write(dir.join("lib/more.asm"), "  ret\n").unwrap();
    let out = call(&r, &mut ws, "assemble", json!({"path": "main.asm"}));
    assert!(out.is_error);
    let t = out.text_content();
    assert!(t.contains("lib/util.asm:3:"), "{t}");
    assert!(t.contains("ldd a,(hl)"), "{t}");
    std::fs::write(dir.join("lib/util.asm"), "helper:\n  ld a,1\n  include \"more.asm\"\n").unwrap();
    let t = ok(&r, &mut ws, "assemble", json!({"path": "main.asm", "run": true}));
    assert!(t.contains("+2 included files"), "{t}");
    assert!(t.contains("PC set to 8000"), "{t}");
    // An include may not leave the project.
    std::fs::write(dir.join("main.asm"), "  include \"../../etc/passwd\"\n").unwrap();
    let out = call(&r, &mut ws, "assemble", json!({"path": "main.asm"}));
    assert!(out.is_error && out.text_content().contains("outside the project"), "{}", out.text_content());
}

#[test]
fn kit_project_builds_and_runs() {
    let r = Registry::new();
    let dir = tmp("kit");
    let mut ws = Workspace::new(&dir).unwrap();
    if ws.kit_dir.is_none() {
        eprintln!("no Game Kit in this tree: skipped");
        return;
    }
    let t = ok(&r, &mut ws, "new_project", json!({"name": "kitgame", "title": "Kit Game"}));
    assert!(t.contains("the template builds"), "{t}");
    if !t.contains("created a kit project") {
        // The kit changed incompatibly; new_project fell back (and said so).
        assert!(t.contains("minimal template was used"), "{t}");
        eprintln!("kit template fell back: {t}");
        return;
    }
    assert!(dir.join("kit/core.asm").is_file());
    let out = call(&r, &mut ws, "run_build", json!({"frames_after": 50, "screenshot": true}));
    let t = out.text_content();
    assert!(!out.is_error, "{t}");
    assert!(t.contains("KIT GAME"), "{t}");
    assert!(out.images().count() == 1);
}

#[test]
fn graphics_tools() {
    let r = Registry::new();
    let dir = tmp("gfx");
    let mut ws = Workspace::new(&dir).unwrap();
    // A two-colour test picture.
    let mut img = zx_gfx::Image::filled(64, 48, [0, 0, 0, 255]);
    img.fill_rect(8, 8, 24, 16, [255, 255, 0, 255]);
    std::fs::write(dir.join("pic.png"), img.encode_png()).unwrap();
    let out = call(&r, &mut ws, "convert_image", json!({"source": "pic.png", "output": "gfx/pic.scr", "asm_output": "gfx/pic.asm", "fit": "stretch", "preview": true}));
    assert!(!out.is_error);
    assert_eq!(std::fs::read(dir.join("gfx/pic.scr")).unwrap().len(), 6912);
    assert_eq!(png_size(out.images().next().unwrap()), (512, 384));
    let out = call(
        &r,
        &mut ws,
        "make_graphics",
        json!({
            "output": "gfx/sprites.asm",
            "preview": true,
            "items": [
                {"name": "ship", "kind": "sprite", "rows": ["  ##  ", " #..# ", "######"], "preshift": 8},
                {"name": "wall", "kind": "tile", "rows": ["########", "#......#", "#......#", "########"], "attr": 0x42},
                {"name": "font", "kind": "font", "glyphs": [{"char": "A", "rows": [".####.", "#....#", "######", "#....#"]}]},
                {"name": "glyphs", "kind": "kit_glyphs", "tiles": [["########", "#......#"], ["#.#.#.#."]]}
            ]
        }),
    );
    assert!(!out.is_error, "{}", out.text_content());
    assert!(out.images().count() == 1);
    let src = std::fs::read_to_string(dir.join("gfx/sprites.asm")).unwrap();
    let a = z80_asm::assemble(&format!("  org $8000\n{src}")).unwrap();
    let ship = a.symbol("ship").unwrap();
    assert_eq!(ship, 0x8000);
    assert!(a.symbol("ship_0").is_some() && a.symbol("ship_7").is_some());
    let glyphs = a.symbol("glyphs").unwrap();
    // Line 0 of glyph 'A' (65) in the planes is the ROM's.
    assert_eq!(a.bytes_at(glyphs + 65), Some(ferrite_ai::ocr::rom_font()[(65 - 32) * 8]));
    assert_eq!(a.bytes_at(glyphs + 128), Some(0xFF));
    assert_eq!(a.bytes_at(glyphs + 256 + 128), Some(0x81));
}

#[test]
fn music_tool() {
    let r = Registry::new();
    let dir = tmp("music");
    let mut ws = Workspace::new(&dir).unwrap();
    ok(&r, &mut ws, "music", json!({"action": "example"}));
    let t = ok(&r, &mut ws, "music", json!({"action": "check"}));
    assert!(t.contains("is valid"), "{t}");
    let t = ok(&r, &mut ws, "music", json!({"action": "preview", "frames": 100}));
    assert!(t.contains("C-4"), "{t}");
    let t = ok(&r, &mut ws, "music", json!({"action": "export"}));
    assert!(t.contains("pt3_init"), "{t}");
    assert!(dir.join("music/song.pt3").is_file() && dir.join("music/pt3player.asm").is_file());
    std::fs::write(dir.join("music/bad.txt"), "[song]\nspeed = banana\n").unwrap();
    assert!(call(&r, &mut ws, "music", json!({"action": "check", "path": "music/bad.txt"})).is_error);
}

#[test]
fn files_and_approvals() {
    let r = Registry::new();
    let dir = tmp("files");
    let mut ws = Workspace::new(&dir).unwrap();
    let a = r.approvals(&ws, "write_file", &json!({"path": "notes/a.txt", "content": "x"}));
    assert_eq!(a[0].kind, ApprovalKind::CreateFile { path: "notes/a.txt".into() });
    ok(&r, &mut ws, "write_file", json!({"path": "notes/a.txt", "content": "one\ntwo\nthree\ntwo\n"}));
    let a = r.approvals(&ws, "patch_file", &json!({"path": "notes/a.txt", "old": "x", "new": "y"}));
    assert_eq!(a[0].kind, ApprovalKind::OverwriteFile { path: "notes/a.txt".into() });
    let t = ok(&r, &mut ws, "read_file", json!({"path": "notes/a.txt", "start_line": 2, "max_lines": 1}));
    assert!(t.contains("    2|two") && t.contains("[lines 2-2 of 4]"), "{t}");
    assert!(call(&r, &mut ws, "patch_file", json!({"path": "notes/a.txt", "old": "two", "new": "2"})).text_content().contains("occurs 2 times"));
    ok(&r, &mut ws, "patch_file", json!({"path": "notes/a.txt", "old": "three\n", "new": "3\n"}));
    ok(&r, &mut ws, "patch_file", json!({"path": "notes/a.txt", "old": "two", "new": "2", "replace_all": true}));
    assert_eq!(std::fs::read_to_string(dir.join("notes/a.txt")).unwrap(), "one\n2\n3\n2\n");
    let t = ok(&r, &mut ws, "list_files", json!({}));
    assert!(t.contains("notes/a.txt  10"), "{t}");
    let a = r.approvals(&ws, "run_frames", &json!({"frames": 20000}));
    assert!(matches!(a[0].kind, ApprovalKind::LongRun { frames: 20000 }));
    assert!(r.approvals(&ws, "run_frames", &json!({"frames": 20})).is_empty());
    // Screenshot shapes.
    let out = call(&r, &mut ws, "screenshot", json!({"scale": 1, "area": "paper"}));
    let Content::Image { png, width, height } = &out.content[1] else { panic!() };
    assert_eq!((*width, *height), (256, 192));
    assert_eq!(png_size(png), (256, 192));
}

/// read_file: short files whole, long ones as their start and an outline,
/// ranges cut at a character budget with where to continue.
#[test]
fn read_file_ranges_and_outline() {
    let r = Registry::new();
    let dir = tmp("read");
    let mut ws = Workspace::new(&dir).unwrap();
    std::fs::write(dir.join("short.asm"), "start:\n        ret\n").unwrap();
    let t = ok(&r, &mut ws, "read_file", json!({"path": "short.asm"}));
    assert_eq!(t, "    1|start:\n    2|        ret\n", "a short file whole, no notes");
    std::fs::write(dir.join("empty.txt"), "").unwrap();
    assert!(ok(&r, &mut ws, "read_file", json!({"path": "empty.txt"})).contains("(empty file)"));

    // 600 lines, a label every 50.
    let mut long = String::new();
    for i in 1..=600 {
        if i % 50 == 1 {
            long.push_str(&format!("part{}:\n", i / 50));
        } else {
            long.push_str(&format!("        ld a,{i}         ; a comment to make the line longer\n"));
        }
    }
    std::fs::write(dir.join("long.asm"), &long).unwrap();
    let t = ok(&r, &mut ws, "read_file", json!({"path": "long.asm"}));
    assert!(t.starts_with("    1|part0:\n"), "{t}");
    assert!(t.len() < 7_000, "the start of a long file, not all of it: {} chars", t.len());
    assert!(t.contains("of 600: the file is long") && t.contains("start_line"), "{t}");
    assert!(t.contains("1: part0, 51: part1, 101: part2") && t.contains("551: part11"), "the outline: {t}");
    assert!(!t.contains(".loop"), "{t}");

    let t = ok(&r, &mut ws, "read_file", json!({"path": "long.asm", "start_line": 51, "end_line": 53}));
    assert!(t.starts_with("   51|part1:\n   52|") && t.contains("   53|") && !t.contains("   54|"), "{t}");
    assert!(t.trim_end().ends_with("[lines 51-53 of 600]"), "{t}");
    let t = ok(&r, &mut ws, "read_file", json!({"path": "long.asm", "start_line": 590}));
    assert!(t.contains("  600|") && t.trim_end().ends_with("[lines 590-600 of 600]"), "{t}");
    // A big range stops at the budget, on a whole line, and says where to go on.
    let t = ok(&r, &mut ws, "read_file", json!({"path": "long.asm", "max_lines": 600}));
    assert!(t.len() <= 12_200, "{}", t.len());
    let tail = t.lines().last().unwrap();
    assert!(tail.starts_with("[lines 1-") && tail.contains("continue with start_line="), "{tail}");
    let next: usize = tail.rsplit('=').next().unwrap().trim_end_matches(']').parse().unwrap();
    assert!(t.contains(&format!("{:5}|", next - 1)) && !t.contains(&format!("{:5}|", next)), "{tail}");
    assert!(call(&r, &mut ws, "read_file", json!({"path": "long.asm", "start_line": 601})).is_error);
    assert!(call(&r, &mut ws, "read_file", json!({"path": "long.asm", "start_line": 9, "end_line": 3})).is_error);

    // Markdown: headings are the outline.
    let mut md = String::from("# Game\n");
    for i in 0..400 {
        if i % 100 == 0 {
            md.push_str(&format!("## Section {i}\n"));
        }
        md.push_str("Some design text that goes on for a while to make the file long.\n");
    }
    std::fs::write(dir.join("DESIGN.md"), &md).unwrap();
    let t = ok(&r, &mut ws, "read_file", json!({"path": "DESIGN.md"}));
    assert!(t.contains("Outline (line: heading):\n1: # Game\n2: ## Section 0\n"), "{t}");
}

/// patch_file: one edit (old/new) or several (edits), all or none.
#[test]
fn patch_file_several_edits() {
    let r = Registry::new();
    let dir = tmp("patch");
    let mut ws = Workspace::new(&dir).unwrap();
    std::fs::write(dir.join("g.asm"), "SPEED equ 1\nLIVES equ 3\nstart:\n        ld a,1\n        ld a,1\n        ret\n").unwrap();
    let edits = json!({"path": "g.asm", "edits": [
        {"old": "SPEED equ 1", "new": "SPEED equ 2"},
        {"old": "ld a,1", "new": "ld a,2", "replace_all": true},
        {"old": "LIVES equ 3\n", "new": "LIVES equ 5\nBALLS equ 2\n"}
    ]});
    // One approval for the file, whatever the number of edits.
    let a = r.approvals(&ws, "patch_file", &edits);
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].kind, ApprovalKind::OverwriteFile { path: "g.asm".into() });
    let t = ok(&r, &mut ws, "patch_file", edits);
    assert!(t.contains("3 edits, 4 replacements (at lines 1, 4, 2)") && t.contains("file now 7 lines"), "{t}");
    let text = std::fs::read_to_string(dir.join("g.asm")).unwrap();
    assert_eq!(text, "SPEED equ 2\nLIVES equ 5\nBALLS equ 2\nstart:\n        ld a,2\n        ld a,2\n        ret\n");

    // Edits apply in order: the second sees the first's result.
    ok(&r, &mut ws, "patch_file", json!({"path": "g.asm", "edits": [
        {"old": "BALLS equ 2", "new": "BALLS equ 3"}, {"old": "BALLS equ 3", "new": "BALLS equ 4"}]}));
    assert!(std::fs::read_to_string(dir.join("g.asm")).unwrap().contains("BALLS equ 4"));

    // All or none: a failing edit leaves the file as it was, and says which.
    let before = std::fs::read_to_string(dir.join("g.asm")).unwrap();
    let out = call(&r, &mut ws, "patch_file", json!({"path": "g.asm", "edits": [
        {"old": "SPEED equ 2", "new": "SPEED equ 9"}, {"old": "nothing like this", "new": "x"}]}));
    assert!(out.is_error);
    let t = out.text_content();
    assert!(t.contains("edit 2 of 2") && t.contains("not found") && t.contains("no edit was applied"), "{t}");
    let out = call(&r, &mut ws, "patch_file", json!({"path": "g.asm", "edits": [{"old": "ld a,2", "new": "ld a,3"}]}));
    assert!(out.is_error && out.text_content().contains("occurs 2 times"), "{}", out.text_content());
    assert_eq!(std::fs::read_to_string(dir.join("g.asm")).unwrap(), before);

    // The shapes: not both, not neither, strict items.
    assert!(call(&r, &mut ws, "patch_file", json!({"path": "g.asm", "old": "a", "new": "b", "edits": [{"old": "a", "new": "b"}]})).is_error);
    assert!(call(&r, &mut ws, "patch_file", json!({"path": "g.asm"})).text_content().contains("missing 'old'"));
    assert!(call(&r, &mut ws, "patch_file", json!({"path": "g.asm", "edits": []})).is_error);
    assert!(call(&r, &mut ws, "patch_file", json!({"path": "g.asm", "edits": [{"find": "a", "replace": "b"}]})).is_error);
    // The single-edit shape still works.
    let t = ok(&r, &mut ws, "patch_file", json!({"path": "g.asm", "old": "SPEED equ 2", "new": "SPEED equ 3"}));
    assert!(t.contains("1 replacement (first at line 1)"), "{t}");
}

#[test]
fn beeper_effects_play_on_the_machine() {
    use zx_music::beeper::{BeeperTiming, Segment, SoundEffect};
    let r = Registry::new();
    let dir = tmp("sfx");
    let mut ws = Workspace::new(&dir).unwrap();
    let t = ok(&r, &mut ws, "sound_effect", json!({"action": "list"}));
    assert!(t.contains("coin:") && t.contains("frames blocked") && t.contains("no effects yet"), "{t}");
    ok(&r, &mut ws, "sound_effect", json!({"action": "set", "name": "pickup", "from_preset": "coin"}));
    let t = ok(
        &r,
        &mut ws,
        "sound_effect",
        json!({"action": "set", "name": "zap", "segments": [
            {"type": "sweep", "from_hz": 2000, "to_hz": 400, "ms": 40, "duty": 64},
            {"type": "noise", "from": 1, "to": 4, "ms": 10}
        ]}),
    );
    assert!(t.contains("added zap") && t.contains("sweep"), "{t}");
    assert!(call(&r, &mut ws, "sound_effect", json!({"action": "set", "name": "bad", "segments": [{"type": "tone", "ms": 5}]})).is_error);
    assert!(call(&r, &mut ws, "sound_effect", json!({"action": "set", "name": "9x", "from_preset": "jump"})).is_error);
    let t = ok(&r, &mut ws, "sound_effect", json!({"action": "preview", "name": "zap", "wav": true}));
    assert!(t.contains("zap: 5") || t.contains("zap: 4") || t.contains("zap: 6"), "{t}");
    let wav = std::fs::read(dir.join(".ferrite/sfx_zap.wav")).unwrap();
    assert_eq!(&wav[..4], b"RIFF");
    let t = ok(&r, &mut ws, "sound_effect", json!({"action": "export"}));
    assert!(t.contains("sound/beeper.asm") && t.contains("sfx_zap") && t.contains("sfx_pickup"), "{t}");
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("sound/effects.json")).unwrap()).unwrap();
    assert_eq!(saved["effects"].as_array().unwrap().len(), 2);

    // A program that plays the effect, then marks that it returned.
    std::fs::write(
        dir.join("main.asm"),
        "        org $8000\nstart:  ld hl,sfx_zap\n        call beep_play\n        ld a,$AA\n        ld (done),a\nhang:   jr hang\ndone:   db 0\n        include \"sound/beeper.asm\"\n        end start\n",
    )
    .unwrap();
    ok(&r, &mut ws, "assemble", json!({"path": "main.asm", "run": true}));
    // The model-facing check: a port watchpoint sees the engine's OUT.
    let t = ok(&r, &mut ws, "debug_run", json!({"watch": [{"kind": "out", "address": "$FE", "end": "$FF"}], "max_frames": 5}));
    assert!(t.contains("OUT to port") && t.contains("FE"), "{t}");
    // Every OUT to 0xFE, counted on the emulator, from a fresh start.
    ok(&r, &mut ws, "assemble", json!({"path": "main.asm", "run": true}));
    let done = ws.symbol("done").unwrap();
    ws.machine.set_watchpoints(&[zx::Watchpoint::port(zx::WatchKind::Out, 0xFE, 0xFF)]);
    let (mut outs, mut high, mut low) = (0usize, 0usize, 0usize);
    let start = ws.machine.frame_count();
    while ws.machine.peek(done) != 0xAA && ws.machine.frame_count() < start + 300 {
        let st = ws.machine.run_frame();
        if st.breakpoint
            && let Some(zx::StopReason::Watch { kind: zx::WatchKind::Out, value, .. }) = ws.machine.stop_reason()
        {
            outs += 1;
            if value & 0x10 != 0 { high += 1 } else { low += 1 }
        }
    }
    ws.machine.set_watchpoints(&[]);
    assert_eq!(ws.machine.peek(done), 0xAA, "the effect did not return");
    let expected = SoundEffect::new("zap", vec![Segment::sweep(2000.0, 400.0, 40.0, 64), Segment::noise(1, 4, 10.0)]);
    let model_outs = zx_music::beeper::render_outs(&expected.to_bytes().unwrap(), &BeeperTiming::SPECTRUM_48K, 0, 0).len();
    assert_eq!(outs, model_outs, "OUTs on the machine vs zx-music's model");
    assert!(high > 50 && low > 50, "speaker toggled {high} high / {low} low");
}

/// call_routine: one routine tested in one call (registers and memory in,
/// changes out, the machine put back), on tiny assembled routines.
#[test]
fn call_routine_tests_one_routine() {
    let r = Registry::new();
    let mut ws = Workspace::new(tmp("call")).unwrap();
    ok(&r, &mut ws, "run_frames", json!({"frames": 120}));
    let src = "        org $8000
; add2: A = B + C, also in result. Clobbers F. (31 T)
add2:   ld a,b
        add a,c
        ld (result),a
        ret
plot:   ld hl,$4000
        ld (hl),$FF
        ld a,$47
        ld ($5800),a
        ret
spin:   jr spin
stop:   di
        halt
crash:  jp 0
incx:   ld hl,(x)
        inc hl
        ld (x),hl
        ret
wait:   halt
        ret
deep:   push hl
        push hl
        pop hl
        pop hl
        ret
result: db 0
x:      dw 0
";
    ok(&r, &mut ws, "write_file", json!({"path": "t.asm", "content": src}));
    ok(&r, &mut ws, "assemble", json!({"path": "t.asm", "load": true}));
    let result = ws.symbol("result").unwrap();
    let cpu0 = ws.machine.cpu().clone();
    let frame0 = (ws.machine.frame_count(), ws.machine.frame_tstate());

    // Add two numbers: exact T-states, A changed, the variable written.
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "add2", "registers": {"B": 2, "C": 3}, "watch": ["result"]}));
    assert!(t.contains("call_routine add2 (8000): returned after 31 T-states"), "{t}");
    assert!(t.contains("BC 0203 ") && t.contains("->05"), "B, C in and A out: {t}");
    assert!(t.contains("flags: ") && t.contains("-> none"), "5 sets no flag: {t}");
    assert!(t.contains("no stack used") && t.contains("SP FF"), "{t}");
    assert!(t.contains("result: 00 -> 05"), "{t}");
    assert!(t.contains("watch result 8") && t.contains("00 (0) -> 05 (5)"), "{t}");
    assert!(t.contains("restored"), "{t}");
    // A pure test: everything is as before.
    assert_eq!(ws.machine.peek(result), 0);
    assert_eq!(*ws.machine.cpu(), cpu0);
    assert_eq!((ws.machine.frame_count(), ws.machine.frame_tstate()), frame0);

    // Memory in (hex, a word), and the same with restore=false.
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "incx", "memory": [{"address": "x", "value": 1000}], "watch": ["x"]}));
    assert!(t.contains("E8 03 (word 1000) -> E9 03 (word 1001)"), "{t}");
    let t = ok(
        &r,
        &mut ws,
        "call_routine",
        json!({"routine": "add2", "registers": {"B": 1, "C": 1}, "memory": [{"address": "result", "hex": "07"}], "watch": ["result"], "restore": false}),
    );
    assert!(t.contains("07 (7) -> 02 (2)") && t.contains("Effects kept"), "{t}");
    assert_eq!(ws.machine.peek(result), 2, "the effect stays");
    let c = ws.machine.cpu();
    assert_eq!((c.pc, c.sp, c.iff1, c.halted), (cpu0.pc, cpu0.sp, cpu0.iff1, cpu0.halted), "back where it was");
    ok(&r, &mut ws, "restore_state", json!({"name": "before_call"}));
    assert_eq!(ws.machine.peek(result), 0);

    // Writing to the screen: rows and cells, and a crop of the screen
    // memory (one cell at 2x: 16x16, the top line bright white).
    let out = call(&r, &mut ws, "call_routine", json!({"routine": "plot", "screen_region": {"x": 0, "y": 0, "w": 1, "h": 1}}));
    let t = out.text_content();
    assert!(!out.is_error, "{t}");
    assert!(t.contains("screen bitmap: 1 byte in pixel rows 0-0, columns 0-0"), "{t}");
    assert!(t.contains("attributes: 1 cell in x 0-0, y 0-0 (first: cell 0,0 38->47)"), "{t}");
    let png = out.images().next().expect("a crop");
    assert_eq!(png_size(png), (16, 16));
    let img = zx_gfx::Image::decode_png(png).unwrap();
    assert_eq!(img.rgb(0, 0), [255, 255, 255]);
    assert_eq!(img.rgb(0, 2), [0, 0, 0]);
    assert_eq!(ws.machine.peek(0x4000), 0, "restored");

    // A loop that never ends stops at the limit; a HALT with interrupts
    // off and a jump to 0 are named.
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "spin", "max_tstates": 1000}));
    assert!(t.contains("did NOT return within") && t.contains("(spin) JR"), "{t}");
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "stop"}));
    assert!(t.contains("HALT with interrupts off"), "{t}");
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "crash"}));
    assert!(t.contains("jumped to 0000"), "{t}");
    // With interrupts on, HALT waits for the frame interrupt (the ROM's
    // handler runs) and the routine returns within a frame.
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "wait", "interrupts": true}));
    assert!(t.contains("returned after") && t.contains("(interrupts on)"), "{t}");
    // The stack depth, and the stack is not reported as changed memory.
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "deep"}));
    assert!(t.contains("stack used: 4 bytes") && t.contains("memory: no changes outside the stack"), "{t}");
    assert_eq!(*ws.machine.cpu(), cpu0);

    // Bad input is an error, and nothing changes.
    let out = call(&r, &mut ws, "call_routine", json!({"routine": "add2", "registers": {"B": 300}}));
    assert!(out.is_error && out.text_content().contains("does not fit"));
    let out = call(&r, &mut ws, "call_routine", json!({"routine": "add2", "sp": "$5000"}));
    assert!(out.is_error && out.text_content().contains("free RAM"));
    assert_eq!(*ws.machine.cpu(), cpu0);
    // Within the long-run limit: no approval needed.
    assert!(r.approvals(&ws, "call_routine", &json!({"routine": "spin", "max_tstates": 7_000_000})).is_empty());
}

/// routines lists the project's routines with their header comments;
/// call_routine assembles and loads the project itself on request.
#[test]
fn routines_and_call_routine_on_a_project() {
    let r = Registry::new();
    let mut ws = Workspace::new(tmp("routines")).unwrap();
    ok(&r, &mut ws, "new_project", json!({"name": "dodger", "template": "minimal"}));
    let t = ok(&r, &mut ws, "routines", json!({}));
    assert!(t.contains("in game.asm"), "{t}");
    assert!(t.contains("\n  HL = screen address of the cell's top pixel line. Clobbers A.\n"), "{t}");
    assert!(t.lines().any(|l| l.starts_with("game.asm:") && l.contains(" cell_addr")), "{t}");
    for l in t.lines().filter(|l| l.starts_with("game.asm:")) {
        let name = l.split_whitespace().nth(1).unwrap();
        assert!(!["px", "py", "player_gfx"].contains(&name), "data is not a routine: {l}");
    }
    let t = ok(&r, &mut ws, "routines", json!({"filter": "ATTR"}));
    assert!(t.contains("cell_attr") && !t.contains("cell_addr"), "{t}");

    let before = ws.machine.peek(0x8000);
    let t = ok(&r, &mut ws, "call_routine", json!({"routine": "cell_attr", "assemble": true, "registers": {"B": 5, "C": 2}}));
    assert!(t.starts_with("assembled game.asm"), "{t}");
    assert!(t.contains("->5845*"), "row 2, column 5: {t}");
    assert_eq!(ws.machine.peek(0x8000), before, "the load is undone too");
    // Addresses once the symbols are known.
    let t = ok(&r, &mut ws, "routines", json!({"filter": "cell_attr"}));
    assert!(t.lines().any(|l| l.contains(" cell_attr 8")), "{t}");

    // `;@` contracts: one line per routine, kept out of the description;
    // errors in `;@` lines are listed with their line.
    let lib = "; plus2: A = A + 2.\n;@ plus2(A=x:u8) -> A=r:u8\n;@   clobbers F\n;@   cost 11\nplus2:  add a,2\n        ret\n\
               ;@ twice2(A=x:u8) -> A=r:u8 clobbers Q\ntwice2: add a,a\n        ret\n";
    std::fs::write(ws.root().join("lib.asm"), lib).unwrap();
    let t = ok(&r, &mut ws, "routines", json!({"file": "lib.asm"}));
    assert!(t.contains("lib.asm:5-6 plus2\n  ;@ plus2(A=x:u8) -> A=r:u8 clobbers F cost 11\n  A = A + 2.\n"), "{t}");
    assert!(t.contains("lib.asm:8-9 twice2  (no header comment)\n") && !t.contains("@   "), "{t}");
    assert!(t.contains("lib.asm:7: ;@ error: 'Q' is not a register"), "{t}");
    assert!(t.contains("; 1 without a header comment; 1 without a ;@ contract"), "{t}");
}

/// run_tests: the project's tests/*.toml (zx-unit) on the current
/// sources: the kit project's own kit tests pass; a wrong expectation
/// shows expected vs actual; snapshots need approval to be written.
#[test]
fn run_tests_on_a_kit_project() {
    let r = Registry::new();
    let dir = tmp("unit");
    let mut ws = Workspace::new(&dir).unwrap();
    if ws.kit_dir.is_none() {
        eprintln!("no Game Kit in this tree: skipped");
        return;
    }
    let t = ok(&r, &mut ws, "new_project", json!({"name": "tested", "title": "Tested"}));
    if !t.contains("created a kit project") {
        eprintln!("kit template fell back: {t}");
        return;
    }
    assert!(dir.join("tests/kit.toml").is_file(), "the kit's tests come with the project");
    // The kit's routines come with their `;@` contracts.
    let t = ok(&r, &mut ws, "routines", json!({"kit": true, "filter": "print_glyph"}));
    assert!(t.contains("\n  ;@ print_glyph(A=glyph:u8, B=col:u8, C=row:u8, E=colour:u8) clobbers AF D HL AF' cost 386 stack 4\n"), "{t}");
    assert!(t.contains("\n  draw glyph A at cell B = column, C = row with attribute\n") && !t.contains("without a ;@"), "{t}");
    let pc = ws.machine.cpu().pc;
    let t = ok(&r, &mut ws, "run_tests", json!({}));
    assert!(t.contains(" 0 failed") && t.contains("ok    tests/kit.toml  cell_attr: column 5, row 10  88 T (max 88)"), "{t}");
    assert_eq!(ws.machine.cpu().pc, pc, "the shared machine is not touched");

    let mine = r#"[setup]
call = "kit_init"

[[test]]
name = "cell_attr is wrong on purpose"
routine = "cell_attr"
registers = { B = 5, C = 2 }
expect = { HL = 0x5800 }

[[test]]
name = "a picture"
routine = "print_glyph"
registers = { A = 65, B = 0, C = 0, E = 7 }
expect_screen = { x = 0, y = 0, w = 1, h = 1, png = "tests/shots/a.png" }
"#;
    ok(&r, &mut ws, "write_file", json!({"path": "tests/mine.toml", "content": mine}));
    let t = ok(&r, &mut ws, "run_tests", json!({"file": "tests/mine.toml", "filter": "wrong"}));
    assert!(t.contains("1 test in 1 file: 0 passed, 1 failed"), "{t}");
    assert!(t.contains("FAIL  tests/mine.toml:4  cell_attr is wrong on purpose"), "{t}");
    assert!(t.contains("HL: expected 5800 (22528), got 5845 (22597)"), "{t}");
    // The missing snapshot fails until it is written (with approval).
    let t = ok(&r, &mut ws, "run_tests", json!({"filter": "picture"}));
    assert!(t.contains("no snapshot tests/shots/a.png yet"), "{t}");
    assert!(r.approvals(&ws, "run_tests", &json!({})).is_empty());
    let a = r.approvals(&ws, "run_tests", &json!({"update_snapshots": true}));
    assert!(matches!(&a[..], [ApprovalRequest { kind: ApprovalKind::CreateFile { path }, .. }] if path == "tests/shots/a.png"), "{a:?}");
    let t = ok(&r, &mut ws, "run_tests", json!({"filter": "picture", "update_snapshots": true}));
    assert!(t.contains("wrote tests/shots/a.png") && dir.join("tests/shots/a.png").is_file(), "{t}");
    let t = ok(&r, &mut ws, "run_tests", json!({"filter": "picture"}));
    assert!(t.contains("1 passed, 0 failed"), "{t}");
}

#[test]
fn designer_discovers_and_plays_a_basic_kit_starter() {
    let r = Registry::designer();
    let dir = tmp("designer-kit");
    let mut ws = Workspace::new(&dir).unwrap();
    ws.kit_dir = Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../games/kit"));
    let names: Vec<_> = r.advertised_tools().map(|t| t.name).collect();
    assert!(names.len() <= 12 && !names.contains(&"new_project"));
    let docs = ok(&r, &mut ws, "read_manual", json!({"topic":"kit-user","query":"kit_spr_set"}));
    assert!(docs.contains("kit-user:"), "{docs}");
    let hit = ok(&r, &mut ws, "find_tools", json!({"query":"new_project"}));
    assert!(hit.contains("input_schema") && hit.contains("basic"));
    let (name, args) = r
        .resolve_call(
            "use_tool".into(),
            json!({"name":"new_project","arguments":{
                "language":"basic","model":"48k","template":"kit","name":"orbit"
            }}),
        )
        .unwrap();
    assert_eq!(r.approvals(&ws, &name, &args)[0].tool, "new_project");
    ok(&r, &mut ws, &name, args);
    let info = ok(&r, &mut ws, "project_info", json!({}));
    assert!(info.contains("BASIC, Z80 assembly") && info.contains("sprites"));
    ok(&r, &mut ws, "build", json!({}));
    assert!(ws.read_text("build/include/kit.bas").unwrap().to_lowercase().contains("kit_spr_set"));
    let decl = ok(&r, &mut ws, "routines", json!({"kit":true,"filter":"kit_spr_set"}));
    assert!(decl.contains("BASIC (kit.bas)"), "{decl}");
    let shot = call(&r, &mut ws, "run_build", json!({"frames_after":80,"screenshot":true}));
    assert!(!shot.is_error && shot.images().count() == 1, "{}", shot.text_content());
    let x = ws.address("_shipX").unwrap();
    let start = ws.machine.peek(x);
    assert_eq!(start, 120);
    let before: Vec<_> = (0x4000..0x5800).map(|a| ws.machine.peek(a)).collect();
    ok(&r, &mut ws, "run_frames", json!({"frames":10,"inputs":[{"keys":["P"],"frames":10}]}));
    assert!(ws.machine.peek(x) > start, "P moves the ship right");
    assert!((0x4000..0x5800).zip(before).any(|(a, b)| ws.machine.peek(a) != b), "ship moves on the visible 48K screen");
}

#[test]
fn compiled_template_choices_and_collision_preflight() {
    let r = Registry::new();
    for (lang, template) in [("basic", "minimal"), ("c", "minimal"), ("c", "kit")] {
        let mut ws = Workspace::new(tmp(&format!("{lang}-{template}"))).unwrap();
        ws.kit_dir = Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../games/kit"));
        let args = json!({"name":"starter","language":lang,"template":template,"model":"128k"});
        let src = if lang == "basic" { "main.bas" } else { "main.c" };
        ws.write(src, b"original").unwrap();
        assert!(r.call(&mut ws, "new_project", &args).is_error);
        assert_eq!(ws.read(src).unwrap(), b"original");
        assert!(!ws.exists("ferrite-game.toml"));
        let mut replace = args;
        replace["overwrite"] = json!(true);
        ok(&r, &mut ws, "new_project", replace);
        assert!(ws.read_text("ferrite-game.toml").unwrap().contains("128k"));
        assert!(ws.exists(src));
    }
}
