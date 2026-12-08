//! `include "file"` expansion and a whole-project build.
//!
//! z80-asm has no source INCLUDE: a project's sources are expanded first
//! (a line `include "file"`, relative to the including file, is replaced
//! by that file, recursively), with a map from every expanded line back to
//! its file and line so assembler errors point at the original sources.
//! [`build_project`] does that and then runs [`build`](crate::build) on the
//! result.
//!
//! Paths are joined and normalised (`a/b/../c` -> `a/c`); a path that
//! climbs out of the project keeps its leading `..` and the reader decides
//! whether to allow it (the Game Kit's own demo includes `../kit/...`;
//! Ferrite's AI tools refuse it).

use std::io;

use crate::{BuildError, BuildOutput, Manifest};

/// A source with its includes expanded.
#[derive(Clone, Debug, Default)]
pub struct Expanded {
    pub text: String,
    /// (file, 1-based line) of each expanded line.
    pub origins: Vec<(String, usize)>,
    /// Every file read, in the order first read.
    pub files: Vec<String>,
}

impl Expanded {
    /// File and line of a 1-based expanded line.
    pub fn origin(&self, line: usize) -> Option<(&str, usize)> {
        self.origins.get(line.wrapping_sub(1)).map(|(f, l)| (f.as_str(), *l))
    }
}

/// The file named by an include line (`include "x"`, `INCLUDE 'x'`,
/// `.include "x"`), if it is one.
pub fn include_target(line: &str) -> Option<&str> {
    let t = line.trim_start();
    let t = t.strip_prefix('.').unwrap_or(t);
    if t.len() < 8 || !t.is_char_boundary(7) || !t[..7].eq_ignore_ascii_case("include") {
        return None;
    }
    if !t[7..].starts_with([' ', '\t']) {
        return None;
    }
    let rest = t[8..].trim_start();
    let q = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let end = rest[1..].find(q)?;
    Some(&rest[1..1 + end])
}

/// `a/./b/../c` -> `a/c`; a leading `..` that cannot be resolved stays.
pub fn normalise(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for p in path.split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => {
                parts.pop();
            }
            _ => parts.push(p),
        }
    }
    parts.join("/")
}

fn parent(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

/// Expand the includes of `file` (project-relative), reading files with
/// `read`. Errors name the file and line of the include.
pub fn expand_includes(file: &str, read: &dyn Fn(&str) -> io::Result<Vec<u8>>) -> Result<Expanded, String> {
    let mut out = Expanded::default();
    expand_into(&normalise(file), read, &mut out, &mut Vec::new())?;
    Ok(out)
}

fn expand_into(
    file: &str,
    read: &dyn Fn(&str) -> io::Result<Vec<u8>>,
    out: &mut Expanded,
    stack: &mut Vec<String>,
) -> Result<(), String> {
    if stack.iter().any(|f| f == file) {
        return Err(format!("{file}: recursive include ({} -> {file})", stack.join(" -> ")));
    }
    if stack.len() > 16 {
        return Err(format!("{file}: includes nested too deeply"));
    }
    let bytes = read(file).map_err(|e| format!("{file}: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{file}: not UTF-8 text"))?;
    if !out.files.iter().any(|f| f == file) {
        out.files.push(file.to_string());
    }
    stack.push(file.to_string());
    for (i, line) in text.lines().enumerate() {
        if let Some(target) = include_target(line) {
            let base = parent(file);
            let path = normalise(&if base.is_empty() { target.to_string() } else { format!("{base}/{target}") });
            // The include line stays as a comment, so listings show it.
            out.text.push_str(";; ");
            out.text.push_str(line.trim());
            out.text.push('\n');
            out.origins.push((file.to_string(), i + 1));
            expand_into(&path, read, out, stack).map_err(|e| format!("{e}\n  (included from {file}:{})", i + 1))?;
        } else {
            out.text.push_str(line);
            out.text.push('\n');
            out.origins.push((file.to_string(), i + 1));
        }
    }
    stack.pop();
    Ok(())
}

/// An error at a place in a project file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceError {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub message: String,
}

/// Why a project did not build: a summary and, for assembler and manifest
/// errors, where they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectFailure {
    pub message: String,
    pub errors: Vec<SourceError>,
}

impl std::fmt::Display for ProjectFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)?;
        for e in self.errors.iter().take(30) {
            write!(f, "\n  {}:{}:{}: {}", e.file, e.line, e.column, e.message)?;
        }
        if self.errors.len() > 30 {
            write!(f, "\n  [... {} more]", self.errors.len() - 30)?;
        }
        Ok(())
    }
}

/// A built project: the build output and the expanded source.
#[derive(Clone, Debug)]
pub struct ProjectBuild {
    pub output: BuildOutput,
    pub expanded: Expanded,
}

/// The manifest file of a project.
pub const MANIFEST: &str = "ferrite-game.toml";

/// Read and parse a project's `ferrite-game.toml` through `read`.
pub fn read_manifest(read: &dyn Fn(&str) -> io::Result<Vec<u8>>) -> Result<Manifest, ProjectFailure> {
    let bytes = read(MANIFEST).map_err(|e| ProjectFailure { message: format!("{MANIFEST}: {e}"), errors: Vec::new() })?;
    let text = String::from_utf8(bytes)
        .map_err(|_| ProjectFailure { message: format!("{MANIFEST}: not UTF-8 text"), errors: Vec::new() })?;
    Manifest::parse(&text).map_err(|e| manifest_failure(&e).unwrap_or_else(|| plain(e.to_string())))
}

fn plain(message: String) -> ProjectFailure {
    ProjectFailure { message, errors: Vec::new() }
}

fn manifest_failure(e: &BuildError) -> Option<ProjectFailure> {
    match e {
        BuildError::Manifest { line, message } => Some(ProjectFailure {
            message: format!("{MANIFEST} line {line}: {message}"),
            errors: vec![SourceError { file: MANIFEST.into(), line: *line, column: 1, message: message.clone() }],
        }),
        _ => None,
    }
}

/// Expand the manifest's source and build it; `read` reads project files
/// (relative paths). Assembler errors point at the original files.
pub fn build_project(
    manifest: &Manifest,
    read: &dyn Fn(&str) -> io::Result<Vec<u8>>,
) -> Result<ProjectBuild, ProjectFailure> {
    let expanded = expand_includes(&manifest.source, read).map_err(plain)?;
    let src = normalise(&manifest.source);
    let text = expanded.text.clone();
    let reader = |p: &str| -> io::Result<Vec<u8>> {
        if normalise(p) == src { Ok(text.as_bytes().to_vec()) } else { read(p) }
    };
    match crate::build(manifest, &reader) {
        Ok(output) => Ok(ProjectBuild { output, expanded }),
        Err(BuildError::Asm { errors, .. }) => {
            let errors: Vec<SourceError> = errors
                .iter()
                .map(|e| {
                    let (file, line) = expanded.origin(e.line).map_or(("?".to_string(), e.line), |(f, l)| (f.to_string(), l));
                    SourceError { file, line, column: e.column, message: e.message.clone() }
                })
                .collect();
            Err(ProjectFailure {
                message: format!("{} assembler error{}", errors.len(), if errors.len() == 1 { "" } else { "s" }),
                errors,
            })
        }
        Err(e) => Err(manifest_failure(&e).unwrap_or_else(|| plain(e.to_string()))),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn files(list: &[(&str, &str)]) -> impl Fn(&str) -> io::Result<Vec<u8>> {
        let map: HashMap<String, Vec<u8>> = list.iter().map(|(k, v)| (k.to_string(), v.as_bytes().to_vec())).collect();
        move |p: &str| map.get(p).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "not found"))
    }

    #[test]
    fn include_lines_and_paths() {
        assert_eq!(include_target("  include \"../kit/a.asm\" ; x"), Some("../kit/a.asm"));
        assert_eq!(include_target("\tINCLUDE 'b.asm'"), Some("b.asm"));
        assert_eq!(include_target(".include \"c.asm\""), Some("c.asm"));
        assert_eq!(include_target(" ld a,1"), None);
        assert_eq!(include_target("includes \"x\""), None);
        assert_eq!(normalise("showcase/../kit/./x.asm"), "kit/x.asm");
        assert_eq!(normalise("../kit/x.asm"), "../kit/x.asm");
    }

    #[test]
    fn expands_and_maps_errors() {
        let read = files(&[
            (MANIFEST, "name = \"inc\"\nsource = \"main.asm\"\nformats = [\"tap\"]\n"),
            ("main.asm", "  org $8000\n  include \"lib/a.asm\"\n  ret\n"),
            ("lib/a.asm", "  nop\n  include \"../lib/b.asm\"\n"),
            ("lib/b.asm", "  ld a,1\n  bogus x\n"),
        ]);
        let m = read_manifest(&read).unwrap();
        let f = build_project(&m, &read).unwrap_err();
        assert_eq!((f.errors[0].file.as_str(), f.errors[0].line), ("lib/b.asm", 2), "{f}");
        let ex = expand_includes("main.asm", &read).unwrap();
        assert_eq!(ex.files, ["main.asm", "lib/a.asm", "lib/b.asm"]);
        assert_eq!(ex.origin(5), Some(("lib/b.asm", 1)));
        let read = files(&[("a.asm", "include \"a.asm\"\n")]);
        assert!(expand_includes("a.asm", &read).unwrap_err().contains("recursive include"));
    }
}
