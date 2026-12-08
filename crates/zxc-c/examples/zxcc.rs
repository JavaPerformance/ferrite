//! Debug tool: `zxcc FILE.c [--ir] [--opt]` compiles with zxc-c, prints
//! the IR if asked and main's result from the IR interpreter;
//! `zxcc --gen SEED` prints a fuzz program.

use zxc_ir::{interp, passes, print};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--gen") {
        let seed = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        print!("{}", zxc_c::fuzz::generate(seed));
        return;
    }
    let Some(path) = args.iter().find(|a| !a.starts_with("--")) else {
        eprintln!("usage: zxcc FILE.c [--ir] [--opt] | --gen SEED");
        std::process::exit(2);
    };
    let text = std::fs::read_to_string(path).expect("read");
    let dir = std::path::Path::new(path).parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let include = move |p: &str, _sys: bool| std::fs::read_to_string(dir.join(p)).ok();
    let out = match zxc_c::compile(&[zxc_c::Source { path, text: &text }], &include, &zxc_c::Options::default()) {
        Ok(o) => o,
        Err(es) => {
            for e in es {
                eprintln!("{e}");
            }
            std::process::exit(1);
        }
    };
    for w in &out.warnings {
        eprintln!("{w}");
    }
    let mut m = out.module;
    if args.iter().any(|a| a == "--opt") {
        passes::run(&mut m, &passes::Options::default());
    }
    if args.iter().any(|a| a == "--ir") {
        print!("{}", print::module(&m));
    }
    match interp::run(&m, "main", &[]) {
        Ok((r, it)) => println!("{} ({} steps)", r.unwrap_or(0) as u16, it.steps),
        Err(e) => println!("error: {e}"),
    }
}
