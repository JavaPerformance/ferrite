//! Module sizes of the showcase build.
use ferrite_games::showcase;
fn main() {
    let p = showcase::project();
    let out = p.build(&p.manifest().unwrap()).unwrap_or_else(|e| panic!("{e}")).output;
    let mut v: Vec<(u16, String)> = out.symbols.iter().filter(|(n, _)| n.starts_with("mod_") || n.ends_with("_end") || n.ends_with("_start") || *n == "start").map(|(n, a)| (*a, n.clone())).collect();
    v.sort();
    for w in v.windows(2) {
        println!("{:04X} {:<24} {:>6}", w[0].0, w[0].1, w[1].0 as i32 - w[0].0 as i32);
    }
}
