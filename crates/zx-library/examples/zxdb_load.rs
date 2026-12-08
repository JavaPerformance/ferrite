//! Development tool: open the catalogue in a cache directory and search it.
//! `cargo run -p zx-library --example zxdb_load -- CACHE_DIR [SEARCH]`

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let lib = zx_library::Library::new(args[0].clone().into());
    lib.set_offline(true);
    let t = std::time::Instant::now();
    println!("info: {:?} ({:.0} ms)", lib.catalogue_info(), t.elapsed().as_secs_f64() * 1000.0);
    println!("error: {:?}", lib.catalogue_error());
    if let Some(q) = args.get(1) {
        let page = lib.search(&zx_library::Query::text(q));
        println!("{:?}", page.as_ref().map(|p| p.total));
        // The first hits, with their cover scans' mirror paths.
        for h in page.iter().flat_map(|p| p.hits.iter().take(8)) {
            let covers: Vec<&str> = h.covers.iter().map(|c| c.path.as_str()).collect();
            println!("{} {} {:?} {:?} covers {covers:?}", h.id, h.title, h.year, h.publishers);
        }
    }
}
