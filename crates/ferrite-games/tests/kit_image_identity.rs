//! The fixed-sprite demos and Glimmerwood must produce the same machine
//! images when optional Kit features are added. Build each game twice with
//! the same compiler, substituting the frozen assembly files in kit_baseline
//! on the second build. Only the live Kit is distributed to projects.

#[path = "support/classic_renderer.rs"]
mod classic_renderer;

use std::path::Path;

use ferrite_games::{demo, showcase, Project};

/// FNV-1a, 64 bits, over the image chunks (address and bytes).
fn hash(p: Project) -> (u64, usize) {
    let (p, m) = classic_renderer::project(p);
    let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
    let mut h: u64 = 0xcbf29ce484222325;
    let mut n = 0;
    for (at, bytes) in b.build.image() {
        for v in at.to_le_bytes().iter().chain(bytes.iter()) {
            h ^= *v as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        n += bytes.len();
    }
    (h, n)
}

/// The Kit files in `base` instead of games/kit's (both the paths the
/// demos and Glimmerwood use).
fn with_base(mut p: Project, base: &Path) -> Project {
    for e in std::fs::read_dir(base).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_some_and(|x| x == "asm") {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            let bytes = std::fs::read(&path).unwrap();
            p.generated.insert(format!("../{name}"), bytes.clone());
            p.generated.insert(format!("../kit/{name}"), bytes);
        }
    }
    p
}

#[test]
fn base_kit_programs_build_to_the_same_bytes() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/kit_baseline");
    let projects: [(&str, fn() -> Project); 4] = [
        ("kit demo (asm)", demo::project),
        ("kit demo (C)", demo::project_c),
        ("kit demo (BASIC)", demo::project_bas),
        ("Glimmerwood", showcase::project),
    ];
    for (name, p) in projects {
        let (h0, n0) = hash(with_base(p(), &base));
        let (h, n) = hash(p());
        eprintln!("{name}: {n} bytes, {h:016X}");
        assert_eq!((h, n), (h0, n0), "{name}: the base Kit now builds it to other bytes than before K3");
    }
}
