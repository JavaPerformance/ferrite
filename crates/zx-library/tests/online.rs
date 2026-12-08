//! Tests against the real ZXInfo API and ZXDB mirrors. Ignored by default:
//! `cargo test -p zx-library --test online -- --ignored --test-threads=1`
//! They download a handful of small files (a few hundred KB in all).

mod common;

use common::*;
use zx::{LoadKind, Machine, Model};
use zx_library::*;

/// Share of the 6912 screen bytes equal to `scr`.
fn screen_match(m: &Machine, scr: &[u8]) -> f64 {
    let same = (0..6912u16).filter(|&i| m.peek(0x4000 + i) == scr[i as usize]).count();
    same as f64 / 6912.0
}

/// Share of frames ending with the CPU in RAM over `n` frames.
fn in_ram(m: &mut Machine, n: u32) -> f64 {
    let mut ram = 0;
    for _ in 0..n {
        m.run_frame();
        if m.cpu().pc >= 0x4000 {
            ram += 1;
        }
    }
    ram as f64 / n as f64
}

/// Load `dl` into a new machine and check it runs: the loading screen
/// (ZXDB's .scr of it) shows up while loading, then the tape stops and the
/// program runs from RAM.
fn load_and_run(model: Model, dl: &Download, loading_scr: Option<&[u8]>) -> Machine {
    let mut m = Machine::new(model);
    let info = m.load_file(&dl.file_name, &dl.bytes).unwrap();
    eprintln!("{}: {:?} {:?}", dl.file_name, info.kind, info.message);
    if let Some(scr) = loading_scr {
        let mut best = 0.0f64;
        let mut frames = 0;
        while frames < 30_000 && best < 0.97 {
            m.run_frame();
            frames += 1;
            best = best.max(screen_match(&m, scr));
        }
        eprintln!("loading screen matched {:.1}% after {frames} frames", best * 100.0);
        assert!(best >= 0.97, "the loading screen never appeared ({:.1}%)", best * 100.0);
    }
    // Loaders pause the tape between blocks: wait until it has stayed
    // stopped for 4 seconds.
    let (mut frames, mut idle) = (0, 0);
    while frames < 60_000 && idle < 200 {
        m.run_frame();
        frames += 1;
        idle = if m.tape_status().is_some_and(|t| t.playing) { 0 } else { idle + 1 };
    }
    let tape = m.tape_status().map(|t| (t.current, t.blocks.len()));
    eprintln!("tape stopped for good {frames} frames later at block {tape:?}");
    assert!(tape.is_some_and(|(cur, n)| cur + 1 >= n), "the tape did not reach its end: {tape:?}");
    let share = in_ram(&mut m, 250);
    eprintln!("CPU in RAM in {:.0}% of frames, pc={:04X}", share * 100.0, m.cpu().pc);
    assert!(share > 0.5, "the program does not seem to run (pc {:04X})", m.cpu().pc);
    m
}

#[test]
#[ignore]
fn online_search() {
    let lib = Library::new(temp_dir("online-search"));
    let q = Query {
        text: "horace".into(),
        machine: MachineFilter::Spectrum48K,
        only_available: true,
        sort: Sort::Title,
        page_size: 50,
        ..Query::default()
    };
    let p = lib.search(&q).unwrap();
    eprintln!("{} results", p.total);
    for h in p.hits.iter().take(5) {
        eprintln!("  {} {} {:?} {:?} {:?} {:?}", h.id, h.title, h.year, h.machine_type, h.availability, h.score);
    }
    assert!(p.hits.iter().any(|h| h.id == "0026600" && h.title == "Horace Goes to the Tower"));
    assert!(p.hits.iter().all(|h| h.is_distributable()));
    let allowed = MachineFilter::Spectrum48K.api_values();
    assert!(p.hits.iter().all(|h| h.machine_type.as_deref().is_some_and(|m| allowed.contains(&m))));
    // The server's title order is by bytes ("Horace Miner" < "Horace and").
    let titles: Vec<&str> = p.hits.iter().map(|h| h.title.as_str()).collect();
    assert!(titles.windows(2).all(|w| w[0] <= w[1]), "{titles:?}");

    // Filters without text: 128K arcade games of 1987-1988, newest first.
    let q = Query {
        machine: MachineFilter::Spectrum128K,
        genre: Some("Arcade Game".into()),
        year_from: Some(1987),
        year_to: Some(1988),
        sort: Sort::YearNewest,
        page_size: 5,
        ..Query::default()
    };
    let p = lib.search(&q).unwrap();
    eprintln!("{} 128K arcade games 1987-88", p.total);
    assert!(p.total > 20 && p.hits.len() == 5);
    assert!(p.hits.iter().all(|h| matches!(h.year, Some(1987 | 1988))));
    assert!(p.hits.iter().all(|h| h.genre.as_deref().is_some_and(|g| g.starts_with("Arcade Game"))));
    assert_eq!(p.hits[0].year, Some(1988));
    // Next page.
    let p2 = lib.search(&Query { page: 1, ..q }).unwrap();
    assert!(p2.hits.iter().all(|h| !p.hits.iter().any(|x| x.id == h.id)));

    let r = lib.random(&Query { only_available: true, genre: Some("GAMES".into()), ..Query::default() }, 5).unwrap();
    eprintln!("random: {:?}", r.iter().map(|h| &h.title).collect::<Vec<_>>());
    assert_eq!(r.len(), 5);
    assert!(r.iter().all(|h| h.is_distributable()));
}

#[test]
#[ignore]
fn online_horace_goes_to_the_tower() {
    let dir = temp_dir("online-horace");
    let lib = Library::new(dir.clone());

    let e = lib.details("26600").unwrap();
    assert_eq!(e.title, "Horace Goes to the Tower");
    assert!(e.is_distributable());
    assert_eq!(lib.requests_made(), 1);
    assert_eq!(lib.details("0026600").unwrap(), e);
    assert_eq!(lib.requests_made(), 1, "second details call served from disk");

    let s = lib.recommended(&e);
    eprintln!("settings: {s:?}");
    assert_eq!(s.model, model::K48);
    assert_eq!(s.joystick.as_deref(), Some(joystick::KEMPSTON));

    let scr = lib.screen(&e, ScreenKind::Loading).unwrap();
    assert_eq!((scr.format, scr.bytes.len()), (ImageFormat::Scr, 6912));
    let shot = lib.screen(&e, ScreenKind::Running).unwrap();
    eprintln!("in-game screen: {:?} {} bytes from {}", shot.format, shot.bytes.len(), shot.path);
    assert!(matches!(shot.format, ImageFormat::Gif | ImageFormat::Png | ImageFormat::Scr));
    let n = lib.requests_made();
    lib.screen(&e, ScreenKind::Loading).unwrap();
    assert_eq!(lib.requests_made(), n);

    let f = lib.best_file(&e).unwrap();
    assert_eq!(f.file_name(), "HoraceGoesToTheTower.tzx.zip");
    let dl = lib.download(&e, f).unwrap();
    eprintln!("downloaded {} bytes from {}", dl.bytes.len(), dl.source);
    assert!(!dl.from_cache);
    assert!(dl.bytes.starts_with(b"PK\x03\x04"));
    assert_eq!(Some(dl.bytes.len() as u64), f.size);
    let n = lib.requests_made();
    let again = lib.download(&e, f).unwrap();
    assert!(again.from_cache);
    assert_eq!(again.bytes, dl.bytes);
    assert_eq!(lib.requests_made(), n, "second download served from disk");
    assert!(dir.join("files/pub/sinclair/games/h/HoraceGoesToTheTower.tzx.zip").is_file());

    // POKEs: a path with spaces and brackets.
    let pk = lib.pokes(&e).unwrap();
    let pok = lib.download(&e, &pk).unwrap();
    let text = String::from_utf8_lossy(&pok.bytes);
    eprintln!("pokes from {}:\n{text}", pok.source);
    assert!(text.starts_with('N') && text.trim_end().ends_with('Y'));

    load_and_run(Model::Spectrum48k, &dl, Some(&scr.bytes));
}

#[test]
#[ignore]
fn online_refuses_a_denied_title() {
    let lib = Library::new(temp_dir("online-denied"));
    let e = lib.details("9366").unwrap();
    assert_eq!(e.title, "Knight Lore");
    assert_eq!(e.availability, Availability::DistributionDenied);
    let f = lib.best_file(&e).unwrap().clone();
    match lib.download(&e, &f) {
        Err(LibError::NotDistributable { reason, web_page }) => {
            eprintln!("refused: {reason} ({web_page})");
            assert_eq!(web_page, "https://spectrumcomputing.co.uk/entry/9366");
        }
        r => panic!("{r:?}"),
    }
    assert!(lib.download(&e, &lib.pokes(&e).unwrap()).is_err());
    assert_eq!(lib.requests_made(), 1, "only the record was fetched");
    // Its screens may be shown.
    let s = lib.screen(&e, ScreenKind::Loading).unwrap();
    assert_eq!(s.format, ImageFormat::Scr);
}

#[test]
#[ignore]
fn online_128k_and_plus3_titles_load() {
    let lib = Library::new(temp_dir("online-128-plus3"));

    // 128K, SpeedLock 7 tape.
    let e = lib.details("5671").unwrap();
    let s = lib.recommended(&e);
    let f = lib.best_file(&e).unwrap();
    eprintln!("{}: {s:?}, {}", e.title, f.file_name());
    assert_eq!((s.model.as_str(), f.file_name()), (model::K128, "WhereTimeStoodStill.tzx.zip"));
    let dl = lib.download(&e, f).unwrap();
    let scr = lib.screen(&e, ScreenKind::Loading).unwrap();
    load_and_run(Model::Spectrum128k, &dl, Some(&scr.bytes));

    // +3 disk.
    let e = lib.details("9457").unwrap();
    let s = lib.recommended(&e);
    let f = lib.best_file(&e).unwrap();
    eprintln!("{}: {s:?}, {}", e.title, f.file_name());
    assert_eq!((s.model.as_str(), f.file_name()), (model::PLUS3, "Acheton(SideA).dsk.zip"));
    let dl = lib.download(&e, f).unwrap();
    let mut m = Machine::new(Model::SpectrumPlus3);
    for _ in 0..100 {
        m.run_frame();
    }
    let info = m.load_file(&dl.file_name, &dl.bytes).unwrap();
    assert_eq!(info.kind, LoadKind::Disk);
    for _ in 0..1500 {
        m.run_frame();
    }
    let share = in_ram(&mut m, 250);
    eprintln!("+3: CPU in RAM in {:.0}% of frames, pc={:04X}", share * 100.0, m.cpu().pc);
    assert!(share > 0.5);
}
