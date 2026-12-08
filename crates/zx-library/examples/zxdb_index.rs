//! Development tool: install a local ZXDB catalogue into a cache directory
//! from a `ZXDB_mysql.sql.zip` already on disk (no network), and time it.
//!
//! ```text
//! cargo run --release -p zx-library --example zxdb_index -- ZIP CACHE_DIR [SEARCH...]
//! ```
//! Used to seed isolated caches for UI screenshots and to measure the
//! parse, index and load times.

use std::time::Instant;

use zx_library::{CatalogueProgress, Library, Query};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: zxdb_index ZIP CACHE_DIR [SEARCH...]");
        std::process::exit(2);
    }
    let lib = Library::new(args[1].clone().into());
    lib.set_offline(true);
    let t = Instant::now();
    let info = match lib.install_catalogue(args[0].as_ref(), &CatalogueProgress::new()) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("install failed: {e}");
            std::process::exit(1);
        }
    };
    println!("install (unzip + parse + index + write): {:.2} s", t.elapsed().as_secs_f64());
    println!("{info:?}");
    let lib = Library::new(args[1].clone().into());
    lib.set_offline(true);
    let t = Instant::now();
    let info = lib.catalogue_info().expect("catalogue");
    println!("load: {:.0} ms ({} entries, {} available, index {} bytes)", t.elapsed().as_secs_f64() * 1000.0, info.entries, info.available, info.index_size);
    for q in &args[2..] {
        let t = Instant::now();
        let page = lib.search(&Query::text(q)).expect("search");
        println!("search {q:?}: {} hits in {:.1} ms", page.total, t.elapsed().as_secs_f64() * 1000.0);
        for h in page.hits.iter().take(5) {
            println!("  {} {} ({:?}) {:?} {}", h.id, h.title, h.year, h.publishers, h.availability.as_str());
        }
    }
}
