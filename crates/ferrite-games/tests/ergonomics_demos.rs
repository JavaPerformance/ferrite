//! docs/compilers/ERGONOMICS.md §5's "after" demos (§5.2 C, §5.4 BASIC)
//! are the demos: built in place of games/kit/demo-c/main.c and
//! demo-bas/main.bas they give the same tape, byte for byte. (So their
//! speed is the demos', which kit.rs and kit_basic.rs measure against the
//! "before" demos' work per frame: within 0.5%.)

use ferrite_games::demo;

const DOC: &str = include_str!("../../../docs/compilers/ERGONOMICS.md");

/// The first fenced block after the heading `head`.
fn block(head: &str) -> String {
    let at = DOC.find(head).unwrap_or_else(|| panic!("no {head:?} in ERGONOMICS.md"));
    let rest = &DOC[at..];
    let open = rest.find("```").unwrap();
    let body = &rest[open..];
    let start = body.find('\n').unwrap() + 1;
    let end = body[start..].find("\n```").unwrap();
    body[start..start + end + 1].to_string()
}

fn tape(mut p: ferrite_games::project::Project, main: Option<(&str, &str)>) -> Vec<u8> {
    let m = p.manifest().unwrap();
    if let Some((name, text)) = main {
        p.generated.insert(name.into(), text.as_bytes().to_vec());
    }
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
    assert!(b.build.warnings.is_empty(), "{:#?}", b.build.warnings);
    b.output.files.iter().find(|f| f.name.ends_with(".tap")).unwrap().data.clone()
}

#[test]
fn the_after_demos_are_the_demos() {
    let c = block("### 5.2 C: after");
    assert!(c.contains("kit_frame_begin();"), "{c}");
    assert!(tape(demo::project_c(), Some(("main.c", &c))) == tape(demo::project_c(), None), "§5.2 builds to another tape than demo-c");
    let bas = block("### 5.4 BASIC: after");
    assert!(bas.contains("kit_frame_begin()"), "{bas}");
    assert!(tape(demo::project_bas(), Some(("main.bas", &bas))) == tape(demo::project_bas(), None), "§5.4 builds to another tape than demo-bas");
}
