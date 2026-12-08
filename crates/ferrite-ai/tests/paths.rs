//! Path confinement: no tool can reach outside the project directory.

use std::path::PathBuf;

use ferrite_ai::tools::Registry;
use ferrite_ai::Workspace;
use serde_json::json;

fn tmp(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ferrite-ai-paths-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn escapes_are_refused() {
    let base = tmp("escape");
    let proj = base.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(base.join("secret.txt"), "secret").unwrap();
    let ws = Workspace::new(&proj).unwrap();
    for bad in [
        "../secret.txt",
        "a/../../secret.txt",
        "a/b/../../../secret.txt",
        "/etc/passwd",
        "//etc/passwd",
        "~/x",
        "C:/x",
        "a\\..\\..\\secret.txt",
        "a\0b",
        "",
        ".",
        "./",
        ".ferrite/conversation.json",
        ".FERRITE/x",
    ] {
        assert!(ws.resolve(bad).is_err(), "{bad:?} was accepted");
        assert!(ws.read(bad).is_err(), "{bad:?} was read");
        assert!(ws.write(bad, b"x").is_err(), "{bad:?} was written");
    }
    assert!(ws.resolve("ok/./file.txt").unwrap().starts_with(proj.canonicalize().unwrap()));
    assert_eq!(std::fs::read_to_string(base.join("secret.txt")).unwrap(), "secret");
}

#[cfg(unix)]
#[test]
fn symlinks_are_not_followed() {
    use std::os::unix::fs::symlink;
    let base = tmp("links");
    let proj = base.join("proj");
    let outside = base.join("outside");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.txt"), "secret").unwrap();
    std::fs::write(proj.join("inside.txt"), "inside").unwrap();
    symlink(&outside, proj.join("out")).unwrap();
    symlink(outside.join("secret.txt"), proj.join("secret_link.txt")).unwrap();
    // Even a link pointing inside the project is refused.
    symlink(proj.join("inside.txt"), proj.join("inner_link.txt")).unwrap();
    let r = Registry::new();
    let mut ws = Workspace::new(&proj).unwrap();
    for bad in ["out/secret.txt", "secret_link.txt", "inner_link.txt", "out/new.txt"] {
        assert!(ws.read(bad).is_err(), "{bad} was read");
        assert!(ws.write(bad, b"x").is_err(), "{bad} was written");
    }
    for (tool, input) in [
        ("read_file", json!({"path": "out/secret.txt"})),
        ("read_file", json!({"path": "secret_link.txt"})),
        ("write_file", json!({"path": "out/evil.txt", "content": "x"})),
        ("patch_file", json!({"path": "secret_link.txt", "old": "secret", "new": "pwned"})),
        ("load_file", json!({"path": "out/secret.txt"})),
        ("machine_hint", json!({"path": "out/secret.txt"})),
        ("list_files", json!({"dir": "out"})),
        ("convert_image", json!({"source": "out/x.png", "output": "y.scr"})),
        ("save_state", json!({"name": "s", "file": "out/s.szx"})),
        ("assemble", json!({"path": "secret_link.txt"})),
    ] {
        let out = r.call(&mut ws, tool, &input);
        assert!(out.is_error, "{tool} {input} succeeded: {}", out.text_content());
    }
    assert_eq!(std::fs::read_to_string(outside.join("secret.txt")).unwrap(), "secret");
    assert!(!outside.join("evil.txt").exists() && !outside.join("s.szx").exists());
    // Listing shows the links without following them.
    let t = r.call(&mut ws, "list_files", &json!({})).text_content();
    assert!(t.contains("out -> (symbolic link, not followed)"), "{t}");
    assert!(!t.contains("secret.txt  6"), "{t}");
    // INCBIN through a link is refused too.
    std::fs::write(proj.join("main.asm"), "  org $8000\n  incbin \"secret_link.txt\"\n").unwrap();
    let out = r.call(&mut ws, "assemble", &json!({"path": "main.asm"}));
    assert!(out.is_error, "{}", out.text_content());
    // Writing over a planted symlink is refused, not followed.
    assert!(ws.write("inner_link.txt", b"x").is_err());
    assert_eq!(std::fs::read_to_string(proj.join("inside.txt")).unwrap(), "inside");
}

#[test]
fn reserved_dir_is_hidden() {
    let proj = tmp("reserved");
    std::fs::create_dir_all(proj.join(".ferrite")).unwrap();
    std::fs::write(proj.join(".ferrite/conversation.json"), "{}").unwrap();
    let r = Registry::new();
    let mut ws = Workspace::new(&proj).unwrap();
    let t = r.call(&mut ws, "list_files", &json!({})).text_content();
    assert!(!t.contains("conversation"), "{t}");
    assert!(r.call(&mut ws, "read_file", &json!({"path": ".ferrite/conversation.json"})).is_error);
    assert!(r.call(&mut ws, "write_file", &json!({"path": ".ferrite/conversation.json", "content": "x"})).is_error);
}

/// Security review finding: writes used a fixed temporary name
/// (`.NAME.ferrite-tmp`) and followed a symlink planted there, so a hostile
/// project could overwrite or create files anywhere (also through the
/// designer's automatic save of `.ferrite/conversation.json`).
#[cfg(unix)]
#[test]
fn planted_temp_file_links_do_not_redirect_writes() {
    use std::os::unix::fs::symlink;
    let base = tmp("tmplinks");
    let proj = base.join("proj");
    let outside = base.join("outside");
    std::fs::create_dir_all(proj.join(".ferrite")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("victim.txt"), "original").unwrap();
    // The old fixed temp names, pointing outside (one existing, one dangling).
    symlink(outside.join("victim.txt"), proj.join(".game.asm.ferrite-tmp")).unwrap();
    symlink(outside.join("created.txt"), proj.join(".new.asm.ferrite-tmp")).unwrap();
    symlink(outside.join("victim.txt"), proj.join(".ferrite/.conversation.json.ferrite-tmp")).unwrap();
    let r = Registry::new();
    let mut ws = Workspace::new(&proj).unwrap();
    for (path, content) in [("game.asm", "nop"), ("new.asm", "ret")] {
        let out = r.call(&mut ws, "write_file", &json!({"path": path, "content": content}));
        assert!(!out.is_error, "{}", out.text_content());
        let md = std::fs::symlink_metadata(proj.join(path)).unwrap();
        assert!(md.file_type().is_file(), "{path} is not a regular file");
        assert_eq!(std::fs::read_to_string(proj.join(path)).unwrap(), content);
    }
    assert_eq!(std::fs::read_to_string(outside.join("victim.txt")).unwrap(), "original");
    assert!(!outside.join("created.txt").exists());
    // No temporary files are left behind.
    let leftovers: Vec<_> = std::fs::read_dir(&proj)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".ferrite-tmp") && !n.starts_with(".game.asm.ferrite") && !n.starts_with(".new.asm.ferrite"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}
