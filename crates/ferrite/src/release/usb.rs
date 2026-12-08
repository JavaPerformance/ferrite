//! "Copy to The Spectrum's USB stick" (U2): the release's tape files onto
//! the USB stick that Retro Games' The Spectrum (2024) loads games from.
//!
//! * **The drives:** removable drives mounted now, found without touching
//!   them: `/proc/mounts`, `/sys/block/*/removable` (or a USB device path)
//!   and udev's records (`/run/udev/data`) for the label and the FAT
//!   version; the free space from `df` (statfs). Linux only for now.
//! * **The checks:** the filesystem is FAT32 (exFAT, NTFS and FAT16 are
//!   refused: The Spectrum's documentation that we have says USB sticks,
//!   TAP and TZX, nothing more, so we keep to the safe choice), the files
//!   fit in the free space, and the names are upper-case 8.3
//!   (`GLIMMERW.TAP`) at the stick's top level.
//! * **Nothing is written** before the user confirms a dialog naming the
//!   drive (label, size, mount point) and every file (the CLI: `--yes`).
//!   [`write`] refuses without that confirmation, writes each file under a
//!   temporary name, flushes it to the stick, renames it and reads it back.
//!
//! `FERRITE_USB_STANDIN=DIR` adds a folder that stands in for a stick (the
//! tests and the screenshots); it is never a folder under /media, /mnt or
//! /run/media.

use std::path::{Path, PathBuf};

/// A mounted drive.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub mount: PathBuf,
    /// "/dev/sdb1" (or "stand-in").
    pub dev: String,
    /// The volume label ("SPECTRUM"; empty: none).
    pub label: String,
    /// The drive's model ("UDisk"), when known.
    pub model: String,
    /// The kernel's filesystem type: "vfat", "exfat", ...
    pub fs: String,
    /// udev's FAT version ("FAT32", "FAT16"), when known.
    pub fat: Option<String>,
    /// Bytes of the filesystem and free on it.
    pub size: u64,
    pub free: u64,
    /// A folder standing in for a stick (tests).
    pub standin: bool,
}

impl Device {
    /// "SPECTRUM (3.7 GB, FAT32, 3.1 GB free) at /run/media/root/SPECTRUM".
    pub fn describe(&self) -> String {
        let label = if self.label.is_empty() { "A drive with no label".to_string() } else { self.label.clone() };
        let fs = self.fat.clone().unwrap_or_else(|| self.fs.clone());
        format!(
            "{label} ({}, {fs}, {} free) at {}{}",
            big_size(self.size),
            big_size(self.free),
            self.mount.display(),
            if self.standin { " (a folder standing in for a stick)" } else { "" }
        )
    }

    /// Why games cannot go on it (None: they can).
    pub fn problem(&self) -> Option<String> {
        if self.fs != "vfat" && self.fs != "msdos" {
            return Some(format!(
                "it is {}, not FAT32: The Spectrum reads FAT32 sticks (format it as FAT32 to use it)",
                if self.fs == "exfat" { "exFAT".to_string() } else { self.fs.clone() }
            ));
        }
        match self.fat.as_deref() {
            Some("FAT32") => None,
            Some(other) => Some(format!("it is {other}, not FAT32: format it as FAT32 to use it with The Spectrum")),
            None => Some("its FAT version is not known (no udev record): Ferrite only writes to sticks it knows are FAT32".into()),
        }
    }
}

/// A drive's size: "3.7 GB", "512 MB".
pub fn big_size(bytes: u64) -> String {
    if bytes >= 1 << 30 { format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64) } else { crate::ui::fmt::size(bytes) }
}

/// What the system says about one mounted block device.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub removable: bool,
    pub usb: bool,
    pub label: String,
    pub model: String,
    pub fat: Option<String>,
}

/// The removable drives mounted now (and the stand-in folder, if any).
pub fn devices() -> Vec<Device> {
    let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    let mut v = scan(&mounts, &block_info, &space);
    if let Some(d) = standin() {
        v.push(d);
    }
    v
}

/// The drives of `/proc/mounts` text whose block device is removable or on
/// USB (`block` tells), with their sizes (`space`).
pub fn scan(mounts: &str, block: &dyn Fn(&str) -> Option<Block>, space: &dyn Fn(&Path) -> Option<(u64, u64)>) -> Vec<Device> {
    let mut out: Vec<Device> = Vec::new();
    for line in mounts.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 3 || !f[0].starts_with("/dev/") {
            continue;
        }
        let (dev, mount, fs) = (f[0], unescape(f[1]), f[2]);
        let Some(b) = block(dev.trim_start_matches("/dev/")) else { continue };
        if !(b.removable || b.usb) || out.iter().any(|d| d.dev == dev) {
            continue;
        }
        let mount = PathBuf::from(mount);
        let (size, free) = space(&mount).unwrap_or((0, 0));
        out.push(Device {
            mount,
            dev: dev.to_string(),
            label: b.label,
            model: b.model,
            fs: fs.to_string(),
            fat: b.fat,
            size,
            free,
            standin: false,
        });
    }
    out
}

/// `/proc/mounts` escapes spaces and the like as `\040`.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 4 <= b.len() && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
            out.push(u8::from_str_radix(&s[i + 1..i + 4], 8).unwrap_or(b'?'));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `/sys` and udev on a partition ("sdb1"): its disk's removable flag, a
/// USB path, and udev's label, model and FAT version. Reads only.
fn block_info(name: &str) -> Option<Block> {
    let sys = std::fs::canonicalize(format!("/sys/class/block/{name}")).ok()?;
    // A partition's disk is its parent folder.
    let disk = if sys.join("partition").exists() { sys.parent()?.to_path_buf() } else { sys.clone() };
    let removable = std::fs::read_to_string(disk.join("removable")).is_ok_and(|s| s.trim() == "1");
    let usb = sys.components().any(|c| c.as_os_str().to_string_lossy().starts_with("usb"));
    let mut b = Block { removable, usb, ..Default::default() };
    if let Ok(dev) = std::fs::read_to_string(sys.join("dev"))
        && let Ok(udev) = std::fs::read_to_string(format!("/run/udev/data/b{}", dev.trim()))
    {
        for l in udev.lines() {
            if let Some(v) = l.strip_prefix("E:ID_FS_LABEL=") {
                b.label = v.to_string();
            } else if let Some(v) = l.strip_prefix("E:ID_MODEL=") {
                b.model = v.replace('_', " ");
            } else if let Some(v) = l.strip_prefix("E:ID_FS_VERSION=") {
                b.fat = Some(v.to_string());
            }
        }
    }
    Some(b)
}

/// The filesystem's size and free bytes at `mount` (`df`: statfs, which
/// reads nothing from the drive).
fn space(mount: &Path) -> Option<(u64, u64)> {
    let out = std::process::Command::new("df").arg("-B1").arg("--output=size,avail").arg(mount).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut nums = text.lines().nth(1)?.split_whitespace().map(|n| n.parse::<u64>());
    Some((nums.next()?.ok()?, nums.next()?.ok()?))
}

/// Folders a stand-in may never be (real drives are mounted there).
const MEDIA: [&str; 3] = ["/media", "/mnt", "/run/media"];

fn standin() -> Option<Device> {
    let dir = PathBuf::from(std::env::var_os("FERRITE_USB_STANDIN")?);
    let dir = std::fs::canonicalize(dir).ok().filter(|d| d.is_dir())?;
    if MEDIA.iter().any(|m| dir.starts_with(m)) {
        return None;
    }
    let (size, free) = space(&dir).unwrap_or((0, 0));
    Some(standin_device(&dir, size, free))
}

/// A folder standing in for a FAT32 stick.
pub fn standin_device(dir: &Path, size: u64, free: u64) -> Device {
    Device {
        mount: dir.to_path_buf(),
        dev: "stand-in".into(),
        label: "STANDIN".into(),
        model: String::new(),
        fs: "vfat".into(),
        fat: Some("FAT32".into()),
        size,
        free,
        standin: true,
    }
}

/// A file to write.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedFile {
    pub name: String,
    pub data: Vec<u8>,
    /// The size of the file of that name already on the stick.
    pub replaces: Option<u64>,
}

/// What a copy will do: the drive and every file. Shown to the user.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub device: Device,
    pub files: Vec<PlannedFile>,
}

/// The release's files for the stick: the `.tap` and the `.tzx` under
/// upper-case 8.3 names (`glimmerwood.tzx` -> `GLIMMERW.TZX`).
pub fn stick_files(dir: &Path, files: &[super::File]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    for f in files.iter().filter(|f| f.name.ends_with(".tap") || f.name.ends_with(".tzx")) {
        let (stem, ext) = f.name.rsplit_once('.').unwrap_or((&f.name, ""));
        let data = std::fs::read(dir.join(&f.name)).map_err(|e| format!("{}: {e}", f.name))?;
        out.push((format!("{}.{}", super::divmmc::stem(stem), ext.to_ascii_uppercase()), data));
    }
    if out.is_empty() {
        return Err("the release has no .tap or .tzx".into());
    }
    Ok(out)
}

/// FAT32 clusters on sticks are at most 32 KB: room for each file.
const CLUSTER: u64 = 32 * 1024;

/// Check `files` against `device` and say what a copy would do.
pub fn plan(device: &Device, files: Vec<(String, Vec<u8>)>) -> Result<Plan, String> {
    if let Some(p) = device.problem() {
        return Err(format!("{}: {p}", device.mount.display()));
    }
    let mut out = Vec::new();
    let mut need: u64 = 0;
    for (name, data) in files {
        if name.contains('/') || !super::divmmc::safe_83(&name) {
            return Err(format!("{name} is not an upper-case 8.3 name"));
        }
        let replaces = std::fs::symlink_metadata(device.mount.join(&name)).ok().map(|m| m.len());
        need += (data.len() as u64).div_ceil(CLUSTER) * CLUSTER;
        need = need.saturating_sub(replaces.map_or(0, |r| r.div_ceil(CLUSTER) * CLUSTER));
        out.push(PlannedFile { name, data, replaces });
    }
    // And a cluster for the temporary name and the directory.
    if need + 2 * CLUSTER > device.free {
        return Err(format!(
            "{} needs {} and has {} free",
            device.mount.display(),
            crate::ui::fmt::size(need + 2 * CLUSTER),
            crate::ui::fmt::size(device.free)
        ));
    }
    Ok(Plan { device: device.clone(), files: out })
}

/// The temporary name a file is written under before it is renamed.
const TEMP: &str = "FERCOPY.TMP";

/// Copy the plan's files: only with `confirmed` (the user's yes to the
/// dialog that showed `plan`). The drive must still be mounted where it
/// was. Returns a line per file.
pub fn write(plan: &Plan, confirmed: bool) -> Result<Vec<String>, String> {
    if !confirmed {
        return Err("not confirmed: nothing was written".into());
    }
    let d = &plan.device;
    // Tests write to folders standing in for sticks, never to a drive.
    #[cfg(test)]
    assert!(d.standin && !MEDIA.iter().any(|m| d.mount.starts_with(m)), "a test may only write to a stand-in folder");
    if d.standin {
        if MEDIA.iter().any(|m| d.mount.starts_with(m)) || !d.mount.is_dir() {
            return Err(format!("{} cannot stand in for a stick", d.mount.display()));
        }
    } else if !devices().iter().any(|x| x.dev == d.dev && x.mount == d.mount) {
        return Err(format!("{} is no longer mounted at {}: nothing was written", d.dev, d.mount.display()));
    }
    let mut done = Vec::new();
    for f in &plan.files {
        let tmp = d.mount.join(TEMP);
        let path = d.mount.join(&f.name);
        let r = (|| -> std::io::Result<()> {
            use std::io::Write;
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(&f.data)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&tmp, &path)?;
            Ok(())
        })();
        if let Err(e) = r {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("{}: {e} (written before it: {})", f.name, if done.is_empty() { "none".into() } else { done.join("; ") }));
        }
        if std::fs::read(&path).map_err(|e| format!("{}: {e}", f.name))? != f.data {
            return Err(format!("{} reads back differently from what was written", f.name));
        }
        done.push(format!("{} ({}) written and read back", f.name, crate::ui::fmt::size(f.data.len() as u64)));
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUNTS: &str = "\
/dev/nvme0n1p3 / xfs rw,relatime 0 0
/dev/nvme0n1p1 /efi vfat rw,relatime 0 0
proc /proc proc rw 0 0
/dev/sdb1 /run/media/me/SPECTRUM vfat rw,nosuid,nodev 0 0
/dev/sdc1 /run/media/me/BIG\\040STICK exfat rw 0 0
/dev/sdd1 /run/media/me/OLD vfat rw 0 0
/dev/sde1 /mnt/usbdisk vfat rw 0 0
";

    fn block(name: &str) -> Option<Block> {
        let fat = |v: &str| Some(v.to_string());
        match name {
            "nvme0n1p3" | "nvme0n1p1" => Some(Block::default()),
            "sdb1" => Some(Block { removable: true, label: "SPECTRUM".into(), fat: fat("FAT32"), ..Default::default() }),
            "sdc1" => Some(Block { removable: true, label: "BIG STICK".into(), ..Default::default() }),
            "sdd1" => Some(Block { removable: true, label: "OLD".into(), fat: fat("FAT16"), ..Default::default() }),
            // A USB drive that calls itself fixed.
            "sde1" => Some(Block { usb: true, fat: fat("FAT32"), ..Default::default() }),
            _ => None,
        }
    }

    /// The device filter: removable or USB drives only (not the system's
    /// EFI FAT partition), with their labels; FAT32 accepted, exFAT and
    /// FAT16 refused with the reason. Nothing here touches a drive.
    #[test]
    fn usb_device_filter() {
        let d = scan(MOUNTS, &block, &|_| Some((4_000_000_000, 3_000_000_000)));
        let mounts: Vec<String> = d.iter().map(|d| d.mount.display().to_string()).collect();
        assert_eq!(mounts, ["/run/media/me/SPECTRUM", "/run/media/me/BIG STICK", "/run/media/me/OLD", "/mnt/usbdisk"]);
        assert_eq!(d[0].problem(), None);
        assert!(d[0].describe().starts_with("SPECTRUM (3.7 GB, FAT32, 2.8 GB free) at /run/media/me/SPECTRUM"), "{}", d[0].describe());
        assert!(d[1].problem().unwrap().contains("exFAT"));
        assert!(d[2].problem().unwrap().contains("FAT16"));
        assert_eq!(d[3].problem(), None);
        assert!(d[3].describe().starts_with("A drive with no label"));
        // No udev record: not known to be FAT32, refused.
        let unknown = Device { fat: None, ..d[0].clone() };
        assert!(unknown.problem().unwrap().contains("not known"));
    }

    /// A copy to a folder standing in for a stick: the plan names every
    /// file; nothing is written without the confirmation; then the files
    /// are there; a full stick, a bad name and a non-FAT32 drive refused.
    #[test]
    fn usb_copy_needs_confirmation() {
        let dir = std::env::temp_dir().join(format!("ferrite-usb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("GAME.TAP"), [9u8; 10]).unwrap();
        let dev = standin_device(&dir, 64 << 20, 32 << 20);
        let files = vec![("GAME.TAP".to_string(), vec![1u8; 1000]), ("GAME.TZX".to_string(), vec![2u8; 2000])];
        let p = plan(&dev, files.clone()).unwrap();
        assert_eq!(p.files.iter().map(|f| (f.name.as_str(), f.replaces)).collect::<Vec<_>>(), [("GAME.TAP", Some(10)), ("GAME.TZX", None)]);
        // Not confirmed: nothing changes.
        assert!(write(&p, false).unwrap_err().contains("not confirmed"));
        assert_eq!(std::fs::read(dir.join("GAME.TAP")).unwrap(), [9u8; 10]);
        assert!(!dir.join("GAME.TZX").exists());
        // Confirmed.
        let done = write(&p, true).unwrap();
        assert_eq!(done.len(), 2, "{done:?}");
        assert_eq!(std::fs::read(dir.join("GAME.TAP")).unwrap(), vec![1u8; 1000]);
        assert_eq!(std::fs::read(dir.join("GAME.TZX")).unwrap(), vec![2u8; 2000]);
        assert!(!dir.join(TEMP).exists());
        // Refusals.
        let full = Device { free: 40_000, ..dev.clone() };
        assert!(plan(&full, files.clone()).unwrap_err().contains("free"));
        assert!(plan(&dev, vec![("glimmerwood.tzx".into(), vec![1])]).unwrap_err().contains("8.3"));
        assert!(plan(&dev, vec![("A/B.TAP".into(), vec![1])]).is_err());
        let exfat = Device { fs: "exfat".into(), fat: None, ..dev.clone() };
        assert!(plan(&exfat, files).unwrap_err().contains("exFAT"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mount_escapes() {
        assert_eq!(unescape("/run/media/me/BIG\\040STICK"), "/run/media/me/BIG STICK");
        assert_eq!(unescape("/a\\\\b"), "/a\\\\b");
    }
}
