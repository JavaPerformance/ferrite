//! A workspace: one emulated machine plus one project directory.
//!
//! Every path a tool receives is untrusted model output. [`Workspace::resolve`]
//! accepts only relative paths made of plain components, refuses `..`,
//! absolute paths, backslashes and NUL bytes, and refuses to go through any
//! symbolic link (even one pointing inside the project), so a file tool can
//! never reach outside the project directory. The `.ferrite/` directory at
//! the project root is reserved for the designer's own files (conversation,
//! save states) and is not visible to the file tools.

use std::collections::BTreeMap;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use zx::{Machine, Model};

/// Name of the reserved directory at the project root.
pub const RESERVED_DIR: &str = ".ferrite";

/// The last successful assembly or build, used to resolve labels in
/// addresses and to annotate disassembly.
#[derive(Clone, Debug, Default)]
pub struct BuildInfo {
    /// Sorted by name.
    pub symbols: Vec<(String, u16)>,
    pub entry: Option<u16>,
    /// Project-relative paths of the tape files written by the last build.
    pub outputs: Vec<String>,
    /// Manifest model ("48k" / "128k").
    pub model: Option<String>,
    /// Debug information of the last build (compiled C, BASIC, asm):
    /// source-level debugging.
    pub debug: Option<Arc<zxc_debug::DebugInfo>>,
}

pub struct Workspace {
    pub machine: Machine,
    root: PathBuf,
    /// The Studio window explicitly attached to the current Designer message.
    pub(crate) studio_view: Option<Vec<u8>>,
    /// Symbols and outputs of the last assembly / build.
    pub build: BuildInfo,
    /// Named in-memory save states (`save_state` / `restore_state`).
    pub states: BTreeMap<String, Vec<u8>>,
    /// Execution breakpoints currently set (also in the machine).
    pub breakpoints: Vec<u16>,
    /// Set to stop a long-running tool (checked every frame).
    pub cancel: Arc<AtomicBool>,
    /// The Ferrite Game Kit sources used by `new_project`, if found.
    pub kit_dir: Option<PathBuf>,
    /// What the tools ran, for going back and who-wrote questions (S4).
    pub history: zx_history::History,
}

/// A workspace shared between the designer loop, the MCP server and the
/// desktop app (which may lock it between tool calls to show the screen).
pub type SharedWorkspace = Arc<Mutex<Workspace>>;

impl Workspace {
    /// A workspace on `project_dir` (created if missing) with a powered-on
    /// 48K Spectrum.
    pub fn new(project_dir: impl AsRef<Path>) -> io::Result<Workspace> {
        Workspace::with_model(project_dir, Model::Spectrum48k)
    }

    pub fn with_model(project_dir: impl AsRef<Path>, model: Model) -> io::Result<Workspace> {
        let dir = project_dir.as_ref();
        std::fs::create_dir_all(dir)?;
        let root = dir.canonicalize()?;
        if !root.is_dir() {
            return Err(io::Error::other(format!("{} is not a directory", root.display())));
        }
        Ok(Workspace {
            machine: Machine::new(model),
            root,
            studio_view: None,
            build: BuildInfo::default(),
            states: BTreeMap::new(),
            breakpoints: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            kit_dir: default_kit_dir(),
            history: crate::tools::history::new_history(),
        })
    }

    pub fn into_shared(self) -> SharedWorkspace {
        Arc::new(Mutex::new(self))
    }

    /// Replace the current message's window attachment. Passing `None` clears it.
    pub fn set_studio_view(&mut self, png: Option<Vec<u8>>) {
        self.studio_view = png;
    }

    /// The project directory (canonical).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The designer's reserved directory (`.ferrite/` in the project).
    pub fn reserved_dir(&self) -> PathBuf {
        self.root.join(RESERVED_DIR)
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Resolve a project-relative path (see the module documentation).
    /// The file need not exist.
    pub fn resolve(&self, rel: &str) -> Result<PathBuf, String> {
        let parts = split_relative(rel)?;
        if parts.first().is_some_and(|p| p.eq_ignore_ascii_case(RESERVED_DIR)) {
            return Err(format!("'{rel}': {RESERVED_DIR}/ is reserved for the designer"));
        }
        self.walk(rel, &parts)
    }

    /// Like [`resolve`](Self::resolve) but allows the reserved directory
    /// (for the designer's own files).
    pub fn resolve_internal(&self, rel: &str) -> Result<PathBuf, String> {
        let parts = split_relative(rel)?;
        self.walk(rel, &parts)
    }

    fn walk(&self, rel: &str, parts: &[String]) -> Result<PathBuf, String> {
        let mut cur = self.root.clone();
        let mut exists = true;
        for p in parts {
            cur.push(p);
            if !exists {
                continue;
            }
            match std::fs::symlink_metadata(&cur) {
                Ok(md) if md.file_type().is_symlink() => {
                    return Err(format!("'{rel}': symbolic links are not followed"));
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => exists = false,
                Err(e) => return Err(format!("'{rel}': {e}")),
            }
        }
        if exists {
            // Belt and braces: the canonical path must still be inside.
            let canon = cur.canonicalize().map_err(|e| format!("'{rel}': {e}"))?;
            if !canon.starts_with(&self.root) {
                return Err(format!("'{rel}' is outside the project"));
            }
            // Do the I/O on the path that was checked.
            return Ok(canon);
        }
        Ok(cur)
    }

    /// The project-relative form of an absolute path inside the project.
    pub fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .map(|p| p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
            .unwrap_or_else(|_| path.display().to_string())
    }

    pub fn exists(&self, rel: &str) -> bool {
        self.resolve(rel).map(|p| p.exists()).unwrap_or(false)
    }

    pub fn read(&self, rel: &str) -> Result<Vec<u8>, String> {
        let p = self.resolve(rel)?;
        read_resolved(rel, &p)
    }

    /// Like [`read`](Self::read) but allows the reserved directory.
    pub(crate) fn read_internal(&self, rel: &str) -> Result<Vec<u8>, String> {
        let p = self.resolve_internal(rel)?;
        read_resolved(rel, &p)
    }

    /// Rename a file inside the project (both paths checked like a write;
    /// the reserved directory is allowed).
    pub(crate) fn rename_internal(&self, from: &str, to: &str) -> Result<(), String> {
        let a = self.resolve_internal(from)?;
        let b = self.resolve_internal(to)?;
        std::fs::rename(&a, &b).map_err(|e| format!("'{from}' -> '{to}': {e}"))
    }

    pub fn read_text(&self, rel: &str) -> Result<String, String> {
        String::from_utf8(self.read(rel)?).map_err(|_| format!("'{rel}' is not UTF-8 text"))
    }

    /// Write a file, creating parent directories. Returns true if a file
    /// was replaced.
    pub fn write(&self, rel: &str, data: &[u8]) -> Result<bool, String> {
        let p = self.resolve(rel)?;
        self.write_resolved(rel, &p, data)
    }

    pub(crate) fn write_internal(&self, rel: &str, data: &[u8]) -> Result<bool, String> {
        let p = self.resolve_internal(rel)?;
        self.write_resolved(rel, &p, data)
    }

    fn write_resolved(&self, rel: &str, p: &Path, data: &[u8]) -> Result<bool, String> {
        if p.is_dir() {
            return Err(format!("'{rel}' is a directory"));
        }
        let parent = p.parent().ok_or_else(|| format!("'{rel}': no parent directory"))?;
        std::fs::create_dir_all(parent).map_err(|e| format!("'{rel}': {e}"))?;
        // A directory created concurrently through a link would show here;
        // from now on everything happens inside the checked directory.
        let dir = parent.canonicalize().map_err(|e| format!("'{rel}': {e}"))?;
        if !dir.starts_with(&self.root) {
            return Err(format!("'{rel}' is outside the project"));
        }
        let p = &dir.join(p.file_name().ok_or_else(|| format!("'{rel}': no file name"))?);
        if std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) {
            return Err(format!("'{rel}' is a directory"));
        }
        let existed = std::fs::symlink_metadata(p).is_ok();
        // Write a temporary file and rename it over the target: a rename
        // replaces a symlink planted at the target instead of following it.
        // The temporary file gets a random name and is created exclusively
        // (O_CREAT|O_EXCL never follows a symlink, even a dangling one), so
        // a link planted in the project can't redirect the write.
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (tmp, mut file) = create_temp(&dir, &name).map_err(|e| format!("'{rel}': {e}"))?;
        let written = io::Write::write_all(&mut file, data);
        drop(file);
        if let Err(e) = written {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("'{rel}': {e}"));
        }
        std::fs::rename(&tmp, p).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("'{rel}': {e}")
        })?;
        Ok(existed)
    }

    /// Resolve an address: a number (`32768`, `$8000`, `#8000`, `0x8000`,
    /// `8000h`) or a symbol of the last assembly, optionally `+`/`-` an
    /// offset (`player+2`).
    pub fn address(&self, text: &str) -> Result<u16, String> {
        let t = text.trim();
        if let Some(v) = parse_number(t) {
            return u16::try_from(v).map_err(|_| format!("address {t} is out of range"));
        }
        let (name, offset) = match t.rfind(['+', '-']) {
            Some(i) if i > 0 => {
                let off = parse_number(t[i + 1..].trim()).ok_or_else(|| format!("bad offset in '{t}'"))?;
                (t[..i].trim(), if &t[i..i + 1] == "-" { -off } else { off })
            }
            _ => (t, 0),
        };
        let sym = self.symbol(name).ok_or_else(|| {
            if self.build.symbols.is_empty() {
                format!("'{name}' is not a number, and there are no symbols yet (assemble or build first)")
            } else {
                let close: Vec<&str> = self
                    .build
                    .symbols
                    .iter()
                    .filter(|(n, _)| n.eq_ignore_ascii_case(name) || n.ends_with(&format!(".{name}")))
                    .map(|(n, _)| n.as_str())
                    .take(5)
                    .collect();
                if close.is_empty() {
                    format!("unknown symbol '{name}'")
                } else {
                    format!("unknown symbol '{name}' (did you mean {}?)", close.join(", "))
                }
            }
        })?;
        let v = sym as i64 + offset;
        u16::try_from(v).map_err(|_| format!("address {t} = {v} is out of range"))
    }

    pub fn symbol(&self, name: &str) -> Option<u16> {
        self.build.symbols.binary_search_by(|(n, _)| n.as_str().cmp(name)).ok().map(|i| self.build.symbols[i].1)
    }

    /// The symbol at exactly `addr` (prefers global labels).
    pub fn label_at(&self, addr: u16) -> Option<&str> {
        let mut best: Option<&str> = None;
        for (n, v) in &self.build.symbols {
            if *v == addr && best.is_none_or(|b| b.contains('.') && !n.contains('.')) {
                best = Some(n);
            }
        }
        best
    }
}

/// The largest file the tools read (Spectrum files are tiny; this keeps a
/// stray multi-gigabyte file from exhausting memory).
const MAX_READ: u64 = 64 << 20;

/// Read a resolved path without following a symbolic link at its last
/// component (`walk` has refused links in the components it saw; this
/// closes the gap if one appears between that check and the open).
fn read_resolved(rel: &str, p: &Path) -> Result<Vec<u8>, String> {
    let mut f = open_nofollow(p, std::fs::OpenOptions::new().read(true)).map_err(|e| format!("'{rel}': {e}"))?;
    let md = f.metadata().map_err(|e| format!("'{rel}': {e}"))?;
    if md.is_dir() {
        return Err(format!("'{rel}' is a directory"));
    }
    if !md.is_file() {
        return Err(format!("'{rel}' is not a regular file"));
    }
    if md.len() > MAX_READ {
        return Err(format!("'{rel}' is too large ({} MB; the limit is {} MB)", md.len() >> 20, MAX_READ >> 20));
    }
    let mut data = Vec::with_capacity(md.len() as usize);
    io::Read::read_to_end(&mut f, &mut data).map_err(|e| format!("'{rel}': {e}"))?;
    Ok(data)
}

/// Open with the platform's "don't follow a final symbolic link" flag.
fn open_nofollow(p: &Path, opts: &mut std::fs::OpenOptions) -> io::Result<std::fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_OPEN_REPARSE_POINT: open a link itself, not its target.
        opts.custom_flags(0x0020_0000);
    }
    opts.open(p)
}

/// Create `dir/.NAME.<random>.ferrite-tmp` exclusively.
fn create_temp(dir: &Path, name: &str) -> io::Result<(PathBuf, std::fs::File)> {
    use std::hash::{BuildHasher, Hasher};
    for _ in 0..16 {
        // Every RandomState has fresh keys, so this is a new random value.
        let r = std::collections::hash_map::RandomState::new().build_hasher().finish();
        let tmp = dir.join(format!(".{name}.{r:016x}.ferrite-tmp"));
        match open_nofollow(&tmp, std::fs::OpenOptions::new().write(true).create_new(true)) {
            Ok(f) => return Ok((tmp, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("could not create a temporary file"))
}

/// A number in decimal, `$`/`#`/`0x` hex, `h` suffix hex or `%`/`0b` binary.
pub use zx_unit::parse_number;

/// Labels and numbers for zx-unit's register and memory inputs.
impl zx_unit::Resolve for Workspace {
    fn address(&self, text: &str) -> Result<u16, String> {
        Workspace::address(self, text)
    }
}

/// Split a relative path into plain components, refusing anything that
/// could leave the directory it is relative to.
pub fn split_relative(rel: &str) -> Result<Vec<String>, String> {
    if rel.trim().is_empty() {
        return Err("empty path".into());
    }
    if rel.contains('\0') {
        return Err("path contains a NUL byte".into());
    }
    if rel.contains('\\') {
        return Err(format!("'{rel}': use '/' to separate directories"));
    }
    if rel.starts_with('/') || rel.starts_with('~') || (rel.len() >= 2 && rel.as_bytes()[1] == b':') {
        return Err(format!("'{rel}': paths are relative to the project directory"));
    }
    let mut parts = Vec::new();
    for p in rel.split('/') {
        match p {
            "" | "." => {}
            ".." => return Err(format!("'{rel}': '..' is not allowed (paths stay inside the project)")),
            _ => {
                // Belt and braces against platform-specific prefixes.
                let mut comps = Path::new(p).components();
                match (comps.next(), comps.next()) {
                    (Some(Component::Normal(_)), None) => parts.push(p.to_string()),
                    _ => return Err(format!("'{rel}': bad path component '{p}'")),
                }
            }
        }
    }
    if parts.is_empty() {
        return Err(format!("'{rel}' names the project directory itself"));
    }
    Ok(parts)
}

/// The Game Kit directory: `FERRITE_KIT_DIR`, else `games/kit` of this
/// source tree when it exists.
pub fn default_kit_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("FERRITE_KIT_DIR") {
        let p = PathBuf::from(d);
        return p.is_dir().then_some(p);
    }
    if let Some(exe) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_owned)) {
        for dir in ["games/kit", "../share/ferrite/games/kit", "../Resources/games/kit"] {
            let kit = exe.join(dir);
            if kit.join("core.asm").is_file() {
                return Some(kit);
            }
        }
    }
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/kit");
    p.is_dir().then(|| p.canonicalize().unwrap_or(p))
}

#[cfg(all(test, unix))]
mod link_tests {
    use super::*;

    /// The designer's own save (`.ferrite/conversation.json`) must not
    /// follow a link planted at the old fixed temporary name.
    #[test]
    fn internal_writes_ignore_planted_temp_links() {
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir().join(format!("ferrite-ai-ws-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let proj = base.join("proj");
        let outside = base.join("outside");
        std::fs::create_dir_all(proj.join(".ferrite")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("victim"), "original").unwrap();
        symlink(outside.join("victim"), proj.join(".ferrite/.conversation.json.ferrite-tmp")).unwrap();
        let ws = Workspace::new(&proj).unwrap();
        ws.write_internal(".ferrite/conversation.json", b"{}").unwrap();
        assert_eq!(std::fs::read_to_string(outside.join("victim")).unwrap(), "original");
        assert_eq!(ws.read_internal(".ferrite/conversation.json").unwrap(), b"{}");
        // A link at the final name is refused, for reads and writes.
        symlink(outside.join("victim"), proj.join(".ferrite/linked.json")).unwrap();
        assert!(ws.read_internal(".ferrite/linked.json").is_err());
        assert!(ws.write_internal(".ferrite/linked.json", b"x").is_err());
        assert_eq!(std::fs::read_to_string(outside.join("victim")).unwrap(), "original");
        let _ = std::fs::remove_dir_all(&base);
    }
}
