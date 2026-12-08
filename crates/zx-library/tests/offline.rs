//! Offline tests on recorded ZXInfo responses (tests/fixtures).

mod common;

use common::*;
use zx_library::*;

// ------------------------------------------------------------ parsing

#[test]
fn parses_a_full_record() {
    let e = entry("0026600");
    assert_eq!(e.id, "0026600");
    assert_eq!(e.title, "Horace Goes to the Tower");
    assert_eq!(e.year, Some(2011));
    assert_eq!(e.publishers, ["The Mojon Twins"]);
    assert_eq!(e.authors, ["na_th_an"]);
    assert_eq!(e.genre.as_deref(), Some("Arcade Game: Platform"));
    assert_eq!(e.genre_type.as_deref(), Some("Arcade Game"));
    assert_eq!(e.machine_type.as_deref(), Some("ZX-Spectrum 48K"));
    assert_eq!(e.availability, Availability::Available);
    assert!(e.is_distributable());
    assert_eq!(e.download_refusal(), None);
    assert!(e.score.is_some_and(|s| s > 5.0 && s <= 10.0));
    assert!(e.votes.is_some_and(|v| v > 0));
    assert_eq!(e.controls, ["Interface 2 (right)", "Kempston Joystick"]);
    assert_eq!(e.web_page, "https://spectrumcomputing.co.uk/entry/26600");
    assert_eq!(e.content_type.as_deref(), Some("SOFTWARE"));

    assert_eq!(e.files.len(), 2);
    let tzx = e.files.iter().find(|f| f.format == "Perfect tape (TZX)").unwrap();
    assert_eq!(tzx.path, "/pub/sinclair/games/h/HoraceGoesToTheTower.tzx.zip");
    assert_eq!(tzx.file_name(), "HoraceGoesToTheTower.tzx.zip");
    assert_eq!(tzx.extension(), "tzx");
    assert_eq!(tzx.kind, FileKind::Tape);
    assert_eq!(tzx.type_name, "Tape image");
    assert_eq!(tzx.origin.as_deref(), Some("Original release (O)"));
    assert_eq!(tzx.release, Some(0));
    assert_eq!(tzx.publisher.as_deref(), Some("The Mojon Twins"));
    assert!(tzx.size.is_some_and(|s| s > 10_000));

    let loading: Vec<_> = e.screens.iter().filter(|s| s.kind == ScreenKind::Loading).collect();
    assert_eq!(loading.len(), 1);
    assert_eq!(loading[0].scr_path.as_deref(), Some("/pub/sinclair/screens/load/h/scr/HoraceGoesToTheTower.scr"));
    assert_eq!(loading[0].image_path.as_deref(), Some("/zxscreens/0026600/HoraceGoesToTheTower-load.png"));
    let running: Vec<_> = e.screens.iter().filter(|s| s.kind == ScreenKind::Running).collect();
    assert_eq!(running[0].image_path.as_deref(), Some("/pub/sinclair/screens/in-game/h/HoraceGoesToTheTower.gif"));

    let kinds: Vec<FileKind> = e.additional.iter().map(|f| f.kind).collect();
    assert!(kinds.contains(&FileKind::Screen));
    assert!(kinds.contains(&FileKind::Pokes));
    assert!(kinds.contains(&FileKind::Picture)); // game map
}

#[test]
fn parses_hardware_features_and_remarks() {
    let e = entry("0037400");
    assert_eq!(e.requires_hardware, ["Kempston Mouse"]);
    let e = entry("0000507");
    assert_eq!(e.features, ["AY Sound"]);
    let e = entry("0005671");
    assert_eq!(e.encoding_of("WhereTimeStoodStill.tzx.zip").as_deref(), Some("SpeedLock 7"));
    assert!(e.files.iter().any(|f| f.kind == FileKind::Microdrive));
    assert_eq!(e.files.iter().filter(|f| f.kind == FileKind::Plus3Disk).count(), 2);
}

trait EncodingOf {
    fn encoding_of(&self, name: &str) -> Option<String>;
}
impl EncodingOf for Entry {
    fn encoding_of(&self, name: &str) -> Option<String> {
        self.files.iter().find(|f| f.file_name() == name).and_then(|f| f.encoding.clone())
    }
}

#[test]
fn every_fixture_parses() {
    let dir = format!("{}/tests/fixtures", env!("CARGO_MANIFEST_DIR"));
    let mut n = 0;
    for f in std::fs::read_dir(dir).unwrap() {
        let name = f.unwrap().file_name().into_string().unwrap();
        if name.starts_with("game_") {
            let e = Entry::from_json(&fixture(&name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!e.title.is_empty(), "{name}");
            assert!(name.contains(&e.id), "{name}");
            assert!(!e.files.is_empty(), "{name}");
            n += 1;
        }
    }
    assert!(n >= 8);
}

#[test]
fn availability_values() {
    use Availability::*;
    for (s, a) in [
        ("Available", Available),
        ("Distribution denied", DistributionDenied),
        ("Distribution denied - still for sale", DeniedStillForSale),
        ("Never released", NeverReleased),
        ("Never released - recovered", NeverReleasedRecovered),
        ("MIA", MissingInAction),
        ("Not archived (available elsewhere)", NotArchived),
        ("** DUPLICATED **", Duplicated),
    ] {
        assert_eq!(Availability::parse(Some(s)), a);
        assert_eq!(a.is_distributable(), s == "Available");
        assert_eq!(a.refusal_reason().is_none(), s == "Available");
    }
    assert_eq!(Availability::parse(None), Unknown(String::new()));
    assert!(!Availability::parse(Some("Something new")).is_distributable());
    assert!(Availability::parse(None).refusal_reason().is_some());
    assert_eq!(DistributionDenied.refusal_reason().unwrap(), "Distribution denied by the copyright holder");
}

#[test]
fn parses_a_search_page() {
    let p = SearchPage::from_json(&fixture("search_horace.json"), 0, 5).unwrap();
    assert!(p.total >= 30, "{}", p.total);
    assert_eq!(p.hits.len(), 5);
    assert!(p.has_more());
    assert_eq!(p.page_count(), p.total.div_ceil(5) as u32);
    let h = &p.hits[0];
    assert_eq!(h.id, "0002350");
    assert_eq!(h.title, "Horace & the Spiders");
    assert_eq!(h.year, Some(1983));
    assert_eq!(h.machine_type.as_deref(), Some("ZX-Spectrum 16K"));
    assert_eq!(h.publishers, ["Sinclair Research Ltd"]);
    assert!(h.is_distributable());
    assert!(h.screens.iter().any(|s| s.kind == ScreenKind::Loading && s.scr_path.is_some()));
    assert_eq!(h.web_page, "https://spectrumcomputing.co.uk/entry/2350");
    // Search covers the Spectrum models only.
    assert!(p.hits.iter().all(|h| h.machine_type.as_deref().is_some_and(|m| m.starts_with("ZX-Spectrum"))));
    let never = p.hits.iter().find(|h| h.title == "Horace to the Rescue").unwrap();
    assert_eq!(never.availability, Availability::NeverReleased);
}

#[test]
fn search_urls() {
    let q = Query {
        text: "jet set willy".into(),
        machine: MachineFilter::Spectrum48K,
        genre: Some("Arcade Game".into()),
        year_from: Some(1984),
        year_to: Some(1985),
        only_available: true,
        sort: Sort::Year,
        page: 2,
        page_size: 10,
    };
    assert_eq!(
        q.url("https://api.zxinfo.dk/v3", false),
        "https://api.zxinfo.dk/v3/search?query=jet%20set%20willy&mode=tiny&size=10&offset=2&sort=date_asc\
         &contenttype=SOFTWARE&machinetype=ZX-Spectrum%2016K&machinetype=ZX-Spectrum%2016K%2F48K\
         &machinetype=ZX-Spectrum%2048K&machinetype=ZX-Spectrum%2048K%2F128K&genretype=Arcade%20Game\
         &year=1984&year=1985&availability=Available"
    );
    let any = Query::default().url("https://api.zxinfo.dk/v3/", false);
    assert_eq!(
        any,
        "https://api.zxinfo.dk/v3/search?mode=tiny&size=20&offset=0&sort=rel_desc&contenttype=SOFTWARE\
         &machinetype=ZXSPECTRUM&machinetype=PENTAGON"
    );
    let r = Query { page_size: 50, ..Query::text("x") }.url("https://api.zxinfo.dk/v3", true);
    assert!(r.contains("size=10&offset=random"), "{r}");
    // Page size limits, reversed year range.
    assert_eq!(Query { page_size: 500, ..Query::default() }.effective_page_size(), MAX_PAGE_SIZE);
    assert_eq!(Query { year_from: Some(1990), year_to: Some(1988), ..Query::default() }.years(), [1988, 1989, 1990]);
    assert!(Query { year_to: Some(1983), ..Query::default() }.years().starts_with(&[1980, 1981]));
    assert!(Query { year_from: Some(2020), ..Query::default() }.years().len() >= 6);
    assert!(Query::text("x").url("b", false).contains("sort=rel_desc"));
    assert!(Query { sort: Sort::Score, ..Query::text("x") }.url("b", false).contains("sort=rel_desc"));
}

// ------------------------------------------------------------ best_file

fn best(id: &str) -> String {
    best_file(&entry(id)).map(|f| f.file_name().to_string()).unwrap_or_default()
}

#[test]
fn best_file_prefers_original_tzx() {
    // TZX (original) over TAP.
    assert_eq!(best("0026600"), "HoraceGoesToTheTower.tzx.zip");
    assert_eq!(best("0000507"), "BennyHillsMadcapChase.tzx.zip");
    // 128K title with disk, tapes, a "fixed" disk, an unofficial Microdrive
    // conversion and a re-release: the original release's TZX.
    assert_eq!(best("0005671"), "WhereTimeStoodStill.tzx.zip");
    // 16K title with a cartridge ROM, a TZX, an alternative TAP dump and a
    // re-release.
    assert_eq!(best("0002350"), "HoraceTheSpiders.tzx.zip");
}

#[test]
fn best_file_skips_alternatives_and_other_model_versions() {
    // Chase H.Q. (48K/128K): ChaseH.Q..tzx, ChaseH.Q._2.tzx (alternative
    // dump), ChaseH.Q.128.tap / .48.tap, MDR conversions, re-releases.
    let e = entry("0000903");
    assert_eq!(best_file(&e).unwrap().file_name(), "ChaseH.Q..tzx.zip");
    // Without the TZX files: the 128K tape for the 128K model.
    let mut e2 = e.clone();
    e2.files.retain(|f| f.extension() != "tzx" && f.extension() != "dsk");
    assert_eq!(best_file(&e2).unwrap().file_name(), "ChaseH.Q.128.tap.zip");
    // On a 48K entry the 48K tape wins.
    e2.machine_type = Some("ZX-Spectrum 48K".into());
    assert_eq!(best_file(&e2).unwrap().file_name(), "ChaseH.Q.48.tap.zip");
}

#[test]
fn best_file_for_plus3_disks_takes_side_a() {
    assert_eq!(best("0009457"), "Acheton(SideA).dsk.zip");
    // Order does not matter.
    let mut e = entry("0009457");
    e.files.reverse();
    assert_eq!(best_file(&e).unwrap().file_name(), "Acheton(SideA).dsk.zip");
}

#[test]
fn best_file_avoids_demos_and_unplayable_formats() {
    let mut e = entry("0026600");
    let mut demo = e.files[1].clone();
    demo.path = "/pub/sinclair/games/h/HoraceGoesToTheTower(Demo).tzx.zip".into();
    e.files.insert(0, demo);
    let mut mdr = e.files[1].clone();
    mdr.path = "/pub/sinclair/games/h/HoraceGoesToTheTower.mdr.zip".into();
    mdr.format = "Microdrive cartridge (MDR)".into();
    mdr.kind = FileKind::Microdrive;
    e.files.insert(0, mdr);
    assert_eq!(best_file(&e).unwrap().file_name(), "HoraceGoesToTheTower.tzx.zip");
    // Only the demo left: better than nothing.
    e.files.retain(|f| f.file_name().contains("Demo") || f.kind == FileKind::Microdrive);
    assert_eq!(best_file(&e).unwrap().file_name(), "HoraceGoesToTheTower(Demo).tzx.zip");
    e.files.retain(|f| f.kind == FileKind::Microdrive);
    assert_eq!(best_file(&e), None);
}

#[test]
fn best_file_of_a_denied_entry_is_informative_only() {
    let e = entry("0009366");
    let f = best_file(&e).unwrap();
    assert_eq!(f.path, "/denied/entries/0009366/KnightLore.tzx.zip");
    // An "Available" entry never picks a file off the mirrors.
    let mut e = entry("0026600");
    for f in &mut e.files {
        f.path = f.path.replace("/pub/", "/denied/");
    }
    assert_eq!(best_file(&e), None);
}

// ------------------------------------------------------------ settings

fn settings(id: &str) -> Settings {
    recommended(&entry(id))
}

#[test]
fn recommended_settings() {
    let s = settings("0026600"); // 48K, Interface 2 (right) + Kempston
    assert_eq!((s.model.as_str(), s.joystick.as_deref()), (model::K48, Some(joystick::KEMPSTON)));
    assert!(s.needs.is_empty());

    let s = settings("0005671"); // 128K
    assert_eq!((s.model.as_str(), s.joystick.as_deref()), (model::K128, Some(joystick::KEMPSTON)));
    assert!(s.needs.is_empty());

    let s = settings("0009457"); // +3 disk, keyboard adventure
    assert_eq!((s.model.as_str(), s.joystick.as_deref()), (model::PLUS3, None));

    let s = settings("0000903"); // 48K/128K: 128K for the AY music; AY needs nothing extra
    assert_eq!((s.model.as_str(), s.joystick.as_deref()), (model::K128, Some(joystick::KEMPSTON)));
    assert!(s.needs.is_empty());

    let s = settings("0000507"); // 48K with AY sound
    assert_eq!(s.model, model::K48);
    assert_eq!(s.needs, [needs::AY]);

    let s = settings("0037400"); // needs a Kempston mouse
    assert_eq!(s.needs, [needs::KEMPSTON_MOUSE]);
    assert_eq!(s.joystick, None);

    let s = settings("0002350"); // 16K
    assert_eq!(s.model, model::K16);

    let s = settings("0009366"); // denied, but settings can still be shown
    assert_eq!(s.model, model::K48);
}

#[test]
fn joystick_and_model_mapping() {
    let mut e = entry("0026600");
    e.controls = vec!["Interface 2 (right)".into()];
    assert_eq!(recommended(&e).joystick.as_deref(), Some(joystick::SINCLAIR2));
    e.controls = vec!["Interface 2 (left)".into()];
    assert_eq!(recommended(&e).joystick.as_deref(), Some(joystick::SINCLAIR1));
    e.controls = vec!["Cursor".into(), "Redefineable keys".into()];
    assert_eq!(recommended(&e).joystick.as_deref(), Some(joystick::CURSOR));
    e.controls = vec!["Redefineable keys".into()];
    assert_eq!(recommended(&e).joystick, None);
    e.controls.clear();
    e.requires_hardware = vec!["Fuller Box".into(), "Multiface 128".into(), "Some Gadget".into()];
    let s = recommended(&e);
    assert_eq!(s.joystick.as_deref(), Some(joystick::FULLER));
    assert_eq!(s.needs, [needs::FULLER_BOX, needs::MULTIFACE, "Some Gadget"]);

    for (mt, m) in [
        ("ZX-Spectrum 16K", model::K16),
        ("ZX-Spectrum 16K/48K", model::K48),
        ("ZX-Spectrum 48K", model::K48),
        ("ZX-Spectrum 48K/128K", model::K128),
        ("ZX-Spectrum 128K", model::K128),
        ("ZX-Spectrum 128K (load in USR0 mode)", model::K128),
        ("ZX-Spectrum 128 +2", model::K128),
        ("ZX-Spectrum 128 +2A/+3", model::PLUS3),
        ("ZX-Spectrum 128 +2B", model::PLUS3),
        ("ZX-Spectrum 128 +3", model::PLUS3),
        ("Pentagon 128", model::PENTAGON),
        ("Scorpion", model::PENTAGON),
        ("Timex TC2048", model::TC2048),
        ("Timex TC2048/Tx2068", model::TC2048),
        ("Timex Tx2068", model::K48),
    ] {
        assert_eq!(model_for_machine(Some(mt)), m, "{mt}");
    }
    assert_eq!(model_for_machine(None), model::K48);
    e.machine_type = Some("ZX-Spectrum 128K (load in USR0 mode)".into());
    assert!(recommended(&e).needs.contains(&needs::USR0.to_string()));
    // TC2048 titles run on the emulated TC2048 (a 48K cannot show its
    // screen modes: the Hi-Colour demo just stops there); the TS2068 is
    // not emulated.
    e.machine_type = Some("Timex TC2048".into());
    let s = recommended(&e);
    assert_eq!(s.model, model::TC2048);
    assert!(!s.needs.iter().any(|n| n.contains("not a ZX Spectrum")), "{:?}", s.needs);
    e.machine_type = Some("Timex Tx2068".into());
    assert!(recommended(&e).needs.iter().any(|n| n.contains("not a ZX Spectrum")));
}

#[test]
fn a_disk_or_trdos_file_decides_the_model() {
    // A 128K entry with only a +3 disk is played on the +3.
    let mut e = entry("0005671");
    e.files.retain(|f| f.kind == FileKind::Plus3Disk);
    assert_eq!(recommended(&e).model, model::PLUS3);
    let mut e = entry("0026600");
    for f in &mut e.files {
        f.path = f.path.replace(".tzx.zip", ".trd.zip").replace(".tap.zip", ".scl.zip");
        f.format = "TR-DOS disk (TRD)".into();
        f.kind = FileKind::TrDosDisk;
    }
    let s = recommended(&e);
    assert_eq!(s.model, model::PENTAGON);
    assert!(s.needs.contains(&needs::TRDOS.to_string()));
}

// ------------------------------------------------------------ extras

#[test]
fn pokes_and_instructions() {
    let e = entry("0026600");
    let p = pokes(&e).unwrap();
    assert_eq!(p.path, "/zxdb/sinclair/pokes/h/Horace Goes to the Tower (2011)(The Mojon Twins).pok");
    assert_eq!(p.kind, FileKind::Pokes);
    assert_eq!(instructions(&e), None);

    let e = entry("0005671");
    let i = instructions(&e).unwrap();
    assert_eq!(i.path, "/pub/sinclair/games-info/w/WhereTimeStoodStill.txt");
    // Multi-language PDF vs English TXT: the text.
    assert_eq!(instructions(&entry("0000903")).unwrap().path, "/pub/sinclair/games-info/c/ChaseH.Q..txt");
    assert_eq!(pokes(&entry("0009457")), None);
}

#[test]
fn library_methods_match_free_functions() {
    let lib = offline_lib(&temp_dir("methods"));
    let e = entry("0005671");
    assert_eq!(lib.best_file(&e), best_file(&e));
    assert_eq!(lib.recommended(&e), recommended(&e));
    assert_eq!(lib.pokes(&e), pokes(&e));
    assert_eq!(lib.instructions(&e), instructions(&e));
}

// ------------------------------------------------------------ refusals

fn refusal(r: Result<Download, LibError>) -> (String, String) {
    match r {
        Err(LibError::NotDistributable { reason, web_page }) => (reason, web_page),
        Err(e) => panic!("expected a refusal, got {e:?}"),
        Ok(d) => panic!("expected a refusal, got {} bytes", d.bytes.len()),
    }
}

#[test]
fn denied_entries_are_never_downloaded() {
    let dir = temp_dir("denied");
    let lib = offline_lib(&dir);
    let e = entry("0009366");
    assert_eq!(e.availability, Availability::DistributionDenied);
    // Every file, game or additional, refused at once (no network).
    for f in e.files.iter().chain(&e.additional) {
        let (reason, page) = refusal(lib.download(&e, f));
        assert_eq!(reason, "Distribution denied by the copyright holder");
        assert_eq!(page, "https://spectrumcomputing.co.uk/entry/9366");
    }
    // Even when a copy is in the cache.
    let f = &e.files[0];
    seed_file(&dir, "/denied/entries/0009366/KnightLore.tzx.zip", b"PK\x03\x04");
    refusal(lib.download(&e, f));
    assert_eq!(lib.requests_made(), 0);
    let msg = lib.download(&e, f).unwrap_err().to_string();
    assert!(msg.contains("Distribution denied") && msg.contains("https://spectrumcomputing.co.uk/entry/9366"), "{msg}");
}

#[test]
fn other_unavailable_entries_are_refused_with_their_reason() {
    let lib = offline_lib(&temp_dir("unavailable"));
    let mut e = entry("0026600");
    for (a, needle) in [
        (Availability::NeverReleased, "Never released"),
        (Availability::MissingInAction, "Missing in action"),
        (Availability::DeniedStillForSale, "still sells"),
        (Availability::NotArchived, "available elsewhere"),
        (Availability::Unknown(String::new()), "No distribution permission"),
    ] {
        e.availability = a;
        let (reason, page) = refusal(lib.download(&e, &e.files[0]));
        assert!(reason.contains(needle), "{reason}");
        assert_eq!(page, "https://spectrumcomputing.co.uk/entry/26600");
    }
    assert_eq!(lib.requests_made(), 0);
}

#[test]
fn a_tampered_entry_is_checked_against_its_record() {
    let dir = temp_dir("tampered");
    seed_record(&dir, "0009366");
    let lib = offline_lib(&dir);
    // Claims to be available, with a file path on the mirrors.
    let mut e = entry("0009366");
    e.availability = Availability::Available;
    let mut f = e.files[0].clone();
    assert!(refusal(lib.download(&e, &f)).0.contains("denied"));
    f.path = "/pub/sinclair/games/k/KnightLore.tzx.zip".into();
    e.files[0] = f.clone();
    seed_file(&dir, &f.path, b"PK\x03\x04");
    let (reason, _) = refusal(lib.download(&e, &f));
    assert_eq!(reason, "Distribution denied by the copyright holder");
    assert_eq!(lib.requests_made(), 0);
}

#[test]
fn only_files_of_the_entry_on_the_mirrors() {
    let dir = temp_dir("foreign");
    seed_record(&dir, "0026600");
    let lib = offline_lib(&dir);
    let e = entry("0026600");
    // A file of another entry.
    let other = entry("0005671").files[0].clone();
    assert!(matches!(lib.download(&e, &other), Err(LibError::NotFound(_))));
    // A file hosted elsewhere.
    let mut ext = e.files[0].clone();
    ext.path = "https://example.com/HoraceGoesToTheTower.tzx.zip".into();
    assert!(refusal(lib.download(&e, &ext)).0.contains("not hosted on the ZXDB mirrors"));
    assert_eq!(lib.requests_made(), 0);
}

// ------------------------------------------------------------ cache

#[test]
fn details_come_from_the_cache() {
    let dir = temp_dir("details-cache");
    seed_record(&dir, "0026600");
    let lib = Library::with_api_base(dir.clone(), NO_API);
    let e = lib.details("26600").unwrap();
    assert_eq!(e.title, "Horace Goes to the Tower");
    assert_eq!(lib.details("0026600").unwrap(), e);
    assert_eq!(lib.requests_made(), 0);
    // Not cached and no network: a network error.
    assert!(matches!(lib.details("5671"), Err(LibError::Network(_))));
    assert_eq!(lib.requests_made(), 1);
    assert!(matches!(lib.details("x"), Err(LibError::NotFound(_))));
}

#[test]
fn stale_records_are_used_when_offline() {
    let dir = temp_dir("stale");
    seed_record(&dir, "0026600");
    let p = dir.join("api/games/0026600.json");
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 24 * 3600);
    std::fs::File::options().write(true).open(&p).unwrap().set_modified(old).unwrap();
    let lib = Library::with_api_base(dir.clone(), NO_API);
    // Too old: the network is tried, fails, and the old copy is used.
    assert_eq!(lib.details("26600").unwrap().title, "Horace Goes to the Tower");
    assert_eq!(lib.requests_made(), 1);
    // Offline mode: the same without trying.
    let lib = offline_lib(&dir);
    assert_eq!(lib.details("26600").unwrap().title, "Horace Goes to the Tower");
    assert_eq!(lib.requests_made(), 0);
}

#[test]
fn downloads_and_screens_come_from_the_cache() {
    let dir = temp_dir("files-cache");
    seed_record(&dir, "0026600");
    let lib = offline_lib(&dir);
    let e = lib.details("0026600").unwrap();
    let f = best_file(&e).unwrap();
    assert!(!lib.is_cached(f));
    let p = seed_file(&dir, &f.path, b"PK\x03\x04 a zip");
    assert!(lib.is_cached(f));
    let d = lib.download(&e, f).unwrap();
    assert!(d.from_cache);
    assert_eq!(d.bytes, b"PK\x03\x04 a zip");
    assert_eq!(d.file_name, "HoraceGoesToTheTower.tzx.zip");
    assert_eq!(std::path::PathBuf::from(&d.source), p);
    // Layout: files/<mirror path>.
    assert!(p.ends_with("files/pub/sinclair/games/h/HoraceGoesToTheTower.tzx.zip"));

    // Pokes path with spaces and brackets.
    let pk = pokes(&e).unwrap();
    seed_file(&dir, &pk.path, b"NInfinite lives\nZ 0 36000 0 0\nY\n");
    assert!(lib.download(&e, &pk).unwrap().bytes.starts_with(b"NInfinite"));

    // Loading screen: the .scr is preferred.
    seed_file(&dir, "/pub/sinclair/screens/load/h/scr/HoraceGoesToTheTower.scr", &[0x55; 6912]);
    let s = lib.screen(&e, ScreenKind::Loading).unwrap();
    assert_eq!((s.format, s.bytes.len()), (ImageFormat::Scr, 6912));
    seed_file(&dir, "/pub/sinclair/screens/in-game/h/HoraceGoesToTheTower.gif", b"GIF89a....");
    assert_eq!(lib.screen(&e, ScreenKind::Running).unwrap().format, ImageFormat::Gif);
    assert_eq!(lib.requests_made(), 0);
}

#[test]
fn screens_of_denied_entries_can_be_shown() {
    let dir = temp_dir("denied-screen");
    let lib = offline_lib(&dir);
    let e = entry("0009366");
    seed_file(&dir, "/pub/sinclair/screens/load/k/scr/KnightLore.scr", &[0xAA; 6912]);
    let s = lib.screen(&e, ScreenKind::Loading).unwrap();
    assert_eq!(s.format, ImageFormat::Scr);
    assert_eq!(s.path, "/pub/sinclair/screens/load/k/scr/KnightLore.scr");
    // A truncated .scr is skipped for the PNG (here: not cached, no network).
    seed_file(&dir, "/pub/sinclair/screens/load/k/scr/KnightLore.scr", &[0xAA; 100]);
    assert!(lib.screen(&e, ScreenKind::Loading).is_err());
    seed_file(&dir, "/zxscreens/0009366/KnightLore-load.png", b"\x89PNG\r\n\x1a\n");
    assert_eq!(lib.screen(&e, ScreenKind::Loading).unwrap().format, ImageFormat::Png);
    assert_eq!(lib.requests_made(), 0);
}

#[test]
fn search_pages_beyond_the_window_are_refused_without_network() {
    let lib = offline_lib(&temp_dir("window"));
    let q = Query { page: 600, page_size: 20, ..Query::default() };
    assert!(matches!(lib.search(&q), Err(LibError::NotFound(_))));
    assert_eq!(lib.requests_made(), 0);
}

#[test]
fn library_is_send_and_sync() {
    fn check<T: Send + Sync>() {}
    check::<Library>();
    check::<Entry>();
    check::<LibError>();
}
