//! Kit principle: Kit 1 stays bit-identical (docs/kit2/PLAN.md, section
//! 3). Kit 3's Sprites 2 hooks into Kit 1's core and sprites only under
//! `IFDEF SPR_EXT` and adds EQUs (constants) only, so every Kit 1 program
//! must build to the same bytes as with the Kit as it was before K3.
//! tests/kit1_base holds those files of Kit 1 as they were before K3
//! (core.asm, screen.asm, sprites.asm: the ones K3 changed); each Kit 1
//! program (the demo in asm, C and BASIC, and Glimmerwood) is built with
//! them and with games/kit, by the same compilers, and the images must be
//! the same. Glimmerwood's release tapes are also checked byte for byte
//! (showcase.rs). A later stage that changes another Kit 1 file adds its
//! earlier version to tests/kit1_base.

use std::path::Path;

use ferrite_games::{demo, showcase, Project};

/// FNV-1a, 64 bits, over the image chunks (address and bytes).
fn hash(p: &Project) -> (u64, usize) {
    let m = p.manifest().unwrap();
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
fn kit1_programs_build_to_the_same_bytes() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/kit1_base");
    let projects: [(&str, fn() -> Project); 4] = [
        ("kit demo (asm)", demo::project),
        ("kit demo (C)", demo::project_c),
        ("kit demo (BASIC)", demo::project_bas),
        ("Glimmerwood", showcase::project),
    ];
    for (name, p) in projects {
        let (h0, n0) = hash(&with_base(p(), &base));
        let (h, n) = hash(&p());
        eprintln!("{name}: {n} bytes, {h:016X}");
        assert_eq!((h, n), (h0, n0), "{name}: Kit 1 now builds it to other bytes than before K3");
    }
}
