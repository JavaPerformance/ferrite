//! The one build path (zxc::project) builds the Kit demo and Glimmerwood
//! byte-for-byte as zx-pack's own asm build did.

use ferrite_games::{demo, showcase};

#[test]
fn kit_demo_and_glimmerwood_build_identically() {
    for p in [demo::project(), showcase::project()] {
        let read = |f: &str| p.read(f);
        let m = zx_pack::read_manifest(&read).unwrap();
        let old = zx_pack::build_project(&m, &read).unwrap_or_else(|e| panic!("{e}"));
        let new = zxc::project::build_project(&m, &read).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(old.output.files, new.output.files, "{}: tapes", m.name);
        assert_eq!(old.output.entry, new.output.entry);
        assert_eq!(old.output.symbols, new.output.symbols);
    }
}
