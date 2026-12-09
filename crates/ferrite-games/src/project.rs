//! Building a game project: generated assets served as virtual files
//! (paths under `gen/` come from the asset generator instead of the disk)
//! and the build from the project's `ferrite-game.toml` through the
//! compilers' driver (`zxc::project`, the build path of the studio, the AI
//! tools and zx-unit): `include "file"` lines expanded, C sources
//! compiled, the program packaged by zx-pack.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use zx_pack::include::normalise;
use zx_pack::Manifest;
use zxc::project::ProjectBuild;

/// A project directory plus virtual (generated) files.
pub struct Project {
    pub dir: PathBuf,
    pub generated: HashMap<String, Vec<u8>>,
}

impl Project {
    pub fn new(dir: impl Into<PathBuf>) -> Project {
        Project { dir: dir.into(), generated: HashMap::new() }
    }

    /// Read a project file: generated (`gen/...`) or from the disk.
    pub fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let p = normalise(path);
        if let Some(d) = self.generated.get(&p) {
            return Ok(d.clone());
        }
        std::fs::read(self.dir.join(&p))
    }

    pub fn manifest(&self) -> Result<Manifest, String> {
        let text = std::fs::read_to_string(self.dir.join("ferrite-game.toml")).map_err(|e| format!("ferrite-game.toml: {e}"))?;
        Manifest::parse(&text).map_err(|e| e.to_string())
    }

    /// Build the project (`zxc::project`): the tapes, symbols and report
    /// in `output`, the program and its debug info in `build`. Errors are
    /// reported against the original files.
    pub fn build(&self, manifest: &Manifest) -> Result<ProjectBuild, String> {
        zxc::project::build_project_with(manifest, &|p| self.read(p), &|d| self.list(d)).map_err(|e| e.to_string())
    }

    /// The files in a directory of the project (disk and generated).
    pub fn list(&self, dir: &str) -> io::Result<Vec<String>> {
        let d = normalise(dir);
        let mut out = zxc::project::lister(&self.dir)(&d).unwrap_or_default();
        for k in self.generated.keys() {
            if let Some((parent, name)) = k.rsplit_once('/').or(Some(("", k.as_str())))
                && parent == d
                && !out.iter().any(|n| n == name)
            {
                out.push(name.to_string());
            }
        }
        out.sort();
        Ok(out)
    }
}

/// The installed game resources, or the development checkout.
pub fn games_dir() -> PathBuf {
    if let Some(exe) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_owned)) {
        for dir in ["games", "../share/ferrite/games", "../Resources/games"] {
            let games = exe.join(dir);
            if games.join("kit/core.asm").is_file() {
                return games;
            }
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games")
}

/// The nearest symbol at or below `addr` ("name+offset"), for debugging.
pub fn symbolize(symbols: &[(String, u16)], addr: u16) -> String {
    let best = symbols.iter().filter(|(n, a)| *a <= addr && !n.contains("_END") && n.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '.')).max_by_key(|(_, a)| *a);
    match best {
        Some((n, a)) if addr - a < 0x400 => format!("{n}+{}", addr - a),
        _ => format!("{addr:04X}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Generated files are read like project files; a C project builds
    /// (its asm source includes a generated file) and its errors point at
    /// the C file.
    #[test]
    fn c_project_with_virtual_files() {
        let mut p = Project::new("/nonexistent");
        p.generated.insert("main.c".into(), b"int fx(void);\n\nint main(void)\n{\n    return fx() + 1;\n}\n".to_vec());
        p.generated.insert("fx.asm".into(), b"_fx:\n include \"gen/a.asm\"\n ret\n".to_vec());
        p.generated.insert("gen/a.asm".into(), b" ld hl,41\n".to_vec());
        let m = Manifest::parse("name = \"cgame\"\nsource = \"main.c\"\nsources = [\"fx.asm\"]\nformats = [\"tap\"]\n").unwrap();
        let b = p.build(&m).unwrap_or_else(|e| panic!("{e}"));
        assert!(b.output.file("cgame.tap").is_some());
        assert_eq!(b.files, ["main.c", "fx.asm", "gen/a.asm"]);
        assert_eq!(b.output.entry, b.build.symbol("__zxc_start"));
        assert!(b.build.symbol("_main").is_some() && b.build.debug.function("main").is_some());
        p.generated.insert("main.c".into(), b"int main(void)\n{\n    return 1 +;\n}\n".to_vec());
        let e = p.build(&m).unwrap_err();
        assert!(e.contains("main.c:3:"), "{e}");
    }
}
