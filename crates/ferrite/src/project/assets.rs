//! Update an asset registration without replacing the user's manifest comments or settings.
use super::{MANIFEST, Project};
use std::{fs, io::Write, path::Path};

pub fn relative(root: &Path, path: &Path) -> Option<String> {
    let file = path.canonicalize().ok()?;
    let root = root.canonicalize().ok()?;
    Some(file.strip_prefix(root).ok()?.to_str()?.replace('\\', "/"))
}

fn write_file(path: &Path, bytes: &[u8], new: bool) -> Result<(), String> {
    let dir = path.parent().ok_or("missing parent directory")?;
    let run = || -> std::io::Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(bytes)?;
        if let Ok(meta) = fs::metadata(path) {
            tmp.as_file().set_permissions(meta.permissions())?;
        }
        if new {
            tmp.persist_noclobber(path)?;
        } else {
            tmp.persist(path)?;
        }
        Ok(())
    };
    run().map_err(|e| format!("{}: {e}", path.display()))
}

pub fn save_if_current(path: &Path, original: &[u8], bytes: &[u8]) -> Result<(), String> {
    let current = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if current != original {
        return Err("This file changed on disk. Reopen it or save a separate copy.".into());
    }
    if current != bytes {
        write_file(path, bytes, false)?;
    }
    Ok(())
}

pub enum SourceWrite<'a> {
    Existing,
    Create(&'a [u8]),
    Replace { original: &'a [u8], bytes: &'a [u8] },
}

impl Project {
    /// A new asset is created without clobbering a file that is already there.
    /// Updates read the latest manifest and validate it before replacing it.
    pub fn set_asset(&mut self, rel: &str, label: Option<&str>, source: SourceWrite<'_>) -> Result<(), String> {
        let root = self.dir.canonicalize().map_err(|e| e.to_string())?;
        let manifest_path = root.join(MANIFEST);
        let lock_dir = root.join("build");
        fs::create_dir_all(&lock_dir).map_err(|e| e.to_string())?;
        let lock = fs::File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(lock_dir.join(".asset-edit.lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|_| "Another editor is updating project assets. Try again.".to_owned())?;
        let before = fs::read_to_string(&manifest_path).map_err(|e| e.to_string())?;
        let old = zx_pack::Manifest::parse(&before).map_err(|e| e.to_string())?;
        let existing = old.assets.iter().find(|(_, p)| p == rel).map(|(key, _)| key.as_str());
        if label == existing && matches!(source, SourceWrite::Existing) {
            self.manifest = old;
            return Ok(());
        }
        if !matches!(source, SourceWrite::Existing) && label.is_none() {
            return Err("Choose a game label for the new file".into());
        }
        let text = zx_pack::edit_asset(&before, existing, label, rel)?;
        let updated = zx_pack::Manifest::parse(&text).map_err(|e| e.to_string())?;
        let path = root.join(rel);
        if let Some(name) = label {
            if !matches!(source, SourceWrite::Create(_)) && relative(&root, &path).as_deref() != Some(rel) {
                return Err(format!("Choose an existing asset inside the project: {rel}"));
            }
            let data;
            let bytes = match source {
                SourceWrite::Create(b) | SourceWrite::Replace { bytes: b, .. } => b,
                SourceWrite::Existing => {
                    data = fs::read(&path).map_err(|e| e.to_string())?;
                    &data
                }
            };
            zxc::project::assets::compile(name, rel, bytes)?;
        }
        if let SourceWrite::Replace { original, bytes } = source {
            save_if_current(&path, original, bytes)?;
        } else if let SourceWrite::Create(bytes) = source {
            let dir = path.parent().ok_or("missing asset folder")?;
            let ancestor = dir.ancestors().find(|p| p.exists()).ok_or("missing asset folder")?;
            if !ancestor.canonicalize().map_err(|e| e.to_string())?.starts_with(&root) {
                return Err("Choose an asset folder inside this project".into());
            }
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            write_file(&path, bytes, true)?;
        }
        // Save the source first so a new manifest entry always has a file to
        // build. An external editor can ignore our lock, so recheck the manifest
        // before replacing it. A conflict leaves the source available to relink.
        if fs::read_to_string(&manifest_path).map_err(|e| e.to_string())? != before {
            return Err("The manifest changed during this edit. Reopen the asset settings.".into());
        }
        write_file(&manifest_path, text.as_bytes(), false)?;
        self.manifest = updated;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_import_rename_and_unlink_preserve_files_and_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(MANIFEST);
        let before = "name = \"desk\"\r\nsource = \"main.asm\"\r\n[compile]\r\norg = $8000 # custom address\r\n[assets] # game data\r\n  old  = \"first.bin\" # keep this\r\n[controls]\r\nfire = \"Space\"\r\n";
        fs::write(&file, before).unwrap();
        fs::write(dir.path().join("first.bin"), [0]).unwrap();
        let mut project = Project::open(dir.path()).unwrap();
        project.set_asset("first.bin", Some("first"), SourceWrite::Existing).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), before.replace("  old ", "  first "));
        project.set_asset("gfx/second.bin", Some("second"), SourceWrite::Create(&[2, 3])).unwrap();
        let inserted = fs::read_to_string(&file).unwrap();
        assert!(inserted.contains("second = \"gfx/second.bin\"\r\n[controls]"));
        assert!(project.set_asset("gfx/second.bin", Some("second"), SourceWrite::Create(&[9])).is_err());
        assert!(project.set_asset("bad.bin", Some("FIRST"), SourceWrite::Create(&[9])).is_err());
        assert!(project.set_asset("../escaping.bin", Some("bad"), SourceWrite::Create(&[9])).is_err());
        assert!(!dir.path().join("bad.bin").exists());
        assert_eq!(fs::read_to_string(&file).unwrap(), inserted);
        let asset = dir.path().join("gfx/second.bin");
        assert_eq!(fs::read(&asset).unwrap(), [2, 3]);
        fs::write(&asset, [4]).unwrap();
        assert!(
            project
                .set_asset("gfx/second.bin", Some("second"), SourceWrite::Replace { original: &[2, 3], bytes: &[5] })
                .is_err()
        );
        assert_eq!(fs::read(&asset).unwrap(), [4]);
        project
            .set_asset("gfx/second.bin", Some("second"), SourceWrite::Replace { original: &[4], bytes: &[5] })
            .unwrap();
        project.set_asset("gfx/second.bin", None, SourceWrite::Existing).unwrap();
        assert_eq!(fs::read(&asset).unwrap(), [5]);
        assert_eq!(fs::read_to_string(&file).unwrap(), before.replace("  old ", "  first "));
    }
}
