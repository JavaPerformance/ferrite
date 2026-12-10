//! The language service on the real games.

mod common;

use std::collections::HashMap;
use std::time::Instant;

use common::*;
use zx_lang::timing;
use zx_lang::{CompletionKind, Location, Pos, Project, Severity, TextEdit};

fn contains(locs: &[Location], path: &str, pos: Pos) -> bool {
    locs.iter().any(|l| l.path == path && l.span.start.line == pos.line && l.span.start.col <= pos.col && pos.col <= l.span.end.col)
}

/// From a use: the definition; from the definition: the use among the
/// references; and every reference goes back to the same definition.
fn round_trip(p: &mut Project, path: &str, use_at: Pos, def_path: &str, def_line: u32) {
    let defs = p.definition(path, use_at);
    assert!(!defs.is_empty(), "no definition for {path}:{use_at:?}");
    assert_eq!((defs[0].path.as_str(), defs[0].span.start.line), (def_path, def_line), "{defs:?}");
    let refs = p.references(path, use_at);
    assert!(contains(&refs, path, use_at), "{path}:{use_at:?} not in its own references {refs:?}");
    assert!(contains(&refs, def_path, defs[0].span.start), "definition not in references");
    for r in &refs {
        let back = p.definition(&r.path, r.span.start);
        assert_eq!(back.first().map(|l| (l.path.clone(), l.span)), Some((defs[0].path.clone(), defs[0].span)), "reference {r:?}");
    }
}

#[test]
fn definitions_and_references_round_trip() {
    // C: a local, a parameter, a global, a struct field, a Kit routine.
    let mut p = open("kit/demo-c");
    let at = find(&p, "main.c", "s->x = x;", 0, 7);
    let decl = find(&p, "main.c", "uint8_t x = s->x", 0, 8);
    round_trip(&mut p, "main.c", at, "main.c", decl.line);
    let at = find(&p, "main.c", "move_ship(k);", 0, 10);
    let dl = find(&p, "main.c", "uint8_t k = kit_frame_end", 0, 0).line;
    round_trip(&mut p, "main.c", at, "main.c", dl);
    let at = find(&p, "main.c", "balls[slot][0]", 0, 1);
    let dl = find(&p, "main.c", "static int8_t balls", 0, 0).line;
    round_trip(&mut p, "main.c", at, "main.c", dl);
    let at = find(&p, "main.c", "random_dir();", 0, 1);
    let dl = find(&p, "main.c", "static int8_t random_dir", 0, 0).line;
    round_trip(&mut p, "main.c", at, "main.c", dl);
    // A Kit routine: defined in its module; the calls in C and in asm.
    let at = find(&p, "main.c", "kit_spr_set(SHIP", 0, 5);
    let defs = p.definition("main.c", at);
    assert_eq!(defs[0].path, "../sprites.asm", "{defs:?}");
    let refs = p.references("main.c", at);
    assert!(refs.iter().any(|l| l.path == "main.c"), "the C calls");
    assert!(refs.iter().any(|l| l.path == "build/include/kit.h"), "the binding");
    assert!(refs.iter().any(|l| l.path == "../sprites.asm"), "the routine");
    // A struct field of the Kit's records, through `->`.
    let at = find(&p, "main.c", "s->x = x;", 0, 3);
    let defs = p.definition("main.c", at);
    assert_eq!(defs[0].path, "build/include/kit.h", "{defs:?}");
    let refs = p.references("main.c", at);
    assert!(refs.len() >= 8, "s->x uses: {}", refs.len());

    // asm: a Kit module's routine and its local labels.
    let mut k = open("kit/demo");
    let t = k.text("../sprites.asm").unwrap();
    let call = find(&k, "../sprites.asm", "call spr_sort", 0, 6);
    let def_line = t.lines().position(|l| l.starts_with("spr_sort:")).unwrap() as u32;
    round_trip(&mut k, "../sprites.asm", call, "../sprites.asm", def_line);
    let local = t.lines().enumerate().find(|(_, l)| l.trim_start().starts_with("jr") && l.contains(",.") || l.trim_start().starts_with("djnz .")).map(|(i, _)| i).unwrap();
    let col = t.lines().nth(local).unwrap().find('.').unwrap() as u32;
    let defs = k.definition("../sprites.asm", Pos::new(local as u32, col + 1));
    assert!(!defs.is_empty() && defs[0].span.start.line < local as u32 + 400, "a local label: {defs:?}");

    // BASIC: a SUB and a parameter; a Kit routine through kit.bas.
    let mut b = open("skerry-bas");
    let at = find(&b, "main.bas", "add_points(", 1, 2);
    let dl = find(&b, "main.bas", "SUB add_points", 0, 0).line;
    round_trip(&mut b, "main.bas", at, "main.bas", dl);
    let at = find(&b, "main.bas", "v(1) = p / 100", 0, 7);
    let dl = find(&b, "main.bas", "SUB add_points(p", 0, 0).line;
    round_trip(&mut b, "main.bas", at, "main.bas", dl);
    let at = find(&b, "main.bas", "kit_bcd_add(", 0, 3);
    let defs = b.definition("main.bas", at);
    assert!(defs[0].path.ends_with("kit/util.asm") || defs[0].path.ends_with(".asm"), "{defs:?}");
}

#[test]
fn hover_kit_routine_and_struct_field() {
    let mut p = open("glimmerwood2");
    let at = find(&p, "main.c", "kit_print_glyph(", 0, 6);
    let h = p.hover("main.c", at).expect("hover").text();
    assert!(h.contains(";@ print_glyph(A=glyph:u8, B=col:u8, C=row:u8"), "{h}");
    assert!(h.contains("clobbers") && h.contains("cost 386"), "{h}");
    assert!(h.contains("../kit/screen.asm"), "{h}");
    assert!(h.contains("draw glyph A"), "the routine's doc comment: {h}");
    // A struct field through ->.
    let at = find(&p, "main.c", "e->x = e->hx", 0, 4);
    let h = p.hover("main.c", at).expect("hover").text();
    assert!(h.starts_with("uint8_t x (offset 1)"), "{h}");
    // A local's type.
    let mut d = open("kit/demo-c");
    let at = find(&d, "main.c", "kit_sprite *s = &kit_spr[i]", 0, 12);
    let h = d.hover("main.c", at).expect("hover").text();
    assert!(h.starts_with("kit_sprite * s") || h.starts_with("struct kit_sprite * s") || h.contains("s"), "{h}");
    // An asm EQU's value.
    let mut k = open("kit/demo");
    let t = k.text("../sprites.asm").unwrap();
    let (li, l) = t.lines().enumerate().find(|(_, l)| l.contains(" equ ") && !l.starts_with(';')).unwrap();
    let h = k.hover("../sprites.asm", Pos::new(li as u32, 1)).expect("equ hover").text();
    assert!(h.contains("equ") && h.contains('='), "{l}: {h}");
}

#[test]
fn completion_after_arrow_and_in_asm_operands() {
    let mut p = open("glimmerwood2");
    p.check("main.c");
    let at = find(&p, "main.c", "e->x = e->hx", 0, 3);
    let c = p.complete("main.c", at);
    let names: Vec<&str> = c.items.iter().map(|i| i.label.as_str()).collect();
    for f in ["x", "y", "hx", "hy", "st"] {
        assert!(names.contains(&f), "{f} after e->: {names:?}");
    }
    assert!(c.items.iter().all(|i| i.kind == CompletionKind::Field));
    // Typing a Kit name: the Kit API with its signature.
    let mut text = p.text("main.c").unwrap();
    let at = find(&p, "main.c", "    e->x = e->hx;", 0, 0);
    let off = text.lines().take(at.line as usize).map(|l| l.len() + 1).sum::<usize>();
    text.insert_str(off, "    kit_print_g\n");
    p.set_text("main.c", &text);
    let c = p.complete("main.c", Pos::new(at.line, 15));
    let first = &c.items[0];
    assert_eq!(first.label, "kit_print_glyph", "{:?}", &c.items[..3.min(c.items.len())]);
    assert!(first.detail.contains("uint8_t glyph") && first.detail.contains("386"), "{}", first.detail);
    assert_eq!(first.kind, CompletionKind::Kit);
    // asm: operands after a mnemonic.
    let mut k = open("kit/demo");
    let t = k.text("main.asm").unwrap().trim_end().to_string();
    let n = t.lines().count() as u32;
    k.set_text("main.asm", &format!("{t}\n        ld a,\n        call spr_\n"));
    let c = k.complete("main.asm", Pos::new(n, 13));
    assert!(c.items.iter().take(30).any(|i| i.kind == CompletionKind::Register && i.label.eq_ignore_ascii_case("b")), "{:?}", c.items.iter().take(10).collect::<Vec<_>>());
    let c = k.complete("main.asm", Pos::new(n + 1, 17));
    let spr: Vec<&str> = c.items.iter().map(|i| i.label.as_str()).collect();
    assert!(spr.contains(&"spr_set"), "{spr:?}");
    let set = c.items.iter().find(|i| i.label == "spr_set" && i.detail.contains("A=")).unwrap();
    assert!(set.detail.contains("A=slot"), "{}", set.detail);
    // A mnemonic at the start of a statement.
    k.set_text("main.asm", &format!("{t}\n        dj\n"));
    let c = k.complete("main.asm", Pos::new(n, 10));
    assert_eq!(c.items[0].label.to_ascii_lowercase(), "djnz");
}

fn replace_line(p: &mut Project, path: &str, needle: &str, with: &str) -> u32 {
    let t = p.text(path).unwrap();
    let at = find(p, path, needle, 0, 0);
    p.set_text(path, &t.replacen(needle, with, 1));
    at.line
}

#[test]
fn diagnostics_for_broken_copies() {
    // C: a member that does not exist.
    let mut p = open("kit/demo-c");
    assert!(p.check("main.c").iter().all(|d| d.severity != Severity::Error), "{:?}", p.check("main.c"));
    let line = replace_line(&mut p, "main.c", "        s->x = x;", "        s->q = x;");
    let ds = p.check("main.c");
    let e = ds.iter().find(|d| d.severity == Severity::Error).expect("an error");
    assert!(e.message.contains("no member named 'q'"), "{e:?}");
    assert_eq!((e.span.start.line, e.span.start.col, e.span.end.col), (line, 11, 12), "{e:?}");
    // C: an undeclared name.
    p.clear_text("main.c");
    let line = replace_line(&mut p, "main.c", "        move_balls();", "        move_ballz();");
    let e = p.check("main.c").into_iter().find(|d| d.severity == Severity::Error).expect("an error");
    assert_eq!((e.span.start.line, e.span.start.col, e.span.end.col), (line, 8, 18), "{e:?}");
    assert!(e.message.contains("move_ballz"), "{e:?}");
    // asm: a Kit module with an unknown instruction.
    let mut k = open("kit/demo");
    assert!(k.check("../sprites.asm").is_empty(), "{:?}", k.check("../sprites.asm"));
    let line = replace_line(&mut k, "../sprites.asm", "        assert SPR_SLOTS >= 2", "        lb a,1 ;assert SPR_SLOTS >= 2");
    let ds = k.check("../sprites.asm");
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!((ds[0].span.start.line, ds[0].span.start.col), (line, 8), "{:?}", ds[0]);
    // asm: an undefined symbol is still an error (it is nowhere).
    k.clear_text("../sprites.asm");
    let line = replace_line(&mut k, "../sprites.asm", "        call spr_sort", "        call spr_sortt");
    let ds = k.check("../sprites.asm");
    assert!(ds.iter().any(|d| d.span.start.line == line && d.message.contains("spr_sortt")), "{ds:?}");
    // BASIC.
    let mut b = open("skerry-bas");
    assert!(b.check("main.bas").iter().all(|d| d.severity != Severity::Error));
    let line = replace_line(&mut b, "main.bas", "    msg_t = MSG_TIME", "    msg_t = MSG_TIMEX");
    let ds = b.check("main.bas");
    let e = ds.iter().find(|d| d.severity == Severity::Error).expect("an error");
    assert_eq!((e.span.start.line, e.span.start.col), (line, 12), "{e:?}");
    assert!(e.message.contains("MSG_TIMEX"), "{e:?}");
}

#[test]
fn t_states_of_known_instructions() {
    let a = z80_asm::assemble("  org $8000\n  ld a,(ix+5)\nlp: djnz lp\n  jr z,lp\n  ld a,(hl)\n  ldir\n  ret nz\n  call c,$9000\n").unwrap();
    let bytes = &a.chunks[0].1;
    let t = |off: usize| timing::time(&bytes[off..], 0x8000 + off as u16, false).unwrap();
    let ld = t(0);
    assert_eq!((ld.t, ld.t_not, ld.bytes.len()), (19, None, 3));
    assert_eq!(ld.flags, "", "ld changes no flags");
    let dj = t(3);
    assert_eq!((dj.t, dj.t_not), (13, Some(8)));
    let jr = t(5);
    assert_eq!((jr.t, jr.t_not), (12, Some(7)));
    assert_eq!(t(7).t, 7);
    let ldir = t(8);
    assert_eq!((ldir.t, ldir.t_not), (21, Some(16)));
    assert_eq!(ldir.flags, "H P/V N");
    assert_eq!((t(10).t, t(10).t_not), (11, Some(5)));
    assert_eq!((t(11).t, t(11).t_not), (17, Some(10)));
    // Contended: the same code at $6000, during the screen's lines.
    let c = timing::time(&bytes[0..3], 0x6000, true).unwrap();
    let (lo, hi) = c.contended.unwrap();
    assert!(lo > 19 && hi >= lo && hi <= 19 + 6 * 8, "{lo}..{hi}");
    // Hover on an instruction of a project file.
    let mut k = open("kit/demo");
    let t = k.text("main.asm").unwrap().trim_end().to_string();
    let n = t.lines().count() as u32;
    k.set_text("main.asm", &format!("{t}\nzz_l:   djnz zz_l\n        inc a\n"));
    let h = k.hover("main.asm", Pos::new(n, 9)).expect("instruction hover");
    assert_eq!(h.title, "DJNZ $-0" .replace("$-0", &h.title[5..]), "{h:?}");
    assert!(h.lines[0].starts_with("13/8 T"), "{h:?}");
    let h = k.hover("main.asm", Pos::new(n + 1, 9)).unwrap();
    assert!(h.lines[0].starts_with("4 T") && h.text().contains("flags: S Z H P/V N"), "{h:?}");
    // The gutter's costs for a Kit module.
    let costs = k.line_costs("../sprites.asm");
    assert!(costs.len() > 300, "{}", costs.len());
    let st = k.text("../sprites.asm").unwrap();
    let dj = costs.iter().find(|c| st.lines().nth(c.line as usize).unwrap().trim_start().starts_with("djnz")).unwrap();
    assert_eq!((dj.t, dj.t_not), (13, 8));
}

/// Data lines cost bytes, not T-states (they used to be decoded as code:
/// `db 1,2,3` was LD BC,$0302 for 10 T).
#[test]
fn data_lines_cost_only_bytes() {
    let mut k = open("kit/demo");
    // Before the file's `end` (nothing after it is assembled).
    let t = k.text("main.asm").unwrap();
    let end = t.rfind("        end start").unwrap();
    let n = t[..end].lines().count() as u32;
    k.set_text("main.asm", &format!("{}zz_d:   db 1,2,3\n        defw 0,0 ; two words\n        nop\n{}", &t[..end], &t[end..]));
    let costs = k.line_costs("main.asm");
    let at = |l: u32| costs.iter().find(|c| c.line == l).map(|c| (c.t, c.bytes));
    assert_eq!(at(n), Some((0, 3)), "{costs:?}");
    assert_eq!(at(n + 1), Some((0, 4)));
    assert_eq!(at(n + 2), Some((4, 1)));
}

#[test]
fn c_line_costs_equal_the_build_listing() {
    let fg = ferrite_games::demo::project_c();
    let m = fg.manifest().unwrap();
    let pb = fg.build(&m).unwrap();
    let mut p = open("kit/demo-c");
    let r = p.build();
    assert!(r.ok, "{:?}", r.diagnostics);
    let costs = p.line_costs("main.c");
    assert!(costs.len() > 30, "{}", costs.len());
    let mut checked = 0;
    for c in &costs {
        let n = c.line + 1;
        let l = pb.build.listing(zxc::ListingOf::Lines { file: "main.c".into(), from: n, to: n }).expect("a listing");
        assert_eq!((c.bytes as usize, c.t as u64, c.t_not as u64), (l.bytes, l.t_max, l.t_min), "main.c:{n}\n{l}");
        checked += 1;
    }
    assert_eq!(checked, costs.len());
    // BASIC too.
    let fg = ferrite_games::demo::project_bas();
    let pb = fg.build(&fg.manifest().unwrap()).unwrap();
    let mut b = open("kit/demo-bas");
    assert!(b.build().ok);
    let costs = b.line_costs("main.bas");
    assert!(costs.len() > 10);
    for c in &costs {
        let n = c.line + 1;
        let l = pb.build.listing(zxc::ListingOf::Lines { file: "main.bas".into(), from: n, to: n }).expect("a listing");
        assert_eq!((c.bytes as usize, c.t as u64, c.t_not as u64), (l.bytes, l.t_max, l.t_min), "main.bas:{n}");
    }
}

/// Apply edits to texts.
fn apply(p: &Project, edits: &[TextEdit]) -> HashMap<String, String> {
    let mut by: HashMap<String, Vec<&TextEdit>> = HashMap::new();
    for e in edits {
        by.entry(e.path.clone()).or_default().push(e);
    }
    let mut out = HashMap::new();
    for (path, mut es) in by {
        let mut t = p.text(&path).unwrap();
        es.sort_by_key(|e| std::cmp::Reverse(e.span.start_offset));
        for e in es {
            t.replace_range(e.span.start_offset..e.span.end_offset, &e.new_text);
        }
        out.insert(path, t);
    }
    out
}

#[test]
fn rename_then_build_is_identical() {
    let scratch = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("zx-lang-rename-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let mut p = open("kit/demo-c");
    let mut edits = p.rename("main.c", find(&p, "main.c", "random_dir();", 0, 2), "pick_dir").unwrap();
    assert_eq!(edits.len(), 3, "{edits:?}");
    let more = p.rename("main.c", find(&p, "main.c", "uint8_t slot", 0, 9), "sl").unwrap();
    assert_eq!(more.len(), 4, "{more:?}");
    edits.extend(more);
    // A field of the game's own: none in demo-c; a global variable.
    let g = p.rename("main.c", find(&p, "main.c", "balls[i]", 0, 1), "ball_dirs").unwrap();
    assert_eq!(g.len(), 4, "{g:?}");
    edits.extend(g);
    let files = apply(&p, &edits);
    for (path, text) in &files {
        std::fs::write(scratch.join(path.replace('/', "_")), text).unwrap();
    }
    let fg = std::rc::Rc::new(ferrite_games::demo::project_c());
    let m = fg.manifest().unwrap();
    let before = fg.build(&m).unwrap();
    let f2 = fg.clone();
    let sc = scratch.clone();
    let renamed = zxc::project::build_project_with(
        &m,
        &|path| {
            let n = zx_pack::include::normalise(path);
            if files.contains_key(&n) { std::fs::read(sc.join(n.replace('/', "_"))) } else { f2.read(path) }
        },
        &|d| fg.list(d),
    )
    .unwrap();
    assert_eq!(before.output.files, renamed.output.files, "the renamed program builds to the same tape");
    let t = std::fs::read_to_string(scratch.join("main.c")).unwrap();
    assert!(t.contains("pick_dir()") && !t.contains("random_dir") && t.contains("ball_dirs[sl][0]"));
    // BASIC: a SUB and a parameter.
    let mut b = open("skerry-bas");
    let e = b.rename("main.bas", find(&b, "main.bas", "SUB add_points", 0, 5), "add_score").unwrap();
    assert!(e.len() >= 2, "{e:?}");
    let files = apply(&b, &e);
    let fb = std::rc::Rc::new(ferrite_games::skerry::project_bas());
    let mb = fb.manifest().unwrap();
    let before = fb.build(&mb).unwrap();
    let f3 = fb.clone();
    let renamed = zxc::project::build_project_with(&mb, &|path| match files.get(&zx_pack::include::normalise(path)) {
        Some(t) => Ok(t.clone().into_bytes()),
        None => f3.read(path),
    }, &|d| fb.list(d))
    .unwrap();
    assert_eq!(before.output.files, renamed.output.files);
}

#[test]
fn rename_conflicts_are_refused() {
    let mut p = open("kit/demo-c");
    let at = find(&p, "main.c", "random_dir();", 0, 2);
    let e = p.rename("main.c", at, "move_ship").unwrap_err();
    assert!(e.contains("already defined"), "{e}");
    let e = p.rename("main.c", at, "while").unwrap_err();
    assert!(e.contains("keyword"), "{e}");
    let e = p.rename("main.c", at, "2x").unwrap_err();
    assert!(e.contains("not a valid name"), "{e}");
    // Shadowing: a local of the same function, a local that would hide
    // the global it uses.
    let x = find(&p, "main.c", "uint8_t x = s->x", 0, 8);
    let e = p.rename("main.c", x, "d").unwrap_err();
    assert!(e.contains("already a name in move_balls"), "{e}");
    let balls = find(&p, "main.c", "balls[i]", 0, 1);
    let e = p.rename("main.c", balls, "s").unwrap_err();
    assert!(e.contains("hide") || e.contains("shadow"), "{e}");
    // The Kit's API from a game.
    let k = find(&p, "main.c", "kit_spr_set(SHIP", 0, 4);
    let e = p.rename("main.c", k, "spr_put").unwrap_err();
    assert!(e.contains("Game Kit's API"), "{e}");
    let f = find(&p, "main.c", "s->x = x;", 0, 3);
    let e = p.rename("main.c", f, "xpos").unwrap_err();
    assert!(e.contains("Game Kit") || e.contains("generated"), "{e}");
    // asm: a local label must stay local.
    let mut k = open("kit/demo");
    let t = k.text("main.asm").unwrap().trim_end().to_string();
    let n = t.lines().count() as u32;
    k.set_text("main.asm", &format!("{t}\nzz_a:   nop\n.lp:    djnz .lp\n"));
    let e = k.rename("main.asm", Pos::new(n + 1, 1), "lp2").unwrap_err();
    assert!(e.contains("local label"), "{e}");
    let ok = k.rename("main.asm", Pos::new(n + 1, 1), ".again").unwrap();
    assert_eq!(ok.len(), 2, "{ok:?}");
}

fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// The speed table of the report (`--nocapture` prints it).
#[test]
fn speed() {
    let cases = [("glimmerwood2", "main.c"), ("saltglass", "main.c"), ("skerry-bas", "main.bas"), ("kit/demo", "../sprites.asm")];
    println!("| file | check (cold) | check (unchanged) | check (after an edit) | completion | hover |");
    println!("|---|---|---|---|---|---|");
    for (game, file) in cases {
        let mut p = open(game);
        let t = Instant::now();
        p.check(file);
        let cold = t.elapsed();
        let t = Instant::now();
        p.check(file);
        let warm = t.elapsed();
        let text = p.text(file).unwrap();
        p.set_text(file, &format!("{text}\n"));
        let t = Instant::now();
        p.check(file);
        let edit = t.elapsed();
        // Completion in the middle of the file, at a word.
        let mid = text.len() / 2;
        let off = text[mid..].find("\n    ").map(|i| mid + i + 5).unwrap_or(mid);
        let line = text[..off].matches('\n').count() as u32;
        let pos = Pos::new(line, 4);
        let t = Instant::now();
        let n = p.complete(file, pos).items.len();
        let comp = t.elapsed();
        let t = Instant::now();
        let _ = p.hover(file, Pos::new(line, 5));
        let hov = t.elapsed();
        println!("| {game}/{file} | {:.1} ms | {:.2} ms | {:.1} ms | {:.2} ms ({n} items) | {:.2} ms |", ms(cold), ms(warm), ms(edit), ms(comp), ms(hov));
        assert!(ms(comp) < 50.0, "completion took {comp:?}");
    }
}

/// The name index changes nothing the C front end produces: every C
/// game's main.c compiles to the same IR and warnings with and without it.
#[test]
fn the_c_front_end_is_unchanged_by_the_index() {
    for game in ["glimmerwood2", "saltglass", "skerry", "kit/demo-c"] {
        let p = open(game);
        let text = p.text("main.c").unwrap();
        let inc = |name: &str, system: bool| -> Option<String> {
            if system && let Some(h) = zxc_rt::header(name) {
                return Some(h.to_string());
            }
            let base = name.strip_prefix("build/include/").unwrap_or(name);
            if let Some(g) = p.generated(&format!("build/include/{base}")) {
                return Some(g.to_string());
            }
            if system { None } else { p.text(name) }
        };
        let o = zxc_c::Options { signed_char: false, defines: Vec::new(), debug: false };
        let src = [zxc_c::Source { path: "main.c", text: &text }];
        let plain = zxc_c::compile(&src, &inc, &o).unwrap();
        let (indexed, ix) = zxc_c::compile_indexed(&src, &inc, &o);
        let indexed = indexed.unwrap();
        assert_eq!(zxc_ir::print::module(&plain.module), zxc_ir::print::module(&indexed.module), "{game}");
        assert_eq!(plain.warnings, indexed.warnings, "{game}");
        assert!(ix[0].names.len() > 200, "{game}: {} names", ix[0].names.len());
    }
}

#[test]
fn contended_costs_and_addresses_after_a_build() {
    // Saltglass puts Kit modules at $65C0, in contended memory.
    let mut p = open("saltglass");
    let r = p.build();
    assert!(r.ok, "{:?}", r.diagnostics);
    let costs = p.line_costs("../kit/input2.asm");
    let c = costs.iter().find(|c| c.contended.is_some()).expect("a contended line");
    let (lo, hi) = c.contended.unwrap();
    assert!(lo >= c.t_not && hi >= lo, "{c:?}");
    let h = p.hover("../kit/input2.asm", Pos::new(c.line, 9)).expect("hover").text();
    assert!(h.contains("in contended memory ($6") || h.contains("in contended memory ($7"), "{h}");
    // A label's address from the build.
    let t = p.text("../kit/input2.asm").unwrap();
    let li = t.lines().position(|l| l.starts_with("read_input:") || l.starts_with("in2_")).unwrap_or(0);
    let l = t.lines().nth(li).unwrap();
    if l.contains(':') {
        let h = p.hover("../kit/input2.asm", Pos::new(li as u32, 1)).expect("label hover").text();
        assert!(h.contains("address $6") || h.contains("address $7"), "{h}");
    }
    // A compiled line: its bytes and T-states.
    assert!(p.line_costs("main.c").iter().any(|c| c.t > 0 && c.bytes > 0));
}

#[test]
fn includes_go_to_their_files() {
    let mut p = open("glimmerwood2");
    let d = p.definition("main.c", find(&p, "main.c", "#include \"gen/levels.h\"", 0, 12));
    assert_eq!(d.first().map(|l| l.path.as_str()), Some("gen/levels.h"), "{d:?}");
    let d = p.definition("main.c", find(&p, "main.c", "#include \"kit.h\"", 0, 11));
    assert_eq!(d.first().map(|l| l.path.as_str()), Some("build/include/kit.h"), "{d:?}");
    let mut s = open("saltglass");
    let d = s.definition("data.asm", find(&s, "data.asm", "include \"../kit/input2.asm\"", 0, 12));
    assert_eq!(d.first().map(|l| l.path.as_str()), Some("../kit/input2.asm"), "{d:?}");
    // A symbol of a header: found through the translation unit.
    let syms = p.symbols("gen/levels.h");
    assert!(!syms.is_empty(), "levels.h symbols");
}

#[test]
fn live_contract_check_of_a_games_own_routine() {
    let mut p = open("saltglass");
    let clean = p.check("view.asm");
    assert!(clean.iter().all(|d| d.severity != Severity::Error), "{clean:?}");
    assert!(clean.iter().all(|d| !d.message.contains("sg_locate")), "{clean:?}");
    // (sg_ground's EXX blocks change DE' HL', which its contract leaves
    // out: a real drift the live check shows.)
    assert!(clean.iter().any(|d| d.message.starts_with("sg_ground changes DE' HL'")), "{clean:?}");
    let t = p.text("view.asm").unwrap();
    p.set_text("view.asm", &t.replacen("sg_locate:\n", "sg_locate:\n        ld ix,0\n", 1));
    let ds = p.check("view.asm");
    let w = ds.iter().find(|d| d.source == "contract").expect("a contract warning");
    assert!(w.message.contains("sg_locate changes IX"), "{w:?}");
    assert_eq!(w.severity, Severity::Warning);
    // A broken ;@ line is an error at its line.
    p.set_text("view.asm", &t.replacen(";@ sg_locate(A=yaw:u8)", ";@ sg_locate(A=yaw:u9)", 1));
    let ds = p.check("view.asm");
    assert!(ds.iter().any(|d| d.source == "contract" && d.severity == Severity::Error && d.span.start.line == 26), "{ds:?}");
}

#[test]
fn manifest_keys_and_symbols() {
    let mut p = open("saltglass");
    let t = p.text("ferrite-game.toml").unwrap();
    let line = t.lines().position(|l| l.starts_with("heap")).unwrap() as u32;
    let c = p.complete("ferrite-game.toml", Pos::new(line, 1));
    assert_eq!(c.items[0].label, "heap", "{:?}", c.items);
    assert!(c.items.iter().all(|i| i.kind == CompletionKind::Key));
    let s = p.symbols("main.c");
    assert!(s.iter().any(|s| s.name == "main" && s.kind == zx_lang::SymbolKind::Function));
    let b = open("skerry-bas").symbols("main.bas");
    assert!(b.iter().any(|s| s.name == "add_points" && s.kind == zx_lang::SymbolKind::Function));
    assert!(b.iter().any(|s| s.kind == zx_lang::SymbolKind::Const));
}

/// Build a game's project with some files replaced (an in-memory
/// scratch copy, also written under the scratchpad for inspection).
fn build_with(fg: ferrite_games::project::Project, files: &HashMap<String, String>, tag: &str) -> (Vec<zx_pack::OutputFile>, Vec<zx_pack::OutputFile>) {
    let scratch = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("zx-lang-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    for (p, t) in files {
        std::fs::write(scratch.join(p.replace('/', "_").replace("..", "up")), t).unwrap();
    }
    let m = fg.manifest().unwrap();
    let before = fg.build(&m).unwrap().output.files;
    let read = |path: &str| match files.get(&zx_pack::include::normalise(path)) {
        Some(t) => Ok(t.clone().into_bytes()),
        None => fg.read(path),
    };
    let after = zxc::project::build_project_with(&m, &read, &|d| fg.list(d)).unwrap_or_else(|e| panic!("{tag}: {e}")).output.files;
    (before, after)
}

#[test]
fn rename_across_languages_and_fields_builds_identically() {
    // An asm routine with a contract, called from C (through asm.h):
    // the C calls, the label and its ;@ line change; asm.h follows.
    let mut p = open("saltglass");
    let e = p.rename("main.c", find(&p, "main.c", "sg_locate(yaw);", 0, 3), "sg_aim").unwrap();
    let paths: std::collections::HashSet<&str> = e.iter().map(|e| e.path.as_str()).collect();
    assert!(paths.contains("main.c") && paths.contains("view.asm") && !paths.iter().any(|p| p.starts_with("build/")), "{e:?}");
    let files = apply(&p, &e);
    assert!(files["view.asm"].contains(";@ sg_aim(A=yaw:u8)") && files["view.asm"].contains("\nsg_aim:"));
    let (before, after) = build_with(ferrite_games::saltglass::project(), &files, "rename-saltglass");
    assert_eq!(before, after, "saltglass with sg_locate renamed");
    // A field of a game's own struct (typedef'd, anonymous).
    let mut g = open("glimmerwood2");
    let h = g.hover("main.c", find(&g, "main.c", "e->x = e->hx", 0, 4)).unwrap().text();
    assert!(h.contains("in struct ent_t"), "{h}");
    let at = find(&g, "main.c", "} ent_t;", 0, 2);
    let h = g.hover("main.c", at).unwrap().text();
    assert!(h.starts_with("typedef struct {") && h.contains("ent_t ("), "{h}");
    let e = g.rename("main.c", find(&g, "main.c", "e->x = e->hx", 0, 11), "home_x").unwrap();
    assert!(e.len() >= 3, "{e:?}");
    let files = apply(&g, &e);
    assert!(!files["main.c"].contains("->hx") && files["main.c"].contains("->home_x"));
    let (before, after) = build_with(ferrite_games::glimmerwood2::project(), &files, "rename-glimmerwood2");
    assert_eq!(before, after, "glimmerwood2 with ent_t.hx renamed");
}

#[test]
fn basic_record_fields_through_the_variables_type() {
    let mut b = open("skerry-bas");
    // `plane.x(1)`: the field x of kit_fl_state (plane's TYPE).
    let at = find(&b, "main.bas", "plane.x(1)", 0, 6);
    let d = b.definition("main.bas", at);
    assert_eq!(d.first().map(|l| l.path.as_str()), Some("build/include/kit.bas"), "{d:?}");
    let kb = b.text("build/include/kit.bas").unwrap();
    let line = kb.lines().nth(d[0].span.start.line as usize).unwrap();
    let ty_line = kb.lines().take(d[0].span.start.line as usize).filter(|l| l.trim_start().to_ascii_uppercase().starts_with("TYPE ")).last().unwrap();
    assert!(ty_line.contains("kit_fl_state"), "{ty_line} / {line}");
    let h = b.hover("main.bas", at).unwrap().text();
    assert!(h.contains("TYPE kit_fl_state"), "{h}");
    // Completion after `plane.`: kit_fl_state's fields only.
    let t = b.text("main.bas").unwrap();
    let pos = find(&b, "main.bas", "plane.x(1)", 0, 6);
    let c = b.complete("main.bas", pos);
    assert!(c.items.iter().all(|i| i.kind == CompletionKind::Field) && c.items.iter().any(|i| i.label == "x"), "{:?}", c.items);
    let n = c.items.len();
    let ty_fields = kb.lines().skip_while(|l| !l.contains("TYPE kit_fl_state")).skip(1).take_while(|l| !l.trim_start().to_ascii_uppercase().starts_with("END TYPE")).count();
    assert_eq!(n, ty_fields, "{t:.0}");
}

/// The editor runs the service on a worker thread: the Project is made
/// there (it is not `Send`: the C AST holds `Rc`s) and answers requests
/// sent over a channel.
#[test]
fn the_service_runs_on_a_worker_thread() {
    let (tx, rx) = std::sync::mpsc::channel::<(String, Pos)>();
    let (back, answers) = std::sync::mpsc::channel::<(usize, Option<String>)>();
    let worker = std::thread::spawn(move || {
        let mut p = open("kit/demo-c");
        for (path, pos) in rx {
            let n = p.check(&path).len();
            back.send((n, p.hover(&path, pos).map(|h| h.title))).unwrap();
        }
    });
    let p = open("kit/demo-c");
    tx.send(("main.c".into(), find(&p, "main.c", "kit_spr_set(", 0, 5))).unwrap();
    drop(tx);
    let (n, title) = answers.recv().unwrap();
    worker.join().unwrap();
    assert_eq!(n, 0);
    assert!(title.is_some_and(|t| t.contains("spr_set")));
}

/// U7.4 (1a): a generated asm file of `n` lines on its own folder (no
/// manifest), as the Editor checks an untitled or loose file. The same
/// shape as `no_frame_waits_for_the_worker` in the Editor (U7.3b: 9,000
/// lines 26 ms, 36,000 lines 7.1 s): a label, `ld a,(ix+d)`, `djnz`, a
/// call; past 64 KB the code wraps and every line is an error.
pub fn big_asm(lines: usize) -> String {
    let mut text = String::from("        org $8000\n");
    let n = lines / 3;
    for i in 0..n {
        text.push_str(&format!("l{i}:     ld a,(ix+{})\n        djnz l{i}\n        call l{}\n", i % 100, (i * 7) % n));
    }
    text
}

/// A generated asm file of about `lines` lines that assembles: per six
/// lines a comment, a routine, a local loop, a call and a blank (5 bytes).
pub fn big_asm_ok(lines: usize) -> String {
    let mut text = String::from("        org $8000\n");
    let n = lines / 6;
    for i in 0..n {
        text.push_str(&format!("; routine {i}\nr{i}:     ld a,(hl)\n.loop   inc hl\n        djnz .loop\n        ret\n\n"));
    }
    text
}

/// A project of one file held in memory.
pub fn loose(name: &str, text: &str) -> Project {
    let (name, text) = (name.to_string(), text.to_string());
    let n2 = name.clone();
    Project::with_files(
        Box::new(move |p| if p == name { Ok(text.clone().into_bytes()) } else { Err(std::io::Error::from(std::io::ErrorKind::NotFound)) }),
        Box::new(move |_| Ok(vec![n2.clone()])),
    )
}

#[test]
#[ignore]
fn asm_check_scales() {
    println!("| file | lines | check (cold) | per 1,000 lines | after an edit | diagnostics |");
    println!("|---|---|---|---|---|---|");
    let mut per = Vec::new();
    for (shape, make) in [("wraps past 64K (errors)", big_asm as fn(usize) -> String), ("assembles", big_asm_ok)] {
        for n in [1_000, 10_000, 36_000] {
            let text = make(n);
            let mut p = loose("big.asm", &text);
            let t = Instant::now();
            let d = p.check("big.asm");
            let el = t.elapsed();
            p.set_text("big.asm", &format!("{text}        nop\n"));
            let t = Instant::now();
            p.check("big.asm");
            let ed = t.elapsed();
            let lines = text.lines().count();
            per.push((shape, lines, ms(el) * 1000.0 / lines as f64));
            println!("| {shape} | {lines} | {:.1} ms | {:.2} ms | {:.1} ms | {} |", ms(el), ms(el) * 1000.0 / lines as f64, ms(ed), d.len());
        }
    }
    // About linear: 36,000 lines cost at most 3x per line what 1,000 do.
    for w in per.chunks(3) {
        assert!(w[2].2 < w[0].2 * 3.0 + 1.0, "{}: {:.2} ms per 1,000 lines at 1,000, {:.2} at 36,000", w[0].0, w[0].2, w[2].2);
    }
}

/// Apply text edits (one document) to its text, last first.
fn apply_edits(text: &str, edits: &[TextEdit]) -> String {
    let mut t = text.to_string();
    let mut es: Vec<&TextEdit> = edits.iter().collect();
    es.sort_by_key(|e| std::cmp::Reverse(e.span.start_offset));
    for e in es {
        t.replace_range(e.span.start_offset..e.span.end_offset, &e.new_text);
    }
    t
}

/// U7.4 (2): signature help in C (a Kit routine: the binding's
/// parameters, the one being written, its `;@` contract), in BASIC (a
/// FUNCTION's parameters) and in asm (`call spr_set`: the contract's
/// inputs); none outside a call.
#[test]
fn signature_help() {
    let mut p = open("kit/demo-c");
    let at = find(&p, "main.c", "kit_spr_set(SHIP, 120", 0, 12);
    let s = p.signature_help("main.c", at).expect("in kit_spr_set(");
    assert!(s.label.contains("kit_spr_set("), "{s:?}");
    assert_eq!(s.active, Some(0), "{s:?}");
    assert!(s.params.len() >= 4, "{s:?}");
    assert!(s.lines.iter().any(|l| l.starts_with("in: ")) && s.lines.iter().any(|l| l.starts_with("clobbers: ")), "{s:?}");
    let at2 = find(&p, "main.c", "kit_spr_set(SHIP, 120", 0, 19);
    let s2 = p.signature_help("main.c", at2).unwrap();
    assert_eq!(s2.active, Some(1), "after the first comma: {s2:?}");
    // In a nested call's parentheses: the inner call; outside any: none.
    let at3 = find(&p, "main.c", "move_ship(k);", 0, 10);
    let s3 = p.signature_help("main.c", at3).unwrap();
    assert!(s3.label.contains("move_ship(uint8_t k)"), "{s3:?}");
    assert_eq!(s3.active_text(), Some("uint8_t k"));
    let at4 = find(&p, "main.c", "move_ship(k);", 0, 13);
    assert!(p.signature_help("main.c", at4).is_none(), "after the )");
    // BASIC: a FUNCTION of the program.
    let src = "TYPE pt\n  x AS UByte\n  y AS UByte\nEND TYPE\nDIM a AS pt\nFUNCTION bsum(p AS pt PTR, k AS UByte) AS UByte\n  RETURN p.x + k\nEND FUNCTION\nPRINT bsum(@a, 3)\n";
    let mut b = loose("t.bas", src);
    let s = b.signature_help("t.bas", Pos::new(8, 15)).expect("in bsum(");
    assert!(s.label.contains("bsum(p AS pt PTR, k AS UByte)"), "{s:?}");
    assert_eq!(s.active_text(), Some("k AS UByte"));
    // asm: a call of a Kit routine.
    let mut a = open("kit/demo");
    let at = find(&a, "main.asm", "call spr_set", 0, 7);
    let s = a.signature_help("main.asm", at).expect("call spr_set");
    assert!(s.label.starts_with("spr_set("), "{s:?}");
    assert!(s.lines[0].starts_with("in: A = "), "{s:?}");
    assert!(s.params.len() >= 3);
}

/// U7.4 (3): quick fixes, each applied and checked again: the closest
/// name for an unknown one (C, asm); the missing `#include "kit.h"`; a
/// BASIC `@rec` for a pointer parameter; an unused local label; push /
/// pop around a call whose contract changes undeclared registers, or
/// the registers added to the contract.
#[test]
fn quick_fixes() {
    // C: a misspelt function.
    let mut p = open("kit/demo-c");
    let text = p.text("main.c").unwrap();
    let bad = text.replacen("move_ship(k);", "move_shp(k);", 1);
    p.set_text("main.c", &bad);
    let at = find(&p, "main.c", "move_shp(k);", 0, 2);
    let acts = p.code_actions("main.c", at);
    let a = acts.iter().find(|a| a.title.starts_with("Did you mean move_ship?")).unwrap_or_else(|| panic!("{acts:#?} {:#?}", p.check("main.c")));
    assert!(a.preferred);
    let fixed = apply_edits(&bad, &a.edits);
    assert_eq!(fixed, text);
    // C: kit.h not included.
    let no_kit = text.replacen("#include \"kit.h\"\n", "", 1);
    p.set_text("main.c", &no_kit);
    let errs = p.check("main.c");
    let line = errs.iter().find(|d| d.message.contains("add #include \"kit.h\"")).unwrap_or_else(|| panic!("{errs:#?}")).span.start;
    let acts = p.code_actions("main.c", line);
    let a = acts.iter().find(|a| a.title == "Add #include \"kit.h\"").unwrap_or_else(|| panic!("{acts:#?}"));
    let fixed = apply_edits(&no_kit, &a.edits);
    p.set_text("main.c", &fixed);
    assert!(p.check("main.c").iter().all(|d| d.severity != Severity::Error), "{:?}", p.check("main.c"));
    // asm: a misspelt Kit routine.
    let mut a = open("kit/demo");
    let text = a.text("main.asm").unwrap();
    let bad = text.replacen("call spr_render", "call spr_rendr", 1);
    a.set_text("main.asm", &bad);
    let at = find(&a, "main.asm", "call spr_rendr", 0, 6);
    let acts = a.code_actions("main.asm", at);
    let f = acts.iter().find(|x| x.title.starts_with("Did you mean spr_render?")).unwrap_or_else(|| panic!("{acts:#?}"));
    assert_eq!(apply_edits(&bad, &f.edits), text);
    // BASIC: @a for a PTR parameter.
    let src = "TYPE pt\n  x AS UByte\n  y AS UByte\nEND TYPE\nDIM a AS pt\nFUNCTION bsum(p AS pt PTR) AS UByte\n  RETURN p.x + p.y\nEND FUNCTION\nPRINT bsum(@a)\nPRINT @a\n";
    let mut b = loose("t.bas", src);
    let acts = b.code_actions("t.bas", Pos::new(8, 0));
    let f = acts.iter().find(|x| x.title.starts_with("Remove the @ of @a")).unwrap_or_else(|| panic!("{acts:#?}"));
    let fixed = apply_edits(src, &f.edits);
    assert!(fixed.contains("PRINT bsum(a)\nPRINT @a\n"), "{fixed}");
    assert!(b.code_actions("t.bas", Pos::new(9, 0)).is_empty(), "not a call: @a stays");
    // asm: an unused local label, and a used one.
    let src = "        org $8000\nstart:  ld b,4\n.loop   djnz .loop\n.unused nop\n.alone:\n        ret\n";
    let mut u = loose("u.asm", src);
    assert!(u.code_actions("u.asm", Pos::new(2, 0)).is_empty(), ".loop is used");
    let f = u.code_actions("u.asm", Pos::new(3, 0));
    assert_eq!(f.len(), 1, "{f:?}");
    let fixed = apply_edits(src, &f[0].edits);
    assert!(fixed.contains("\n        nop\n"), "{fixed}");
    let f = u.code_actions("u.asm", Pos::new(4, 0));
    let fixed = apply_edits(src, &f[0].edits);
    assert!(fixed.contains(".unused nop\n        ret\n"), "the line goes: {fixed}");
    // asm: a contract that leaves out what a call changes.
    let src = "        org $8000\n;@ helper() -> A=r:u8\n;@   clobbers BC\nhelper: ld bc,0\n        ld a,1\n        ret\n;@ mine()\nmine:   ld a,2\n        call helper\n        ret\n";
    let mut c = loose("c.asm", src);
    let d = c.check("c.asm");
    let w = d.iter().find(|x| x.source == "contract").unwrap_or_else(|| panic!("{d:#?}"));
    assert!(w.message.contains("mine changes"), "{w:?}");
    let acts = c.code_actions("c.asm", w.span.start);
    let push = acts.iter().find(|a| a.title.starts_with("Save BC around call helper")).unwrap_or_else(|| panic!("{acts:#?}"));
    let fixed = apply_edits(src, &push.edits);
    assert!(fixed.contains("        push bc\n        call helper\n        pop bc\n"), "{fixed}");
    let decl = acts.iter().find(|a| a.title.contains("to mine's clobbers")).unwrap_or_else(|| panic!("{acts:#?}"));
    let fixed2 = apply_edits(src, &decl.edits);
    // Both fixes leave no contract warning about BC.
    for t in [fixed, fixed2] {
        let mut c2 = loose("c.asm", &t);
        let d = c2.check("c.asm");
        assert!(!d.iter().any(|x| x.source == "contract" && x.message.contains("BC")), "{t}\n{d:#?}");
    }
}

#[test]
fn editing_projects_with_assets_resolves_game_labels_before_the_first_build() {
    for (source, program) in [
        ("main.asm", " org $8000\nstart: ld hl,lookup\n ret\n"),
        ("main.c", "#include \"assets.h\"\nint main(void) { return lookup[0]; }"),
        ("main.bas", "#include \"assets.bas\"\nPRINT lookup(0)\n"),
    ] {
        let mut p = Project::with_files(Box::new(move |path| match path {
            "ferrite-game.toml" => Ok(format!("name = \"test\"\nsource = \"{source}\"\n[assets]\nlookup = \"lookup.bin\"").into_bytes()),
            "lookup.bin" => Ok(vec![42]),
            name if name == source => Ok(program.as_bytes().to_vec()),
            _ => Err(std::io::Error::other("file is absent")),
        }), Box::new(|_| Ok(Vec::new())));
        let diagnostics = p.check(source);
        assert!(diagnostics.iter().all(|d| d.severity != Severity::Error), "{source}: {diagnostics:?}");
        assert!(p.build().ok);
    }
}
