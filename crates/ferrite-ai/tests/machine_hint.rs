//! The machine_hint tool and machine choice in load_file: Glimmerwood's
//! TZX (its hardware block uses the 128K) and TAP (its project's best),
//! hwtest's TAP in its project (stays on the 48K, its options untouched),
//! an explicit model, and a tape whose hardware block uses the Specdrum
//! (turned on, never off).

use std::path::{Path, PathBuf};

use ferrite_ai::tools::Registry;
use ferrite_ai::workspace::Workspace;
use serde_json::json;

fn games() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games")
}

#[test]
fn machine_hint_and_load_file() {
    let r = Registry::new();
    let mut ws = Workspace::new(games().join("showcase")).unwrap();
    let t = r.call(&mut ws, "machine_hint", &json!({"path": "glimmerwood.tzx"})).text_content();
    assert!(t.contains("best machine 128K, 100 % (certain)"), "{t}");
    assert!(t.contains("TZX hardware info"), "{t}");
    // Recreate the build-directory layout from the checked-in release fixture.
    let project = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-tape-{}", std::process::id()));
    std::fs::create_dir_all(project.join("build")).unwrap();
    let showcase = games().join("showcase");
    std::fs::copy(showcase.join("ferrite-game.toml"), project.join("ferrite-game.toml")).unwrap();
    std::fs::copy(showcase.join("glimmerwood.tap"), project.join("build/glimmerwood.tap")).unwrap();
    let mut built = Workspace::new(&project).unwrap();
    let t = r.call(&mut built, "machine_hint", &json!({"path": "build/glimmerwood.tap"})).text_content();
    assert!(t.contains("best machine 128K, 100 %") && t.contains("ferrite-game.toml"), "{t}");
    assert_eq!(ws.machine.model(), zx::Model::Spectrum48k, "machine_hint does not touch the machine");
    assert_eq!(built.machine.model(), zx::Model::Spectrum48k);
    std::fs::remove_dir_all(project).unwrap();
    // Loaded without a model on an idle 48K: switched.
    let out = r.call(&mut ws, "load_file", &json!({"path": "glimmerwood.tap"}));
    assert!(!out.is_error, "{}", out.text_content());
    assert!(out.text_content().contains("switched to ZX Spectrum 128K"), "{}", out.text_content());
    assert_eq!(ws.machine.model(), zx::Model::Spectrum128k);
    assert_eq!(ws.machine.options().tape_128_mode, zx::Tape128Mode::Auto, "the one-off 128 BASIC start is undone");
    // An explicit model wins.
    let mut ws = Workspace::new(games().join("showcase")).unwrap();
    let out = r.call(&mut ws, "load_file", &json!({"path": "glimmerwood.tap", "model": "48k"}));
    assert!(!out.text_content().contains("switched"), "{}", out.text_content());
    assert_eq!(ws.machine.model(), zx::Model::Spectrum48k);
    // hwtest in its project: the project keeps the 48K.
    let mut ws = Workspace::new(games().join("hwtest")).unwrap();
    let t = r.call(&mut ws, "machine_hint", &json!({"path": "hwtest.tap"})).text_content();
    assert!(t.contains("best machine 48K, 100 % (certain)"), "{t}");
    let before = ws.machine.options().clone();
    let out = r.call(&mut ws, "load_file", &json!({"path": "hwtest.tap"})).text_content();
    assert_eq!(ws.machine.model(), zx::Model::Spectrum48k);
    assert_eq!(ws.machine.options(), &before, "its project decides its hardware: {out}");
}

#[test]
fn hardware_options_in_load_file() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-options-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // A program header in a TZX whose hardware block says it uses the
    // SpecDrum (sound device 3).
    let mut header = vec![0x00, 0x00];
    header.extend_from_slice(b"x         ");
    header.extend_from_slice(&[1, 0, 0, 0x80, 0, 0x80]);
    header.push(header.iter().fold(0, |a, x| a ^ x));
    let mut tzx = b"ZXTape!\x1A\x01\x14".to_vec();
    tzx.extend_from_slice(&[0x33, 1, 3, 3, 1, 0x10, 0xE8, 0x03, header.len() as u8, 0]);
    tzx.extend_from_slice(&header);
    std::fs::write(dir.join("drums.tzx"), &tzx).unwrap();
    let r = Registry::new();
    let mut ws = Workspace::new(dir.clone()).unwrap();
    let t = r.call(&mut ws, "machine_hint", &json!({"path": "drums.tzx"})).text_content();
    assert!(t.contains("option specdrum (Specdrum, 100 %, firm): the tape uses the SpecDrum"), "{t}");
    assert!(!ws.machine.options().specdrum, "machine_hint does not touch the machine");
    let out = r.call(&mut ws, "load_file", &json!({"path": "drums.tzx"})).text_content();
    assert!(out.contains("turned on Specdrum"), "{out}");
    assert!(ws.machine.options().specdrum);
    // Never off: another tape leaves it on.
    std::fs::write(dir.join("plain.tzx"), &tzx[..10].iter().chain(&tzx[15..]).copied().collect::<Vec<u8>>()).unwrap();
    r.call(&mut ws, "load_file", &json!({"path": "plain.tzx"}));
    assert!(ws.machine.options().specdrum);
    let _ = std::fs::remove_dir_all(&dir);
}
