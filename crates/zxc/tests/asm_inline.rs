//! `;@ inline` (milestone M3): a tiny Kit routine pasted into compiled
//! code, with an inline site in the debug information: the call stack
//! shows the routine as a frame at its own source lines.

use std::path::PathBuf;

use zx_pack::Manifest;
use zxc::run::Session;

fn kit_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../games/kit")
}

fn build(main: &str) -> zxc::project::ProjectBuild {
    let text = "name = \"t\"\nsource = \"main.c\"\n[kit]\npath = \"kit\"\nmodules = [\"util\"]\n";
    let m = Manifest::parse(text).unwrap();
    let main = main.to_string();
    let read = move |p: &str| -> std::io::Result<Vec<u8>> {
        match p.strip_prefix("kit/") {
            Some(f) => std::fs::read(kit_dir().join(f)),
            None if p == "main.c" => Ok(main.clone().into_bytes()),
            None => Err(std::io::Error::new(std::io::ErrorKind::NotFound, p.to_string())),
        }
    };
    let list = |d: &str| -> std::io::Result<Vec<String>> {
        assert_eq!(d, "kit");
        Ok(std::fs::read_dir(kit_dir())?.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect())
    };
    zxc::project::build_project_with(&m, &read, &list).unwrap_or_else(|e| panic!("{e}"))
}

const MAIN: &str = "#include \"kit.h\"\nvolatile unsigned char v;\nunsigned seed;\nint main(void)\n{\n    kit_srand(0x1234);\n    for (;;) {\n        v = kit_rand(&seed);\n    }\n}\n";

#[test]
fn tiny_kit_routine_pasted_in() {
    let b = build(MAIN);
    if std::env::var_os("SHOW").is_some() {
        let t: String = b.build.asm.lines().filter(|l| !l.starts_with("; (unused)")).skip_while(|l| !l.starts_with("_main")).take(40).collect::<Vec<_>>().join("\n");
        println!("{t}");
    }
    let d = &b.build.debug;
    let site = d.inline_sites.iter().position(|s| s.callee == "rand").expect("rand pasted in") as u32;
    let row = d.lines.iter().find(|r| r.inline == Some(site)).unwrap();
    assert!(d.files[row.file as usize].path.ends_with("util.asm"));
    let mut s = Session::new(&b.build, None, false);
    while s.pc() != row.start.addr && s.steps < 2_000_000 {
        s.step();
    }
    assert_eq!(s.pc(), row.start.addr, "the pasted code never ran");
    let frames = d.unwind(&s.regs(), &|a| s.machine.peek(a));
    assert_eq!(frames[0].function.as_deref(), Some("rand"));
    assert_eq!(frames[1].function.as_deref(), Some("main"));
    assert_eq!(frames[1].line, 8);
    // The routine runs: v changes.
    let v = b.build.assembly.symbol("_v").unwrap();
    let mut seen = std::collections::HashSet::new();
    for _ in 0..3000 {
        s.step();
        seen.insert(s.machine.peek(v));
    }
    assert!(seen.len() > 3, "{seen:?}");
}
