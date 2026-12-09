//! The local ZXDB catalogue: parsing, mapping, the index, search, the
//! distribution rule, and the Library's choice of source.
//!
//! `fixtures/zxdb_mini.sql` is a handmade dump in ZXDB's format (CRLF
//! line endings, multi-row INSERTs); every title, label and file in it is
//! invented. `real_dump` runs on a real `ZXDB_mysql.sql.zip` only when one
//! is present: `$ZXDB_DUMP`, else `/root/thingy/dev-data/zxdb/` (the
//! development download, kept outside the project). It writes nothing into
//! the project.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use zx_library::zxdb::{self, Catalogue, CatalogueInfo};
use zx_library::*;

const MINI: &str = include_str!("fixtures/zxdb_mini.sql");

fn mini() -> Catalogue {
    zxdb::build(MINI.as_bytes(), MINI.len() as u64, CatalogueInfo::default(), &|_, _, _| true).unwrap()
}

/// A fresh directory under the system temp dir (never inside the project).
fn temp_dir(name: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "zx-library-zxdb-{name}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn crc32(d: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in d {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// A one-file zip, deflated or stored, dated 2026-12-01.
fn zip(name: &str, data: &[u8], deflate: bool) -> Vec<u8> {
    let body = if deflate {
        let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    } else {
        data.to_vec()
    };
    let method: u16 = if deflate { 8 } else { 0 };
    let date: u16 = ((2026 - 1980) << 9) | (12 << 5) | 1;
    let crc = crc32(data);
    let mut z = Vec::new();
    let common = |z: &mut Vec<u8>| {
        z.extend_from_slice(&20u16.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&method.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&date.to_le_bytes());
        z.extend_from_slice(&crc.to_le_bytes());
        z.extend_from_slice(&(body.len() as u32).to_le_bytes());
        z.extend_from_slice(&(data.len() as u32).to_le_bytes());
        z.extend_from_slice(&(name.len() as u16).to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
    };
    z.extend_from_slice(b"PK\x03\x04");
    common(&mut z);
    z.extend_from_slice(name.as_bytes());
    z.extend_from_slice(&body);
    let cd = z.len();
    z.extend_from_slice(b"PK\x01\x02");
    z.extend_from_slice(&20u16.to_le_bytes());
    common(&mut z);
    z.extend_from_slice(&[0; 10]); // comment len, disk, internal and external attributes
    z.extend_from_slice(&0u32.to_le_bytes()); // local header offset
    z.extend_from_slice(name.as_bytes());
    let cd_len = z.len() - cd;
    z.extend_from_slice(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    z.extend_from_slice(&(cd_len as u32).to_le_bytes());
    z.extend_from_slice(&(cd as u32).to_le_bytes());
    z.extend_from_slice(&0u16.to_le_bytes());
    z
}

/// A library (offline) with the fixture installed as its catalogue.
fn library(name: &str) -> (Library, PathBuf) {
    let dir = temp_dir(name);
    let z = dir.join("download.zip");
    std::fs::write(&z, zip("ZXDB_mysql.sql", MINI.as_bytes(), true)).unwrap();
    let lib = Library::new(dir.join("cache"));
    lib.set_offline(true);
    let info = lib.install_catalogue(&z, &CatalogueProgress::new()).unwrap();
    assert_eq!(info.dump_date.as_deref(), Some("2026-12-01"));
    (lib, dir)
}

// ------------------------------------------------------------ mapping

#[test]
fn counts_and_availability() {
    let c = mini();
    assert_eq!(c.counts(), (12, 6));
    assert_eq!(c.details("1002").unwrap().availability, Availability::DistributionDenied);
    assert_eq!(c.details("1003").unwrap().availability, Availability::DeniedStillForSale);
    assert_eq!(c.details("1004").unwrap().availability, Availability::MissingInAction);
    assert_eq!(c.details("1011").unwrap().availability, Availability::Duplicated);
    assert_eq!(c.details("1012").unwrap().availability, Availability::NeverReleased);
    assert_eq!(c.details("1013").unwrap().availability, Availability::Unknown(String::new()));
    assert!(matches!(c.details("4242"), Err(LibError::NotFound(_))));
    assert!(matches!(c.details("x"), Err(LibError::NotFound(_))));
}

#[test]
fn maps_a_full_entry() {
    let e = mini().details("0001001").unwrap();
    assert_eq!(e.id, "0001001");
    assert_eq!(e.title, "Zorblax's Revenge");
    assert_eq!(e.year, Some(1985));
    assert_eq!(e.publishers, ["Quantum Pixel Ltd"]);
    assert_eq!(e.authors, ["J. Q. Coder", "Ann Artist"]); // by author_seq
    assert_eq!(e.genre.as_deref(), Some("Arcade Game: Shoot-em-up"));
    assert_eq!(e.genre_type.as_deref(), Some("Arcade Game"));
    assert_eq!(e.genre_subtype.as_deref(), Some("Shoot-em-up"));
    assert_eq!(e.machine_type.as_deref(), Some("ZX-Spectrum 48K"));
    assert_eq!(e.availability, Availability::Available);
    assert_eq!(e.score, Some(8.25));
    assert_eq!(e.votes, Some(40));
    assert_eq!(e.players, Some(2));
    assert_eq!(e.language.as_deref(), Some("English"));
    assert_eq!(e.content_type.as_deref(), Some("SOFTWARE"));
    assert_eq!(e.controls, ["Kempston Joystick"]);
    assert_eq!(e.features, ["AY Sound"]); // the theme tag is not a feature
    assert_eq!(e.requires_hardware, ["Hyper Mouse"]);
    assert_eq!(e.remarks.as_deref(), Some("Sequel to Blorb.\r\nTwo players take turns."));
    assert_eq!(e.known_errors.as_deref(), Some("Crashes on level 9."));
    assert_eq!(e.web_page, "https://spectrumcomputing.co.uk/entry/1001");

    // Program files, by release, with their release's publisher.
    assert_eq!(e.files.len(), 2);
    let tzx = &e.files[0];
    assert_eq!(tzx.path, "/pub/sinclair/games/z/ZorblaxsRevenge.tzx.zip");
    assert_eq!(tzx.kind, FileKind::Tape);
    assert_eq!(tzx.type_name, "Tape image");
    assert_eq!(tzx.format, "Perfect tape (TZX)");
    assert_eq!(tzx.origin.as_deref(), Some("Original release (O)"));
    assert_eq!(tzx.encoding.as_deref(), Some("SpeedLock 7"));
    assert_eq!(tzx.language.as_deref(), Some("English"));
    assert_eq!(tzx.size, Some(12345));
    assert_eq!(tzx.release, Some(0));
    assert_eq!(tzx.publisher.as_deref(), Some("Quantum Pixel Ltd"));
    let tap = &e.files[1];
    assert_eq!(tap.format, "Tape (TAP)");
    assert_eq!(tap.release, Some(1));
    assert_eq!(tap.publisher.as_deref(), Some("Budget Blasters"));
    assert_eq!(tap.encoding, None); // "None"
    assert_eq!(tap.comments.as_deref(), Some("Budget re-release, 'side A' only"));

    // Everything else is an additional download.
    let kinds: Vec<FileKind> = e.additional.iter().map(|f| f.kind).collect();
    assert_eq!(
        kinds,
        [
            FileKind::Screen,
            FileKind::Screen,
            FileKind::Pokes,
            FileKind::Instructions,
            FileKind::Other,
            FileKind::Inlay,
            FileKind::Inlay
        ]
    );
    // Covers: front first, with their format and mirror path.
    assert_eq!(
        e.covers,
        [
            Cover {
                side: CoverSide::Front,
                path: "/pub/sinclair/games-inlays/z/ZorblaxsRevenge.jpg".into(),
                format: ImageFormat::Jpeg
            },
            Cover {
                side: CoverSide::Back,
                path: "/pub/sinclair/games-inlays/z/ZorblaxsRevenge-Back.jpg".into(),
                format: ImageFormat::Jpeg
            },
        ]
    );
    assert!(e.additional.iter().all(|f| f.release.is_none()));
    assert_eq!(e.additional[2].path, "/zxdb/sinclair/pokes/z/Zorblax's Revenge (1985)(Quantum Pixel).pok");
    assert_eq!(pokes(&e).unwrap().format, "Pokes (POK)");
    assert_eq!(instructions(&e).unwrap().path, "/pub/sinclair/games-info/z/ZorblaxsRevenge.txt");

    // Screens: the .scr loading screen and the in-game GIF.
    assert_eq!(e.screens.len(), 2);
    assert_eq!(e.screens[0].kind, ScreenKind::Loading);
    assert_eq!(e.screens[0].scr_path.as_deref(), Some("/pub/sinclair/screens/load/z/scr/ZorblaxsRevenge.scr"));
    assert_eq!(e.screens[1].kind, ScreenKind::Running);
    assert_eq!(e.screens[1].image_path.as_deref(), Some("/pub/sinclair/screens/in-game/z/ZorblaxsRevenge.gif"));

    // The picks work on it as on a ZXInfo record.
    assert_eq!(best_file(&e).unwrap().path, tzx.path);
    let s = recommended(&e);
    assert_eq!(s.model, model::K48);
    assert_eq!(s.joystick.as_deref(), Some(joystick::KEMPSTON));
    assert!(s.needs.contains(&needs::AY.to_string()), "{s:?}");
}

#[test]
fn maps_other_entries() {
    let c = mini();
    let e = c.details("1003").unwrap();
    assert_eq!(e.files[0].kind, FileKind::Plus3Disk);
    assert_eq!(e.machine_type.as_deref(), Some("ZX-Spectrum 128 +3"));
    assert_eq!(e.genre_type.as_deref(), Some("Adventure Game"));
    let e = c.details("1009").unwrap();
    assert_eq!(e.content_type.as_deref(), Some("HARDWARE"));
    let e = c.details("1010").unwrap();
    assert_eq!(e.title, "Café Racer");
    assert_eq!(e.year, None);
    assert_eq!(e.genre.as_deref(), Some("Arcade Game: Race 'n' Chase"));
    assert_eq!(e.language.as_deref(), Some("Spanish"));
    let e = c.details("1004").unwrap();
    assert!(e.files.is_empty() && e.additional.is_empty() && e.screens.is_empty());
    assert_eq!(e.publishers, Vec::<String>::new());
}

#[test]
fn maps_covers() {
    let c = mini();
    // A PDF inlay is not a picture; a cartridge box scan is a cover.
    assert!(c.details("1003").unwrap().covers.is_empty());
    let box_scan = c.details("1005").unwrap().covers;
    assert_eq!(box_scan.len(), 1);
    assert_eq!((box_scan[0].side, box_scan[0].format), (CoverSide::Other, ImageFormat::Png));
    // Search hits carry the covers too (for the result cards).
    let hit = &c.search(&Query::text("zorblax's revenge")).hits[0];
    assert_eq!(hit.covers, c.details("1001").unwrap().covers);
}

// ------------------------------------------------------------ index

#[test]
fn index_round_trip() {
    let c = mini();
    let bytes = c.encode();
    let d = Catalogue::decode(&bytes).unwrap();
    assert_eq!(d.counts(), c.counts());
    for id in 1001..=1013 {
        assert_eq!(d.details(&id.to_string()).ok(), c.details(&id.to_string()).ok(), "entry {id}");
    }
    assert_eq!(d.info.index_size, bytes.len() as u64);
    assert_eq!(d.search(&Query::text("zorblax")), c.search(&Query::text("zorblax")));

    // Damage, truncation, another version, another file: refused.
    let mut bad = bytes.clone();
    let n = bad.len() / 2;
    bad[n] ^= 0x55;
    assert!(Catalogue::decode(&bad).is_err());
    assert!(Catalogue::decode(&bytes[..bytes.len() - 1]).is_err());
    let mut other = bytes.clone();
    other[8] = other[8].wrapping_add(1);
    assert!(matches!(Catalogue::decode(&other), Err(LibError::Parse(m)) if m.contains("version")));
    assert!(Catalogue::decode(b"PK\x03\x04 not an index at all, no").is_err());
}

// ------------------------------------------------------------ search

fn titles(p: &SearchPage) -> Vec<&str> {
    p.hits.iter().map(|h| h.title.as_str()).collect()
}

#[test]
fn browse_catalogue_preserves_order_and_keeps_its_snapshot_after_removal() {
    let (lib, dir) = library("browse");
    let query = Query { sort: Sort::Title, page_size: 2, ..Query::default() };
    let browse = lib.browse_catalogue(&query).unwrap();
    assert!(browse.len() > 2);
    for index in 0..browse.len() {
        let page = lib.search(&Query { page: (index / 2) as u32, ..query.clone() }).unwrap();
        let summary = &page.hits[index % 2];
        assert_eq!(browse.summary(index).as_ref(), Some(summary));
        assert_eq!(browse.title(index), Some(summary.title.as_str()));
        assert_eq!(browse.id(index).as_deref(), Some(summary.id.as_str()));
        assert_eq!(browse.position(&summary.id), Some(index));
    }
    assert!(browse.summary(browse.len()).is_none());
    lib.remove_catalogue().unwrap();
    assert!(lib.browse_catalogue(&query).is_none());
    assert!(browse.summary(browse.len() - 1).is_some());
    assert_eq!(lib.requests_made(), 0);
    drop(browse);
    drop(lib);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn search_by_title_alias_publisher_and_author() {
    let c = mini();
    // Exact title first; the mod ranks below the original.
    assert_eq!(titles(&c.search(&Query::text("zorblax"))), ["Zorblax's Revenge", "Zorblax Remix"]);
    assert_eq!(titles(&c.search(&Query::text("ZORBLAXS revenge"))), ["Zorblax's Revenge"]);
    // Aliases (re-release and translated titles).
    assert_eq!(titles(&c.search(&Query::text("venganza"))), ["Zorblax's Revenge"]);
    assert_eq!(titles(&c.search(&Query::text("ixx caverns"))), ["Crystal Caverns of Ixx"]);
    // Publishers of any release, and authors.
    // Equal matches: the better known (more votes) first.
    assert_eq!(titles(&c.search(&Query::text("budget blasters"))), ["Zorblax's Revenge", "Zorblax Remix"]);
    assert_eq!(titles(&c.search(&Query::text("ledger"))), ["Spreadsheet Wizard", "Zorblax Remix"]);
    // Accents folded.
    assert_eq!(titles(&c.search(&Query::text("cafe"))), ["Café Racer"]);
    assert_eq!(c.search(&Query::text("nothing like this")).total, 0);
    // Hardware is not listed, ZX81 titles are not Spectrum titles.
    assert_eq!(c.search(&Query::text("hyper mouse")).total, 0);
    assert_eq!(c.search(&Query::text("qwerty")).total, 0);
    let h = &c.search(&Query::text("zorblax")).hits[0];
    assert_eq!(h.id, "0001001");
    assert_eq!(h.year, Some(1985));
    assert_eq!(h.publishers, ["Quantum Pixel Ltd"]);
    assert_eq!(h.machine_type.as_deref(), Some("ZX-Spectrum 48K"));
    assert!(h.is_distributable());
    assert_eq!(h.screens.len(), 2);
}

#[test]
fn search_filters_sorts_and_pages() {
    let c = mini();
    let all = c.search(&Query::default());
    // Every software entry for a Spectrum or Pentagon (not 1008, 1009).
    assert_eq!(all.total, 10);
    let q = |f: fn(&mut Query)| {
        let mut q = Query::default();
        f(&mut q);
        c.search(&q)
    };
    // No text: the better known first.
    assert_eq!(titles(&q(|q| q.machine = MachineFilter::Spectrum128K)), ["Zorblax Remix", "Blorb"]);
    assert_eq!(titles(&q(|q| q.machine = MachineFilter::Plus3)), ["Crystal Caverns of Ixx"]);
    assert_eq!(titles(&q(|q| q.machine = MachineFilter::Pentagon)), ["Moonbase Mayhem"]);
    assert_eq!(q(|q| q.machine = MachineFilter::Spectrum48K).total, 7);
    assert_eq!(titles(&q(|q| q.genre = Some("Puzzle Game".into()))), ["Blorb"]);
    assert_eq!(q(|q| q.genre = Some("GAMES".into())).total, 9); // not the business program
    assert_eq!(titles(&q(|q| q.genre = Some("General".into()))), ["Spreadsheet Wizard"]);
    let years = q(|q| {
        q.year_from = Some(1986);
        q.year_to = Some(1988);
        q.sort = Sort::Year;
    });
    assert_eq!(titles(&years), ["Blorb", "Crystal Caverns of Ixx"]);
    let avail = q(|q| {
        q.only_available = true;
        q.sort = Sort::Title;
    });
    assert_eq!(titles(&avail), ["Café Racer", "Spreadsheet Wizard", "Zorblax Remix", "Zorblax's Revenge"]);
    let newest = q(|q| q.sort = Sort::YearNewest);
    assert_eq!(&titles(&newest)[..3], ["Zorblax Remix", "Moonbase Mayhem", "Crystal Caverns of Ixx"]);
    let best = q(|q| q.sort = Sort::Score);
    assert_eq!(&titles(&best)[..3], ["Zorblax's Revenge", "Spreadsheet Wizard", "Zorblax Remix"]);
    // Paging.
    let p0 = q(|q| {
        q.sort = Sort::Title;
        q.page_size = 4;
    });
    let p2 = q(|q| {
        q.sort = Sort::Title;
        q.page_size = 4;
        q.page = 2;
    });
    assert_eq!((p0.hits.len(), p0.page_count(), p0.has_more()), (4, 3, true));
    assert_eq!((p2.hits.len(), p2.has_more()), (2, false));
    // Random picks stay within the filters.
    let lib_q = Query { only_available: true, ..Query::default() };
    let mut seed = 7u64;
    for _ in 0..20 {
        let r = c.random(&lib_q, 3, || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            seed >> 33
        });
        assert_eq!(r.len(), 3);
        assert!(r.iter().all(|h| h.is_distributable()));
        let mut ids: Vec<&str> = r.iter().map(|h| h.id.as_str()).collect();
        ids.dedup();
        assert_eq!(ids.len(), 3);
    }
}

// ------------------------------------------------------------ the Library

#[test]
fn library_uses_the_local_catalogue_offline() {
    let (lib, dir) = library("source");
    let page = lib.search(&Query::text("zorblax")).unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(lib.details("1001").unwrap().title, "Zorblax's Revenge");
    let r = lib.random(&Query { only_available: true, ..Query::default() }, 2).unwrap();
    assert_eq!(r.len(), 2);
    assert_eq!(lib.requests_made(), 0, "the local catalogue needs no network");

    // A new Library on the same cache loads the index.
    let again = Library::new(dir.join("cache"));
    again.set_offline(true);
    let info = again.catalogue_info().unwrap();
    assert_eq!((info.entries, info.available), (12, 6));
    assert_eq!(info.dump_date.as_deref(), Some("2026-12-01"));
    assert!(info.index_size > 0 && info.source_size > 0);
    assert_eq!(again.search(&Query::text("blorb")).unwrap().total, 1);

    // A damaged index is rebuilt from the kept dump.
    let idx = dir.join("cache/zxdb/catalogue.idx");
    let mut b = std::fs::read(&idx).unwrap();
    let n = b.len() - 3;
    b[n] ^= 1;
    std::fs::write(&idx, &b).unwrap();
    let rebuilt = Library::new(dir.join("cache"));
    rebuilt.set_offline(true);
    assert_eq!(rebuilt.catalogue_info().map(|i| i.entries), Some(12));
    assert!(zx_library::zxdb::Catalogue::decode(&std::fs::read(&idx).unwrap()).is_ok());

    // Remove: both files go, and the ZXInfo API is the source again
    // (offline here, so a network error).
    rebuilt.remove_catalogue().unwrap();
    assert!(!dir.join("cache/zxdb").exists());
    assert!(rebuilt.catalogue_info().is_none());
    assert!(matches!(rebuilt.search(&Query::text("blorb")), Err(LibError::Network(_))));
    // Offline: no download, no check.
    assert!(matches!(rebuilt.download_catalogue(&CatalogueProgress::new()), Err(LibError::Network(_))));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn install_refuses_bad_files_and_keeps_the_old_catalogue() {
    let (lib, dir) = library("bad");
    let junk = dir.join("junk.zip");
    for bytes in [
        b"not a zip".to_vec(),
        zip("readme.txt", b"hello", false),
        zip("ZXDB_mysql.sql", b"INSERT INTO `entries` (`id`) VALUES ('unterminated", false),
        zip("ZXDB_mysql.sql", b"-- an empty dump\r\n", true),
        {
            let mut z = zip("ZXDB_mysql.sql", MINI.as_bytes(), true);
            z[100] ^= 0xFF; // damage the deflate stream
            z
        },
    ] {
        std::fs::write(&junk, &bytes).unwrap();
        let r = lib.install_catalogue(&junk, &CatalogueProgress::new());
        assert!(matches!(r, Err(LibError::Parse(_))), "{r:?}");
        assert_eq!(lib.catalogue_info().map(|i| i.entries), Some(12));
    }
    // A stored (uncompressed) zip works too.
    std::fs::write(&junk, zip("ZXDB_mysql.sql", MINI.as_bytes(), false)).unwrap();
    assert!(lib.install_catalogue(&junk, &CatalogueProgress::new()).is_ok());
    // Cancel.
    let p = CatalogueProgress::new();
    p.cancel();
    assert_eq!(lib.install_catalogue(&junk, &p), Err(LibError::Cancelled));
    assert_eq!(lib.catalogue_info().map(|i| i.entries), Some(12));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn distribution_rule_on_the_local_catalogue() {
    let (lib, dir) = library("rule");
    // Denied, still for sale, MIA, never released, duplicated, unknown:
    // refused before any network or cache access.
    for (id, why) in [
        ("1002", "denied"),
        ("1003", "still sells"),
        ("1004", "Missing in action"),
        ("1012", "Never released"),
        ("1011", "Duplicate"),
        ("1013", "No distribution permission"),
    ] {
        let e = lib.details(id).unwrap();
        let file = e.files.first().cloned().unwrap_or(GameFile {
            path: "/pub/sinclair/games/x/X.tzx.zip".into(),
            size: None,
            kind: FileKind::Tape,
            type_name: "Tape image".into(),
            format: "Perfect tape (TZX)".into(),
            origin: None,
            comments: None,
            encoding: None,
            language: None,
            release: Some(0),
            publisher: None,
        });
        match lib.download(&e, &file) {
            Err(LibError::NotDistributable { reason, web_page }) => {
                assert!(reason.contains(why), "{id}: {reason}");
                assert_eq!(web_page, e.web_page);
            }
            r => panic!("{id}: {r:?}"),
        }
    }
    // Available, but the file is on /denied/ or elsewhere: refused.
    let remix = lib.details("1007").unwrap();
    let demo = remix.files.iter().find(|f| f.path.starts_with("/denied/")).unwrap();
    assert!(matches!(lib.download(&remix, demo), Err(LibError::NotDistributable { .. })));
    assert!(lib.file_urls(demo).is_empty());
    let zorblax = lib.details("1001").unwrap();
    let remote = zorblax.additional.iter().find(|f| f.path.starts_with("https://")).unwrap();
    assert!(matches!(lib.download(&zorblax, remote), Err(LibError::NotDistributable { .. })));
    // A file of another entry: refused.
    let mut foreign = zorblax.files[0].clone();
    foreign.path = "/pub/sinclair/games/b/Blorb.tzx.zip".into();
    assert!(matches!(lib.download(&zorblax, &foreign), Err(LibError::NotFound(_))));
    // A forged "Available" copy of a denied entry: the record says no.
    let mut forged = lib.details("1002").unwrap();
    forged.availability = Availability::Available;
    let f = forged.files[0].clone();
    assert!(matches!(lib.download(&forged, &f), Err(LibError::NotDistributable { .. })));
    // Available and on the mirrors: served (from the cache here, offline).
    let tzx = &zorblax.files[0];
    assert_eq!(
        lib.file_urls(tzx),
        [
            "https://spectrumcomputing.co.uk/pub/sinclair/games/z/ZorblaxsRevenge.tzx.zip",
            "https://worldofspectrum.net/pub/sinclair/games/z/ZorblaxsRevenge.tzx.zip",
            "https://zxinfo.dk/media/pub/sinclair/games/z/ZorblaxsRevenge.tzx.zip",
        ]
    );
    let cached = dir.join("cache/files/pub/sinclair/games/z/ZorblaxsRevenge.tzx.zip");
    std::fs::create_dir_all(cached.parent().unwrap()).unwrap();
    std::fs::write(&cached, zip("ZorblaxsRevenge.tzx", b"ZXTape!\x1a\x01\x14", true)).unwrap();
    let dl = lib.download(&zorblax, tzx).unwrap();
    assert!(dl.from_cache);
    assert_eq!(dl.file_name, "ZorblaxsRevenge.tzx.zip");
    assert_eq!(lib.requests_made(), 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn covers_screens_and_thumbnails_come_from_the_capped_cache() {
    let (lib, dir) = library("images");
    let e = lib.details("1001").unwrap();
    let files = dir.join("cache/files");
    let front = files.join("pub/sinclair/games-inlays/z/ZorblaxsRevenge.jpg");
    let scr = files.join("pub/sinclair/screens/load/z/scr/ZorblaxsRevenge.scr");
    std::fs::create_dir_all(front.parent().unwrap()).unwrap();
    std::fs::create_dir_all(scr.parent().unwrap()).unwrap();
    std::fs::write(&front, b"\xFF\xD8\xFF\xE0 an invented test picture").unwrap();
    std::fs::write(&scr, [0x38u8; 6912]).unwrap();

    // Offline: what is cached is shown, what is not is refused.
    let c = lib.cover(&e, CoverSide::Front).unwrap();
    assert_eq!((c.format, c.path.as_str()), (ImageFormat::Jpeg, "/pub/sinclair/games-inlays/z/ZorblaxsRevenge.jpg"));
    assert!(matches!(lib.cover(&e, CoverSide::Back), Err(LibError::Network(m)) if m.starts_with("offline")));
    assert_eq!(lib.screen(&e, ScreenKind::Loading).unwrap().format, ImageFormat::Scr);
    assert!(matches!(lib.cover(&lib.details("1002").unwrap(), CoverSide::Front), Err(LibError::NotFound(_))));

    // Card pictures made by the frontend are kept with the images.
    assert_eq!(lib.cached_thumbnail("0001001", "cover"), None);
    lib.store_thumbnail("0001001", "cover", &[7u8; 300]);
    assert_eq!(lib.cached_thumbnail("0001001", "cover").as_deref(), Some(&[7u8; 300][..]));
    assert!(lib.image_cache_size() >= 300 + 6912);
    assert_eq!(lib.requests_made(), 0);

    // After a restart: the same, from disk.
    let again = Library::new(dir.join("cache"));
    again.set_offline(true);
    let e = again.details("1001").unwrap();
    assert!(again.cover(&e, CoverSide::Front).is_ok());
    assert!(again.screen(&e, ScreenKind::Loading).is_ok());
    assert!(again.cached_thumbnail("0001001", "cover").is_some());
    assert_eq!(again.requests_made(), 0);

    // A cap below the usage evicts; Clear removes the rest, not the games.
    let game = files.join("pub/sinclair/games/z/ZorblaxsRevenge.tzx.zip");
    std::fs::create_dir_all(game.parent().unwrap()).unwrap();
    std::fs::write(&game, zip("ZorblaxsRevenge.tzx", b"ZXTape!\x1a\x01\x14", true)).unwrap();
    again.set_image_cache_cap(1000);
    assert!(again.image_cache_size() <= 1000);
    assert!(!scr.exists(), "the biggest, least recently used image went");
    assert!(again.clear_image_cache() > 0);
    assert_eq!(again.image_cache_size(), 0);
    assert!(again.cached_thumbnail("0001001", "cover").is_none());
    assert!(game.is_file());
    assert!(again.download(&e, &e.files[0]).unwrap().from_cache);
    let _ = std::fs::remove_dir_all(dir);
}

// ------------------------------------------------------------ the real dump

fn real_zip() -> Option<PathBuf> {
    let p = std::env::var_os("ZXDB_DUMP")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new("/root/thingy/dev-data/zxdb/ZXDB_mysql.sql.zip").to_path_buf());
    p.is_file().then_some(p)
}

fn real() -> Option<Catalogue> {
    let Some(p) = real_zip() else {
        eprintln!("no ZXDB_mysql.sql.zip ($ZXDB_DUMP or /root/thingy/dev-data/zxdb/): skipped");
        return None;
    };
    let t = std::time::Instant::now();
    let c = zxdb::build_from_zip(&p, None, &|_, _, _| true).unwrap();
    eprintln!("parsed and indexed the real dump in {:.2} s", t.elapsed().as_secs_f64());
    Some(c)
}

#[test]
fn real_dump() {
    let Some(c) = real() else { return };
    assert_eq!(c.counts(), (44_896, 32_458));
    assert_eq!(c.info.dump_date.as_deref().map(|d| d.len()), Some(10));

    // Known titles, found by search, with sensible details.
    let first = |q: &str| c.search(&Query::text(q)).hits.into_iter().next().unwrap();
    let skiing = first("horace goes skiing");
    assert_eq!((skiing.title.as_str(), skiing.year), ("Horace Goes Skiing", Some(1983)));
    let e = c.details(&skiing.id).unwrap();
    assert_eq!(e.publishers, ["Sinclair Research Ltd"]);
    assert_eq!(e.availability, Availability::Available);
    let f = best_file(&e).unwrap();
    assert_eq!(f.kind, FileKind::Tape);
    assert!(f.path.starts_with("/pub/sinclair/games/h/"), "{}", f.path);

    let jsw = first("jet set willy");
    assert_eq!(jsw.title, "Jet Set Willy");
    let e = c.details(&jsw.id).unwrap();
    assert!(!e.is_distributable());
    assert!(e.authors.iter().any(|a| a.contains("Matthew Smith")), "{:?}", e.authors);

    // The search by publisher finds Ultimate's titles.
    let ultimate = c.search(&Query { text: "ultimate play the game".into(), page_size: 50, ..Query::default() });
    assert!(ultimate.hits.iter().any(|h| h.title == "Knight Lore"), "{:?}", titles(&ultimate));

    // The ZXInfo records in tests/fixtures came from the same database:
    // the local mapping must give the same files, years and availability.
    for name in [
        "game_0026600_horace_goes_to_the_tower.json",
        "game_0002350_horace_and_the_spiders.json",
        "game_0009366_knight_lore.json",
        "game_0009457_acheton.json",
        "game_0000903_chase_hq.json",
    ] {
        let json = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name))
            .unwrap();
        let api = Entry::from_json(&json).unwrap();
        let local = c.details(&api.id).unwrap();
        assert_eq!(local.title, api.title, "{name}");
        assert_eq!(local.year, api.year, "{name}");
        assert_eq!(local.availability, api.availability, "{name}");
        assert_eq!(local.machine_type, api.machine_type, "{name}");
        assert_eq!(local.genre, api.genre, "{name}");
        let paths = |e: &Entry| {
            let mut v: Vec<String> = e.files.iter().map(|f| f.path.clone()).collect();
            v.sort();
            v
        };
        assert_eq!(paths(&local), paths(&api), "{name}");
        for f in &api.files {
            let l = local.files.iter().find(|x| x.path == f.path).unwrap();
            assert_eq!((&l.format, &l.type_name, l.kind), (&f.format, &f.type_name, f.kind), "{name} {}", f.path);
        }
        assert_eq!(best_file(&local).map(|f| &f.path), best_file(&api).map(|f| &f.path), "{name}");
    }

    // File links: the program files of "Available" entries map onto the
    // mirrors; links elsewhere and /denied/ files never do.
    let urls_dir = temp_dir("real-urls");
    let lib = Library::new(urls_dir.clone());
    lib.set_offline(true);
    let (mut on, mut off) = (0, 0);
    for (_, link) in c.file_links() {
        let f = GameFile {
            path: link.to_string(),
            size: None,
            kind: FileKind::Other,
            type_name: String::new(),
            format: String::new(),
            origin: None,
            comments: None,
            encoding: None,
            language: None,
            release: None,
            publisher: None,
        };
        let urls = lib.file_urls(&f);
        if link.starts_with("/pub/") || link.starts_with("/zxdb/") {
            assert!(!urls.is_empty() || link.contains("..") || link.contains('?') || link.contains('#'), "{link}");
            assert!(urls.iter().all(|u| u.starts_with("https://spectrumcomputing.co.uk/")
                || u.starts_with("https://worldofspectrum.net/")
                || u.starts_with("https://zxinfo.dk/media/")));
            on += 1;
        } else {
            assert!(urls.is_empty(), "{link}");
            off += 1;
        }
    }
    eprintln!("file links: {on} on the mirrors, {off} elsewhere or denied");
    assert!(on > 140_000, "{on}");
    let available_programs = (1..=70_000u32)
        .filter_map(|id| c.details(&id.to_string()).ok())
        .filter(|e| e.is_distributable())
        .filter(|e| best_file(e).is_some())
        .count();
    eprintln!("Available entries with a playable file: {available_programs}");
    assert!(available_programs > 25_000);

    // Covers: entries with a front inlay scan (a picture on the mirrors).
    let with_front = (1..=70_000u32)
        .filter_map(|id| c.details(&id.to_string()).ok())
        .filter(|e| {
            e.covers.iter().any(|c| {
                c.side == CoverSide::Front && !lib.file_urls(&GameFile { path: c.path.clone(), ..cover_file() }).is_empty()
            })
        })
        .count();
    eprintln!("entries with a front cover: {with_front}");
    assert!(with_front > 5_000, "{with_front}");
    let _ = std::fs::remove_dir_all(urls_dir);
}

fn cover_file() -> GameFile {
    GameFile {
        path: String::new(),
        size: None,
        kind: FileKind::Inlay,
        type_name: "Inlay - Front".into(),
        format: String::new(),
        origin: None,
        comments: None,
        encoding: None,
        language: None,
        release: None,
        publisher: None,
    }
}

/// Downloads 5 small "Available" games from the mirrors, end to end (the
/// only network use of these tests): `cargo test -p zx-library --test zxdb
/// -- --ignored`. Needs the real dump.
#[test]
#[ignore]
fn real_dump_downloads_from_the_mirrors() {
    let Some(zip) = real_zip() else { return };
    let dir = temp_dir("mirrors");
    let lib = Library::new(dir.join("cache"));
    lib.install_catalogue(&zip, &CatalogueProgress::new()).unwrap();
    lib.set_min_interval(std::time::Duration::from_secs(2));
    let mut picked = Vec::new();
    for q in ["horace goes skiing", "zx chess", "hungry horace", "planetoids", "space raiders"] {
        let page = lib.search(&Query { text: q.into(), only_available: true, ..Query::default() }).unwrap();
        let Some(h) = page.hits.first() else { continue };
        let e = lib.details(&h.id).unwrap();
        if let Some(f) = best_file(&e).cloned()
            && f.size.is_some_and(|s| s < 64_000)
        {
            picked.push((e, f));
        }
    }
    assert!(picked.len() <= 5);
    for (e, f) in &picked {
        let before = lib.requests_made();
        let r = lib.download(e, f);
        match &r {
            Ok(d) => eprintln!(
                "{} ({}): {} bytes from {} ({} request(s))",
                e.title,
                e.id,
                d.bytes.len(),
                d.source,
                lib.requests_made() - before
            ),
            Err(err) => eprintln!("{} ({}): {err}", e.title, e.id),
        }
        let d = r.unwrap();
        assert!(d.bytes.starts_with(b"PK"));
        let mut m = zx::Machine::new(zx::Model::Spectrum48k);
        m.load_file(&d.file_name, &d.bytes).unwrap();
    }
    assert!(lib.requests_made() <= 5 * 3);
    let _ = std::fs::remove_dir_all(dir);
}

/// Local titles (TOSEC: title, year, publisher) matched to entries, on the
/// handmade dump: the title must be the same (normalised), and the year or
/// the publisher of some release must agree.
#[test]
fn match_local_titles() {
    let cat = mini();
    let m = |t: &str, y: Option<u16>, p: &str| cat.match_title(t, y, p);
    // Title, year and publisher of the first release.
    assert_eq!(m("Zorblax's Revenge", Some(1985), "Quantum Pixel Ltd").as_deref(), Some("0001001"));
    // Punctuation and case do not matter; a re-release's year and label count.
    assert_eq!(m("ZORBLAXS REVENGE", Some(1987), "Budget Blasters").as_deref(), Some("0001001"));
    // A shortened label still agrees ("Quantum Pixel" in "Quantum Pixel Ltd").
    assert_eq!(m("Zorblax's Revenge", None, "Quantum Pixel").as_deref(), Some("0001001"));
    // The year alone is enough when there is no publisher.
    assert_eq!(m("Blorb", Some(1986), "").as_deref(), Some("0001002"));
    // Accents folded: "Cafe" is "Café"; but the entry has no year or
    // publisher to agree with, so it stays unmatched.
    assert_eq!(m("Cafe Racer", Some(1990), "Someone"), None);
    // The same title with nothing else agreeing is not a match.
    assert_eq!(m("Zorblax's Revenge", Some(1999), "Nobody Soft"), None);
    // Unknown titles stay unmatched.
    assert_eq!(m("Nothing Like It", Some(1985), "Quantum Pixel Ltd"), None);
    // The publisher of another release than the year's still agrees.
    assert_eq!(m("Crystal Caverns of Ixx", None, "Ixx Software").as_deref(), Some("0001003"));
    // A series' part: the title after " - ".
    assert_eq!(m("Blorb Saga 2 - Blorb", Some(1986), "Quantum Pixel").as_deref(), Some("0001002"));
    // TOSEC puts articles last.
    assert_eq!(zxdb::match_key("Hobbit, The"), "the hobbit");
    assert_eq!(zxdb::match_key("Manic Miner"), "manic miner");
    // Through the Library: None without a local catalogue.
    let lib = Library::new(temp_dir("match"));
    lib.set_offline(true);
    assert_eq!(lib.match_titles(&[("Blorb".into(), Some(1986), String::new())]), None);
}
