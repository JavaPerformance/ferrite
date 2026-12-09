//! S7's acceptance tests on our own games (copies built in a scratch
//! folder): Glimmerwood studied from a robot-played session reassembles
//! byte-identical, its routines are labelled at the source map's
//! addresses, and the cheat finder finds and proves the lives counter in
//! Glimmerwood and Swarm.

mod common;

use zx_playtest::policy::Policy;
use zx_study::analyse::LabelKind;
use zx_study::cheat::Event;
use zx_study::notes::Notes;

#[test]
fn glimmerwood_studied_reassembles_and_finds_its_routines_and_lives() {
    let root = common::scratch("glimmer");
    let b = common::build("showcase", &root);
    // The tape studied is the shipped one.
    let shipped = std::fs::read(ferrite_games::games_dir().join("showcase/glimmerwood.tap")).unwrap();
    assert_eq!(b.tap, shipped, "the copy builds the shipped tape");
    let session = common::session(&b, 150.0, 1, Policy::Joystick);
    let t0 = std::time::Instant::now();
    let st = zx_study::study(&session, "Glimmerwood", Notes::default(), &Default::default()).unwrap();
    let ms = t0.elapsed().as_millis();
    let sm = &st.summary;
    println!("study in {ms} ms; {:?}", sm.split);
    // S7c: the proof.
    assert!(sm.proof.identical, "{}: {:?} {:?}", sm.proof.summary(), sm.proof.diffs, sm.proof.errors);
    assert_eq!(sm.proof.compared, 49152);
    // S7a: coverage and the split.
    assert!(sm.split.program_pct > 40.0, "{:?}", sm.split);
    assert!(sm.split.code > 8000 && sm.split.data > 5000, "{:?}", sm.split);
    // The routines of the source map (.fdbg) that ran have a label at
    // their entry; every call target is a symbol of the source.
    let fns: Vec<(String, u16)> = b.debug.functions.iter().filter(|f| f.entry.page == 0).map(|f| (f.name.clone(), f.entry.addr)).collect();
    let ran: Vec<&(String, u16)> = fns.iter().filter(|(_, a)| st.collected.flags[*a as usize] & 4 != 0).collect();
    let labelled = ran.iter().filter(|(_, a)| st.analysis.labels.get(a).is_some_and(|l| l.kind <= LabelKind::Smc)).count();
    let subs: Vec<u16> = st.analysis.labels.values().filter(|l| l.kind == LabelKind::Sub).map(|l| l.addr).collect();
    // A call target is "of the source" at a symbol, or inside one of the
    // Kit's unrolled row routines, which bg.asm enters at a computed offset
    // (`;@ patch bg_lines.cc -> fwd_copy bwd_copy`, `.cz -> fwd_zero
    // bwd_zero`: 4 bytes a row, so `bwd_copy+8` copies two rows fewer).
    // Glimmerwood's 2026-12-08 polish shifted its timing so that this
    // session reaches those entries.
    const UNROLLED: [&str; 4] = ["fwd_copy", "bwd_copy", "fwd_zero", "bwd_zero"];
    let of_source = |a: &u16| {
        b.symbols.iter().any(|(_, v)| v == a)
            || b.symbols.iter().filter(|(_, v)| *v <= *a).max_by_key(|(_, v)| *v).is_some_and(|(n, v)| UNROLLED.contains(&n.as_str()) && (*a - *v) % 4 == 0)
    };
    let subs_src = subs.iter().filter(|a| of_source(a)).count();
    println!("routines: {} in the source map, {} ran, {} labelled at their entry; {} call targets, {} at a source symbol", fns.len(), ran.len(), labelled, subs.len(), subs_src);
    assert!(ran.len() >= 150, "{}", ran.len());
    assert!(labelled * 100 >= ran.len() * 98, "{labelled} of {}", ran.len());
    let missing: Vec<String> = subs.iter().filter(|a| !of_source(a)).map(|a| {
        // The nearest symbol below it, to find it in the source.
        let near = b.symbols.iter().filter(|(_, v)| *v <= *a).max_by_key(|(_, v)| *v);
        match near { Some((n, v)) => format!("${a:04X} ({n}+{})", a - v), None => format!("${a:04X}") }
    }).collect();
    assert_eq!(subs_src, subs.len(), "every call target is a routine of the source; not a symbol: {missing:?}");
    // ROM and system variables by name, the IM 2 routine.
    assert!(st.text.contains("LAST_K:") || st.text.contains("FRAMES:"), "system variables named");
    // S7b: idioms on the real game.
    assert!(sm.idioms.get("LDIR/LDDR copy").is_some_and(|&n| n >= 4), "{:?}", sm.idioms);
    assert!(sm.idioms.contains_key("screen address arithmetic"), "{:?}", sm.idioms);
    // S7e: the lives counter, proved by replay.
    let lives = b.sym("g_lives").unwrap();
    let top = sm.cheats.iter().find(|c| c.event == Event::Death).expect("a lives candidate");
    assert_eq!(top.addr, lives, "{:?}", sm.cheats);
    assert!(top.proved, "{:?}", top.proof);
    println!("lives: {}; {}", top.evidence, top.proof.as_deref().unwrap_or(""));
    let pok = zx_study::cheat::pok_file(&sm.cheats);
    assert!(pok.starts_with("NInfinite lives") && pok.ends_with("Y\n"), "{pok}");
    // S7d: hot routines with T-states a call.
    assert!(!sm.hot.is_empty() && sm.hot.iter().all(|h| h.t_per_call > 0.0 && h.per_frame > 0.0), "{:?}", sm.hot);
    // Saved, then re-analysed with the user's names: they stay, and the
    // listing still reassembles.
    let dir = root.join("data/ferrite/studies").join(zx_study::folder_name("Glimmerwood"));
    zx_study::save(&st, &session, &dir).unwrap();
    for f in ["study.json", "listing.asm", "verify.txt", "cheats.pok", "labels.json", "lines.json", "map.txt", "image.bin", "session.fzr"] {
        assert!(dir.join(f).is_file(), "{f}");
    }
    let target = subs[0];
    let mut notes = Notes::default();
    notes.rename(target, "my_routine", &|n| st.find_name(n)).unwrap();
    notes.set_comment(target, "studied by hand");
    notes.save(&dir).unwrap();
    let again = zx_study::study(&std::fs::read(dir.join("session.fzr")).unwrap(), "Glimmerwood", Notes::load(&dir), &zx_study::Settings { prove: 0, ..Default::default() }).unwrap();
    assert!(again.text.contains("my_routine:"), "the rename is kept");
    assert!(again.text.contains("CALL my_routine"), "calls use the new name");
    assert!(again.text.contains("studied by hand"));
    assert!(again.summary.proof.identical, "{}", again.summary.proof.summary());
    let saved = zx_study::load_saved(&dir).unwrap();
    assert_eq!(saved.summary.proof, sm.proof);
    // Verify, again, from the saved files (the panel's button).
    assert!(saved.verify().identical);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn swarm_lives_found_and_proved() {
    let root = common::scratch("swarm");
    let b = common::build("swarm", &root);
    let session = common::session(&b, 150.0, 1, Policy::Kit);
    let st = zx_study::study(&session, "Swarm", Notes::default(), &zx_study::Settings { hot: 4, ..Default::default() }).unwrap();
    let sm = &st.summary;
    assert!(sm.proof.identical, "{}", sm.proof.summary());
    // The C variable `lives` (.fdbg).
    let lives = b
        .debug
        .variables
        .iter()
        .find(|v| v.name == "lives")
        .and_then(|v| v.locs.iter().find_map(|l| match l.loc {
            zxc_debug::Location::Static(a) => Some(a.addr),
            _ => None,
        }))
        .expect("lives in the debug info");
    let top = sm.cheats.iter().find(|c| c.event == Event::Death).expect("a lives candidate");
    assert_eq!(top.addr, lives, "{:?}", sm.cheats);
    assert!(top.proved, "{:?}", top.proof);
    println!("lives: {}; {}", top.evidence, top.proof.as_deref().unwrap_or(""));
    let _ = std::fs::remove_dir_all(&root);
}
