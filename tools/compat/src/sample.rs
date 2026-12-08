//! Choosing the sample (ZXDB searches and records through zx-library) and
//! downloading its files.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use zx_library::*;

/// A row of sample.tsv (all its columns, for the record).
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct SampleRow {
    pub id: String,
    pub title: String,
    pub year: String,
    pub machine: String,
    pub score: String,
    pub votes: String,
    pub categories: String,
    pub file: String,
    pub encoding: String,
}

pub fn read_sample(path: &Path) -> Vec<SampleRow> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let g = |i: usize| f.get(i).unwrap_or(&"").to_string();
            SampleRow {
                id: g(0),
                title: g(1),
                year: g(2),
                machine: g(3),
                score: g(4),
                votes: g(5),
                categories: g(6),
                file: g(7),
                encoding: g(8),
            }
        })
        .collect()
}

/// Every page of a search (up to `max_pages`).
fn all_pages(lib: &Library, q: &Query, max_pages: u32) -> Vec<Summary> {
    let mut out = Vec::new();
    for page in 0..max_pages {
        let q = Query { page, page_size: 50, ..q.clone() };
        match lib.search(&q) {
            Ok(p) => {
                let more = p.has_more();
                out.extend(p.hits);
                if !more {
                    break;
                }
            }
            Err(e) => {
                eprintln!("search {q:?}: {e}");
                break;
            }
        }
    }
    out
}

fn votes(s: &Summary) -> (u32, i64) {
    (s.votes.unwrap_or(0), (s.score.unwrap_or(0.0) * 100.0) as i64)
}

/// Candidate pools (pool name -> ids, best voted first) from the ZXInfo
/// API's searches.
fn api_pools(lib: &Library) -> BTreeMap<String, Vec<String>> {
    let games = || Some("GAMES".to_string());
    let mut pools: BTreeMap<String, Vec<Summary>> = BTreeMap::new();
    for y in 1982..=1992u16 {
        let q = Query { only_available: true, genre: games(), year_from: Some(y), year_to: Some(y), ..Query::default() };
        pools.insert(format!("year:{y}"), all_pages(lib, &q, 40));
    }
    let q = Query { only_available: true, genre: games(), year_from: Some(1993), year_to: Some(2026), ..Query::default() };
    pools.insert("homebrew".into(), all_pages(lib, &q, 60));
    for (name, machine, genre) in [
        ("128k", MachineFilter::Spectrum128K, games()),
        ("plus3", MachineFilter::Plus3, games()),
        ("pentagon", MachineFilter::Pentagon, games()),
        ("pentagon-demo", MachineFilter::Pentagon, Some("Demoscene".to_string())),
        ("demo128", MachineFilter::Spectrum128K, Some("Demoscene".to_string())),
    ] {
        let q = Query { only_available: true, machine, genre, ..Query::default() };
        pools.insert(name.into(), all_pages(lib, &q, 30));
    }
    pools
        .into_iter()
        .map(|(name, mut hits)| {
            hits.sort_by_key(|h| std::cmp::Reverse(votes(h)));
            let n = match name.as_str() {
                p if p.starts_with("year:") => 45,
                "homebrew" => 70,
                "128k" => 60,
                "plus3" | "pentagon" => 30,
                "pentagon-demo" => 25,
                _ => 15,
            };
            (name, hits.into_iter().take(n).map(|h| h.id).collect())
        })
        .collect()
}

/// The same pools from pool.tsv, written by zxdb_seed.py from the ZXDB dump
/// (whose records it put in the cache) when the API is down.
fn file_pools(path: &Path) -> Option<BTreeMap<String, Vec<String>>> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut pools: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for l in text.lines().skip(1) {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() >= 2 {
            pools.entry(f[1].to_string()).or_default().push(f[0].to_string());
        }
    }
    Some(pools)
}

pub fn select(lib: &Library, root: &Path, from_pool_file: bool) {
    let pools = if from_pool_file {
        let p = root.join("pool.tsv");
        let pools = file_pools(&p).unwrap_or_else(|| panic!("{}: missing", p.display()));
        eprintln!("pools from {} (ZXDB dump records in the cache)", p.display());
        pools
    } else {
        api_pools(lib)
    };
    let mut entries: HashMap<String, Entry> = HashMap::new();
    let ids: Vec<&String> = pools.values().flatten().collect();
    eprintln!("{} candidate rows: fetching records", ids.len());
    for id in ids {
        if entries.contains_key(id) {
            continue;
        }
        match lib.details(id) {
            Ok(e) => {
                entries.insert(id.clone(), e);
            }
            Err(e) => eprintln!("details {id}: {e}"),
        }
    }

    let mut cats: BTreeMap<String, Vec<String>> = BTreeMap::new(); // id -> categories
    let mut order: Vec<String> = Vec::new();
    let add = |id: &str, cat: String, cats: &mut BTreeMap<String, Vec<String>>, order: &mut Vec<String>| {
        let v = cats.entry(id.to_string()).or_insert_with(|| {
            order.push(id.to_string());
            Vec::new()
        });
        if !v.contains(&cat) {
            v.push(cat);
        }
    };
    let playable = |e: &Entry| best_file(e).is_some();
    let rank = |e: &Entry| std::cmp::Reverse((e.votes.unwrap_or(0), (e.score.unwrap_or(0.0) * 100.0) as i64));
    for (pool, ids) in &pools {
        let mut es: Vec<&Entry> = ids.iter().filter_map(|id| entries.get(id)).filter(|e| playable(e)).collect();
        es.sort_by_key(|e| rank(e));
        let (cat, take) = match pool.as_str() {
            p if p.starts_with("year:") => ("top".to_string(), 21),
            "homebrew" => ("homebrew".into(), 45),
            "128k" => ("128k".into(), 30),
            "plus3" => ("plus3".into(), 20),
            "pentagon" | "pentagon-demo" => (pool.clone(), 15),
            "timex" => ("timex".into(), 6),
            "demo128" => ("demo128".into(), 6),
            _ => continue, // coverage pools: below, by the file actually chosen
        };
        for e in es.into_iter().take(take) {
            add(&e.id, cat.clone(), &mut cats, &mut order);
        }
    }
    // Deliberate coverage, judged on the file the library picks.
    let mut per_loader: HashMap<String, usize> = HashMap::new();
    let mut per_kind: HashMap<&str, usize> = HashMap::new();
    let mut all: Vec<&Entry> = entries.values().filter(|e| playable(e)).collect();
    all.sort_by_key(|e| (rank(e), e.id.clone()));
    for e in all {
        let f = best_file(e).unwrap();
        if let Some(enc) = &f.encoding
            && enc != "Unspecified custom loader"
        {
            let n = per_loader.entry(enc.clone()).or_default();
            if *n < 4 {
                *n += 1;
                add(&e.id, format!("loader:{enc}"), &mut cats, &mut order);
            }
        }
        let kind = match f.extension().as_str() {
            "z80" | "sna" | "szx" => Some("snapshot"),
            "dsk" => Some("dsk"),
            "trd" | "scl" => Some("trdos"),
            _ => None,
        };
        if let Some(k) = kind {
            let n = per_kind.entry(k).or_default();
            if *n < 15 {
                *n += 1;
                add(&e.id, k.to_string(), &mut cats, &mut order);
            }
        }
        let text = format!("{} {}", e.remarks.as_deref().unwrap_or(""), f.comments.as_deref().unwrap_or("")).to_ascii_lowercase();
        if text.contains("multiload") || text.contains("multi-load") || text.contains("multi load") {
            let n = per_kind.entry("multiload").or_default();
            if *n < 12 {
                *n += 1;
                add(&e.id, "multiload".into(), &mut cats, &mut order);
            }
        }
        let mt = e.machine_type.as_deref().unwrap_or("");
        if mt.contains("USR0") {
            let n = per_kind.entry("usr0").or_default();
            if *n < 6 {
                *n += 1;
                add(&e.id, "usr0".into(), &mut cats, &mut order);
            }
        }
    }

    let mut out = String::from("id\ttitle\tyear\tmachine\tscore\tvotes\tcategories\tfile\tencoding\n");
    for id in &order {
        let e = &entries[id];
        let f = best_file(e).unwrap();
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            e.id,
            e.title.replace('\t', " "),
            e.year.map(|y| y.to_string()).unwrap_or_default(),
            e.machine_type.as_deref().unwrap_or(""),
            e.score.map(|s| s.to_string()).unwrap_or_default(),
            e.votes.map(|s| s.to_string()).unwrap_or_default(),
            cats[id].join(";"),
            f.file_name(),
            f.encoding.as_deref().unwrap_or("")
        ));
    }
    std::fs::write(root.join("sample.tsv"), out).unwrap();
    let mut by_cat: BTreeMap<String, usize> = BTreeMap::new();
    for v in cats.values() {
        for c in v {
            let k = c.split(':').next().unwrap().to_string();
            *by_cat.entry(k).or_default() += 1;
        }
    }
    eprintln!("sample: {} titles; per category {by_cat:?}; {} requests", order.len(), lib.requests_made());
}

const NOTICE: &str = "Files in this directory (cache/files/...) were downloaded from the ZXDB mirrors
(https://spectrumcomputing.co.uk, https://worldofspectrum.net, https://zxinfo.dk/media)
through Ferrite's zx-library, and only for ZXDB entries whose availability is
\"Available\" (distribution permitted). Records and search results (cache/api/...)
come from the ZXInfo API (https://api.zxinfo.dk/v3), which serves ZXDB
(https://github.com/zxdb/ZXDB, Einar Saukas and contributors).

They are kept here for local compatibility testing of the Ferrite emulator
only: not to be redistributed, committed to a repository, uploaded or published.
The report/ directory holds the sweep's results (CSV, screenshots).
";

pub fn fetch(lib: &Library, root: &Path) {
    std::fs::create_dir_all(root).unwrap();
    std::fs::write(root.join("NOTICE"), NOTICE).unwrap();
    let rows = read_sample(&root.join("sample.tsv"));
    let mut ok = 0;
    for (i, r) in rows.iter().enumerate() {
        let e = match lib.details(&r.id) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("{} {}: details: {e}", r.id, r.title);
                continue;
            }
        };
        let Some(f) = best_file(&e) else {
            eprintln!("{} {}: no file", r.id, r.title);
            continue;
        };
        if !e.is_distributable() {
            eprintln!("{} {}: not distributable, skipped", r.id, r.title);
            continue;
        }
        match lib.download(&e, f) {
            Ok(d) => {
                ok += 1;
                if !d.from_cache {
                    eprintln!("[{}/{}] {} {}: {} ({} bytes)", i + 1, rows.len(), r.id, r.title, d.file_name, d.bytes.len());
                }
            }
            Err(err) => eprintln!("[{}/{}] {} {}: {err}", i + 1, rows.len(), r.id, r.title),
        }
    }
    eprintln!("{ok}/{} downloaded or cached; {} requests", rows.len(), lib.requests_made());
}

/// What ZXDB says about a title (cache first).
pub fn show(lib: &Library, id: &str) {
    let e = match lib.details(id) {
        Ok(e) => e,
        Err(err) => {
            eprintln!("{err}");
            return;
        }
    };
    println!("{} {} ({:?}) {:?} {:?}", e.id, e.title, e.year, e.publishers, e.machine_type);
    println!("availability {:?}, score {:?}/{:?}", e.availability, e.score, e.votes);
    println!("controls {:?}", e.controls);
    println!("hardware {:?}, features {:?}", e.requires_hardware, e.features);
    println!("remarks: {:?}", e.remarks);
    println!("known errors: {:?}", e.known_errors);
    println!("settings: {:?}", recommended(&e));
    println!("best file: {:?}", best_file(&e).map(|f| f.file_name()));
    for f in &e.files {
        println!(
            "  {:?} {} [{}] {:?} enc={:?} origin={:?} rel={:?} comments={:?} cached={}",
            f.kind,
            f.path,
            f.format,
            f.size,
            f.encoding,
            f.origin,
            f.release,
            f.comments,
            lib.is_cached(f)
        );
    }
    for f in &e.additional {
        if matches!(f.kind, FileKind::Instructions | FileKind::Pokes) {
            println!("  extra {:?} {} [{}] cached={}", f.kind, f.path, f.format, lib.is_cached(f));
        }
    }
    if let Some(ins) = instructions(&e)
        && std::env::var("FETCH_INSTRUCTIONS").is_ok()
        && ins.extension() == "txt"
    {
        match lib.download(&e, &ins) {
            Ok(d) => println!("---- instructions ----\n{}", String::from_utf8_lossy(&d.bytes)),
            Err(err) => println!("instructions: {err}"),
        }
    }
}
