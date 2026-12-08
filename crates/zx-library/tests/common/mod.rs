//! Shared test helpers: fixtures, temporary cache directories.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use zx_library::{Entry, Library};

pub fn fixture(name: &str) -> String {
    let p = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

/// Fixture file of a recorded `/v3/games/<id>?mode=full` response.
pub fn game_fixture(id: &str) -> (String, String) {
    let dir = format!("{}/tests/fixtures", env!("CARGO_MANIFEST_DIR"));
    for e in std::fs::read_dir(&dir).unwrap() {
        let name = e.unwrap().file_name().into_string().unwrap();
        if name.starts_with(&format!("game_{id}_")) {
            return (name.clone(), fixture(&name));
        }
    }
    panic!("no fixture for {id}");
}

pub fn entry(id: &str) -> Entry {
    Entry::from_json(&game_fixture(id).1).unwrap()
}

/// An empty directory for one test.
pub fn temp_dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("zx-library-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Nothing listens there: any network access fails at once.
pub const NO_API: &str = "http://127.0.0.1:9/v3";

/// A library that never touches the network (API or mirrors).
pub fn offline_lib(dir: &Path) -> Library {
    let lib = Library::with_api_base(dir.to_path_buf(), NO_API);
    lib.set_offline(true);
    lib
}

/// Put a recorded record where `Library::details` caches it.
pub fn seed_record(cache: &Path, id: &str) {
    let p = cache.join("api").join("games").join(format!("{id}.json"));
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, game_fixture(id).1).unwrap();
}

/// Put bytes where a mirror file is cached.
pub fn seed_file(cache: &Path, mirror_path: &str, bytes: &[u8]) -> PathBuf {
    let mut p = cache.join("files");
    for seg in mirror_path.split('/').filter(|s| !s.is_empty()) {
        p.push(seg);
    }
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, bytes).unwrap();
    p
}
