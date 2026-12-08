//! kit.bas's TYPEs against the Kit's `;@ struct` records: every field of
//! every generated TYPE is at the record's offset, and every TYPE has the
//! record's size (the generator pads the gaps; ERGONOMICS.md bug list).

use std::collections::HashMap;
use std::path::Path;

use zxc_contract::bind::{self, Source, Style};
use zxc_ir::DbgType;

fn kit_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/kit")
}

/// `zxc check --compat` on demo-bas: no unsupported feature, and every
/// zxc extension it uses reported (zxbc rejects TYPE, PTR, EXTERN and
/// CONTRACT; ERGONOMICS.md bug 4).
#[test]
fn demo_bas_extensions_are_reported() {
    let dir = kit_dir();
    let main = std::fs::read_to_string(dir.join("demo-bas/main.bas")).unwrap();
    let kit_bas = kit_bindings().basic;
    // asm.bas from the demo's own sources, as the project build makes it.
    let texts: Vec<(String, String)> = ["data.asm", "mirror.asm"].iter().map(|n| (n.to_string(), std::fs::read_to_string(dir.join("demo-bas").join(n)).unwrap())).collect();
    let decls: Vec<_> = texts.iter().map(|t| zxc_contract::parse_source(&t.1)).collect();
    let sources: Vec<Source> = texts.iter().zip(&decls).map(|(t, d)| Source { file: &t.0, decls: d, text: &t.1 }).collect();
    let asm_bas = bind::generate(&sources, &|_| None, &Style::asm()).basic;
    let include = move |name: &str, _: bool| match name {
        "kit.bas" => Some(kit_bas.clone()),
        "asm.bas" => Some(asm_bas.clone()),
        _ => None,
    };
    let ds = zxc_basic::check_compat(&[zxc_basic::Source { path: "main.bas", text: &main }], &include, &Default::default());
    let text: Vec<String> = ds.iter().map(|d| d.to_string()).collect();
    assert!(!ds.iter().any(|d| d.is_unsupported()), "{}", text.join("\n"));
    for code in ["Z0101", "Z0102", "Z0103", "Z0104", "Z0105"] {
        assert!(text.iter().any(|t| t.contains(code)), "no {code}:\n{}", text.join("\n"));
    }
    // Every extension is a warning with a position, never an error.
    assert!(ds.iter().filter(|d| d.is_extension()).all(|d| !d.is_error()));
}

fn kit_bindings() -> bind::Bindings {
    let dir = kit_dir();
    let mut files: Vec<(String, String, zxc_contract::Declarations)> = Vec::new();
    let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| n.ends_with(".asm")).collect();
    names.sort();
    for n in names {
        let text = std::fs::read_to_string(dir.join(&n)).unwrap();
        let decls = zxc_contract::parse_source(&text);
        if decls.module.is_some() {
            files.push((n, text, decls));
        }
    }
    // The configuration at its defaults (as a build without [kit.config]).
    let mut config = String::new();
    for f in &files {
        for c in &f.2.configs {
            if let Some(d) = &c.default {
                config += &format!("{} equ {d}\n", c.name);
            }
        }
    }
    let mut texts: Vec<&str> = vec![&config];
    texts.extend(files.iter().map(|f| f.1.as_str()));
    let values = bind::values(&texts, &HashMap::new());
    let sources: Vec<Source> = files.iter().map(|f| Source { file: &f.0, decls: &f.2, text: &f.1 }).collect();
    bind::generate(&sources, &|n| values.get(n).copied(), &Style::kit())
}

#[test]
fn kit_bas_types_match_the_structs() {
    let b = kit_bindings();
    let st = Style::kit();
    assert!(!b.records.is_empty());
    let kit_bas = b.basic.clone();
    let src = "#include \"kit.bas\"\n";
    let include = move |name: &str, _: bool| (name == "kit.bas").then(|| kit_bas.clone());
    let out = zxc_basic::compile(&[zxc_basic::Source { path: "main.bas", text: src }], &include, &Default::default())
        .unwrap_or_else(|e| panic!("{}", e.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n")));
    let mut bad = Vec::new();
    let mut checked = 0;
    for r in &b.records {
        let n = st.name(&r.name);
        let Some(DbgType::Struct { size, fields, .. }) = out.module.types.iter().find(|t| matches!(t, DbgType::Struct { name, .. } if *name == n)) else {
            bad.push(format!("TYPE {n}: not declared"));
            continue;
        };
        if *size != r.size as u32 {
            bad.push(format!("TYPE {n}: {size} bytes, the record has {}", r.size));
        }
        for f in &r.fields {
            // A 16.8 field binds as its parts: `x_frac` at the field's
            // offset, `x` (the integer part) one byte on.
            let parts = match f.ty {
                zxc_contract::CType::Fixed8 { .. } => vec![(format!("{}_frac", f.name), f.offset), (f.name.clone(), f.offset + 1)],
                _ => vec![(f.name.clone(), f.offset)],
            };
            for (name, offset) in parts {
                match fields.iter().find(|x| x.name == name) {
                    Some(x) if x.offset == offset as u32 => checked += 1,
                    Some(x) => bad.push(format!("{n}.{name} at +{}, the record has +{offset}", x.offset)),
                    None => bad.push(format!("{n}.{name}: missing")),
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    eprintln!("{} TYPEs, {checked} fields at their offsets", b.records.len());
}

/// The Kit's tables are typed BASIC arrays (`;@ var act:actor[ACT_MAX]`):
/// `kit_act(i).x` addresses record i (ERGONOMICS F8).
#[test]
fn kit_tables_are_arrays() {
    let b = kit_bindings();
    let kit_bas = b.basic.clone();
    assert!(kit_bas.contains("DECLARE EXTERN kit_act(0 TO "), "{kit_bas}");
    assert!(kit_bas.contains("DECLARE EXTERN kit_gx_view(0 TO 3) AS UByte AT \"gx_view\""), "{kit_bas}");
    let src = "#include \"kit.bas\"\nDIM i AS UByte\nkit_act(i).x = kit_act(2).x + 1\nkit_gx_view(3) = 7\n";
    let include = move |name: &str, _: bool| (name == "kit.bas").then(|| kit_bas.clone());
    zxc_basic::compile(&[zxc_basic::Source { path: "main.bas", text: src }], &include, &Default::default())
        .unwrap_or_else(|e| panic!("{}", e.iter().map(|d| d.to_string()).collect::<Vec<_>>().join("\n")));
}

/// A project over the real Kit modules (games/kit) with `main` as its
/// source (`main.c` or `main.bas`).
fn kit_project(main_name: &str, main: &str, modules: &[&str]) -> zxc::project::ProjectBuild {
    use zx_pack::include::{MANIFEST, read_manifest};
    let mods: Vec<String> = modules.iter().map(|m| format!("\"{m}\"")).collect();
    let manifest = format!("name = \"t\"\nsource = \"{main_name}\"\nformats = [\"tap\"]\n[kit]\npath = \"kit\"\nmodules = [{}]\nglyphs = 0xF800\n", mods.join(", "));
    let mut map: HashMap<String, Vec<u8>> = HashMap::new();
    map.insert(MANIFEST.into(), manifest.into_bytes());
    map.insert(main_name.into(), main.as_bytes().to_vec());
    let mut names = Vec::new();
    for e in std::fs::read_dir(kit_dir()).unwrap() {
        let n = e.unwrap().file_name().to_string_lossy().to_string();
        if n.ends_with(".asm") {
            map.insert(format!("kit/{n}"), std::fs::read(kit_dir().join(&n)).unwrap());
            names.push(n);
        }
    }
    let read = move |p: &str| map.get(p).cloned().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "not found"));
    let list = move |d: &str| -> std::io::Result<Vec<String>> { Ok(if d == "kit" { names.clone() } else { Vec::new() }) };
    let m = read_manifest(&read).unwrap();
    zxc::project::build_project_with(&m, &read, &list).unwrap_or_else(|e| panic!("{e}\n{:#?}\n{main}", e.errors))
}

/// The actor's positions are 16.8 (`;@ field x:i16.8 @A_XF`): C and
/// BASIC bind the parts (`x_frac`, then `x`, the integer part the game
/// uses); the debugger shows `x` as one exact value, in the asm table
/// (`act`, typed from the contract) and in the C and BASIC records, in
/// watches and in conditions (lowered to the emulator's).
#[test]
fn actor_positions_are_16_8_in_the_debugger() {
    use zxc_debug::expr::{self, Lowered, Scope, Syntax};
    let b = kit_bindings();
    assert!(b.c.contains("    uint8_t x_frac; /* +2 fraction of x (1/256) */\n    int16_t x; /* +3 (16.8 with x_frac) */\n"), "{}", b.c);
    assert!(b.basic.contains("    x_frac AS UByte ' +2 fraction of x (1/256)\n    x AS Integer ' +3 (16.8 with x_frac)\n"), "{}", b.basic);
    let c = "#include \"kit.h\"\nint main(void)\n{\n    kit_act[1].x = 100;\n    kit_act[1].x_frac = 0x80;\n    kit_act[1].y = -3;\n    kit_act[1].y_frac = 0x41;\n    for (;;)\n        kit_act[0].state = 0;\n}\n";
    let bas = "#include \"kit.bas\"\nkit_act(1).x = 100\nkit_act(1).x_frac = $80\nkit_act(1).y = -3\nkit_act(1).y_frac = $41\nDO\nLOOP\n";
    // (Each stops in the endless loop, at its statement in C and at
    // LOOP in BASIC: a release build may fold an empty loop's line into
    // the line before.)
    for (name, src, line, syn) in [("main.c", c, 9, Syntax::C), ("main.bas", bas, 7, Syntax::Basic)] {
        let p = kit_project(name, src, &["actor"]);
        let b = &p.build;
        let d = &b.debug;
        assert_eq!(zxc_debug::DebugInfo::from_json(&b.fdbg()).as_ref(), Ok(d), "the .fdbg keeps the 16.8 type");
        let bps: Vec<u16> = d.breakpoints(name, line).iter().map(|a| a.addr).collect();
        assert!(!bps.is_empty(), "{name}: no breakpoint at line {line}; lines: {:?}", (1..12).map(|l| (l, d.breakpoints(name, l).len())).collect::<Vec<_>>());
        let mut s = zxc::run::Session::new(b, None, false);
        while !bps.contains(&s.pc()) {
            assert!(s.steps < 5_000_000, "{name}: line {line} was not reached");
            s.step();
        }
        let regs = s.regs();
        let m = |a: u16| s.machine.peek(a);
        let scope = Scope { regs, mem: &m, outer: false };
        let show = |e: &str, syn: Syntax| {
            let v = expr::evaluate(d, e, syn, &scope);
            (v.type_name, v.value.unwrap_or_else(|err| panic!("{name}: {e}: {err}")))
        };
        let (rec, x, frac) = if syn == Syntax::C { ("kit_act[1]", "kit_act[1].x", "kit_act[1].x_frac") } else { ("kit_act(1)", "kit_act(1).x", "kit_act(1).x_frac") };
        assert_eq!(show(x, syn), ("i16.8".into(), "100.5".into()), "{name}");
        assert_eq!(show(frac, syn).1, "128", "{name}");
        let y = x.replace(".x", ".y");
        assert_eq!(show(&y, syn).1, "-2.74609375", "{name}");
        let whole = show(rec, syn).1;
        // (C shows a uint8_t as a character too: `y_frac = 65 'A'`.)
        assert!(whole.contains("x_frac = 128, x = 100.5, y_frac = 65") && whole.contains(", y = -2.74609375, "), "{name}: {whole}");
        // The asm table, typed from the contract alone.
        assert_eq!(show("act[1].x", Syntax::C), ("i16.8".into(), "100.5".into()), "{name}");
        let t = show("act[1]", Syntax::C).1;
        assert!(t.starts_with("{type = 0, state = 0, x = 100.5, y = -2.74609375, "), "{name}: {t}");
        // Conditions: the same in the emulator as here.
        let gt = if syn == Syntax::C { "&&" } else { "AND" };
        for (cond, want) in [
            (format!("{x} > 100"), true),
            (format!("{x} > 100.5"), false),
            (format!("{x} >= 100.5 {gt} {y} < -2.7"), true),
            (format!("{y} < -3"), false),
            (format!("{x} + {y} > 97.7"), true),
        ] {
            let k = expr::compile(d, &cond, syn, zxc_debug::Addr::flat(regs.pc)).unwrap_or_else(|e| panic!("{name}: {cond}: {e}"));
            assert_eq!(k.eval(&regs, &m), Ok(want), "{name}: {cond}");
            let Lowered::Machine(text) = k.lower() else { panic!("{name}: {cond} is not lowered") };
            let v = zx::Condition::parse(&text).unwrap().value(s.machine.cpu(), &m, 0, 0) != 0;
            assert_eq!(v, want, "{name}: {cond}: {text}");
        }
    }
}
