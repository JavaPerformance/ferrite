//! Explicit, per-user installation for a tarball, AppImage or development binary.
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub fn install() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    // An AppImage mount disappears on exit. Store the persistent outer executable.
    let image_path = std::env::var_os("APPDIR")
        .zip(std::env::var_os("APPIMAGE"))
        .filter(|(dir, image)| Path::new(dir).is_absolute() && exe.starts_with(dir) && Path::new(image).is_absolute())
        .map(|(_, image)| PathBuf::from(image));
    let data =
        directories::BaseDirs::new().ok_or_else(|| io::Error::other("cannot find your application data directory"))?;
    install_in(data.data_dir(), image_path.as_deref().unwrap_or(&exe))
}

fn install_in(data: &Path, executable: &Path) -> io::Result<PathBuf> {
    let exe = executable.to_str().ok_or_else(|| io::Error::other("desktop entry requires a UTF-8 executable path"))?;
    if exe.chars().any(char::is_control) {
        return Err(io::Error::other("desktop entry requires an executable path without control characters"));
    }
    // Exec undergoes desktop-entry string unescaping, then argument unquoting.
    let mut quoted = String::from("\"");
    for c in exe.chars() {
        if matches!(c, '"' | '\\' | '$' | '`') {
            quoted.push('\\');
        }
        if c == '%' {
            quoted.push('%');
        }
        quoted.push(c);
    }
    quoted.push('"');
    // GIO checks the program name before expanding %% field escapes. Keep that
    // first token literal when the executable path itself contains a percent.
    let prefix = if exe.contains('%') { "/usr/bin/env " } else { "" };
    let entry = include_str!("../../../../tools/package/assets/ferrite.desktop")
        .replace("Exec=ferrite %F", &format!("Exec={prefix}{} %F", quoted.replace('\\', "\\\\")));
    for &(size, image) in super::DESKTOP_ICONS {
        write(&data.join(format!("icons/hicolor/{size}x{size}/apps/ferrite.png")), image)?;
    }
    // Icon themes watch this directory's timestamp for changes to cached sizes.
    std::fs::File::open(data.join("icons/hicolor"))?.set_modified(std::time::SystemTime::now())?;
    let path = data.join("applications/ferrite.desktop");
    write(&path, entry.as_bytes())?;
    Ok(path)
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().unwrap();
    std::fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registering_a_moved_executable_updates_one_launcher() {
        let data = tempfile::tempdir().unwrap();
        let path = install_in(data.path(), Path::new("/opt/first/ferrite")).unwrap();
        let moved = Path::new("/opt/Ferrite 100%/ferrite");
        assert_eq!(install_in(data.path(), moved).unwrap(), path);
        let entry = std::fs::read_to_string(path).unwrap();
        assert!(entry.contains("Exec=/usr/bin/env \"/opt/Ferrite 100%%/ferrite\" %F\n"));
        assert!(entry.contains("StartupWMClass=ferrite\n"));
        for &(size, image) in super::super::DESKTOP_ICONS {
            let path = data.path().join(format!("icons/hicolor/{size}x{size}/apps/ferrite.png"));
            assert_eq!(std::fs::read(path).unwrap(), image);
        }
    }
}
