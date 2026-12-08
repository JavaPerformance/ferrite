//! Where a project's files come from: a directory (with generated files
//! laid over it), or anything else that implements [`ProjectFiles`] (the
//! AI designer's confined workspace).

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;

/// Read access to a project (paths relative to its root, `/`-separated).
pub trait ProjectFiles {
    fn read(&self, path: &str) -> io::Result<Vec<u8>>;
    /// The test files, project-relative (`tests/*.toml`), sorted.
    fn test_files(&self) -> Vec<String>;
    /// Write a project file (PNG snapshots, `update_snapshots`).
    fn write(&self, path: &str, data: &[u8]) -> io::Result<()> {
        let _ = data;
        Err(io::Error::new(io::ErrorKind::Unsupported, format!("{path}: this project is read-only")))
    }
    /// The file names in a project directory (the build looks for the
    /// Game Kit's modules there).
    fn list(&self, dir: &str) -> io::Result<Vec<String>> {
        Err(io::Error::new(io::ErrorKind::Unsupported, format!("{dir}: this project cannot list directories")))
    }
}

/// The directory holding test files.
pub const TESTS_DIR: &str = "tests";

/// Is `path` a test file (`tests/<name>.toml`)?
pub fn is_test_file(path: &str) -> bool {
    path.strip_prefix("tests/").is_some_and(|n| !n.contains('/') && n.to_ascii_lowercase().ends_with(".toml"))
}

/// A project directory. `overlay` files (generated assets, extra tests)
/// are read instead of the disk's.
#[derive(Clone, Debug, Default)]
pub struct DirProject {
    pub dir: PathBuf,
    pub overlay: HashMap<String, Vec<u8>>,
}

impl DirProject {
    pub fn new(dir: impl Into<PathBuf>) -> DirProject {
        DirProject { dir: dir.into(), overlay: HashMap::new() }
    }
}

impl ProjectFiles for DirProject {
    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let p = zx_pack::include::normalise(path);
        if let Some(d) = self.overlay.get(&p) {
            return Ok(d.clone());
        }
        std::fs::read(self.dir.join(&p))
    }

    fn test_files(&self) -> Vec<String> {
        let mut out: Vec<String> = self.overlay.keys().filter(|k| is_test_file(k)).cloned().collect();
        if let Ok(rd) = std::fs::read_dir(self.dir.join(TESTS_DIR)) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let path = format!("{TESTS_DIR}/{name}");
                if e.file_type().is_ok_and(|t| t.is_file()) && is_test_file(&path) && !name.starts_with('.') {
                    out.push(path);
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    fn list(&self, dir: &str) -> io::Result<Vec<String>> {
        let d = zx_pack::include::normalise(dir);
        let mut out = zxc::project::lister(&self.dir)(&d).unwrap_or_default();
        for k in self.overlay.keys() {
            let (parent, name) = k.rsplit_once('/').unwrap_or(("", k.as_str()));
            if parent == d && !out.iter().any(|n| n == name) {
                out.push(name.to_string());
            }
        }
        out.sort();
        Ok(out)
    }

    fn write(&self, path: &str, data: &[u8]) -> io::Result<()> {
        let p = zx_pack::include::normalise(path);
        if p.is_empty() || p.starts_with("..") || path.starts_with('/') {
            return Err(io::Error::other(format!("{path}: outside the project")));
        }
        let full = self.dir.join(&p);
        if let Some(d) = full.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(full, data)
    }
}
