//! The release's DivMMC folder (U2): the tape under short upper-case 8.3
//! names, ready to copy to an SD card for esxDOS (`divmmc/NAME/NAME.TAP`).
//!
//! Only the `.tap`: esxDOS 0.8's tape emulator (`.tapein`, then LOAD "")
//! reads TAP files, and a turbo `.tzx` cannot load through its ROM traps.
//!
//! The check: when the user has esxDOS (the firmware chosen in the
//! DivMMC settings, with its SYS and BIN folders beside it), an SD card is
//! made of esxDOS's files and the folder, a 48K with a DivMMC boots it, and
//! `.tapein NAME/NAME.TAP` and LOAD "" are typed as a player would; it
//! passes when the program starts. Without esxDOS: the names, the sizes,
//! and the folder's TAP loaded as a tape. Ferrite carries no esxDOS: it is
//! not ours to give away.

use std::path::{Path, PathBuf};

use super::Check;

/// An 8.3 name's stem from a file name: upper-case letters and digits, at
/// most 8 ("glimmerwood" -> "GLIMMERW"; "GAME" when nothing is left).
pub fn stem(name: &str) -> String {
    let s: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect::<String>().to_ascii_uppercase();
    if s.is_empty() { "GAME".into() } else { s }
}

/// Whether `path` is made of 8.3 names in upper case (letters, digits,
/// `_` and `-`), as esxDOS, The Spectrum and every FAT reader take them.
pub fn safe_83(path: &str) -> bool {
    let ok = |s: &str, max: usize| !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    path.split('/').all(|part| match part.split_once('.') {
        Some((b, e)) => ok(b, 8) && ok(e, 3),
        None => ok(part, 8),
    })
}

/// The folder's files: (path inside `divmmc/`, contents).
pub fn folder(output_name: &str, tap: &[u8]) -> Vec<(String, Vec<u8>)> {
    let s = stem(output_name);
    vec![(format!("{s}/{s}.TAP"), tap.to_vec())]
}

/// The user's esxDOS: the 8 KB firmware and the system files of its
/// distribution (SYS/, BIN/, TMP/).
#[derive(Clone)]
pub struct Esxdos {
    pub firmware: Vec<u8>,
    pub system: Vec<(String, Vec<u8>)>,
    pub dir: PathBuf,
}

impl std::fmt::Debug for Esxdos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Esxdos({}, {} files)", self.dir.display(), self.system.len())
    }
}

/// esxDOS from the settings: the firmware file, and SYS/ESXDOS.SYS in its
/// folder or in the card folder.
pub fn esxdos(firmware: Option<&Path>, card: Option<&Path>) -> Option<Esxdos> {
    let fw_path = firmware?;
    let fw = std::fs::read(fw_path).ok().filter(|f| f.len() == 0x2000)?;
    let dirs = [fw_path.parent().map(Path::to_path_buf), card.filter(|c| c.is_dir()).map(Path::to_path_buf)];
    let dir = dirs.into_iter().flatten().find(|d| d.join("SYS/ESXDOS.SYS").is_file())?;
    let mut system = Vec::new();
    for sub in ["SYS", "BIN", "TMP"] {
        let p = dir.join(sub);
        if p.is_dir() {
            let before = system.len();
            crate::app::collect_files(&dir, &p, &mut system);
            if system.len() == before {
                system.push((format!("{sub}/"), Vec::new()));
            }
        }
    }
    Some(Esxdos { firmware: fw, system, dir })
}

/// The structural check: 8.3 names, the TAP as released, and it loads as
/// a tape on `model`.
pub fn check_structure(files: &[(String, Vec<u8>)], tap: &[u8], model: zx::Model, entry: u16) -> Check {
    let what = format!("divmmc/{}", files.first().map_or("", |f| f.0.as_str()));
    let r = (|| {
        for (p, _) in files {
            if !safe_83(p) {
                return Err(format!("{p} is not an upper-case 8.3 name"));
            }
        }
        let (name, data) = files.iter().find(|f| f.0.ends_with(".TAP")).ok_or("no .TAP")?;
        if data != tap {
            return Err(format!("{name} differs from the release's .tap"));
        }
        zx_tape::Tape::from_bytes(data, "x.tap").map_err(|e| format!("{name} is not a tape: {e}"))?;
        let frames = super::boot("x.tap", data, model, entry, 60 * 50, None)?;
        Ok(format!(
            "8.3 names, {} as released; it loads as a tape (started after {}); no esxDOS to boot it (choose its firmware in Machine > Hardware > DivMMC)",
            crate::ui::fmt::size(data.len() as u64),
            crate::ui::fmt::duration(frames as f64 / 50.0)
        ))
    })();
    match r {
        Ok(detail) => Check { what, ok: true, detail },
        Err(detail) => Check { what, ok: false, detail },
    }
}

/// The esxDOS check: a card of esxDOS's files and the folder, a 48K with
/// a DivMMC; `.tapein NAME/NAME.TAP`, LOAD "", and the program starts.
pub fn check_esxdos(esx: &Esxdos, files: &[(String, Vec<u8>)], entry: u16) -> Check {
    let tap = files.iter().find(|f| f.0.ends_with(".TAP")).map(|f| f.0.clone()).unwrap_or_default();
    let what = format!("divmmc/{tap} through esxDOS on the ZX Spectrum 48K");
    let r = (|| {
        for (p, _) in files {
            if !safe_83(p) {
                return Err(format!("{p} is not an upper-case 8.3 name"));
            }
        }
        let mut card = esx.system.clone();
        card.extend(files.iter().cloned());
        let image = zx::divmmc::fat::card_image(&card, 64)?;
        let mut m = zx::Machine::new(zx::Model::Spectrum48k);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        m.attach_divmmc(esx.firmware.clone(), 128)?;
        m.divmmc_insert_card(0, image)?;
        m.reset(true);
        // esxDOS boots, then 48 BASIC waits for a key.
        run(&mut m, 350);
        type_keys(&mut m, &format!(".tapein {tap}\n"));
        run(&mut m, 100);
        // esxDOS loads at once: the program may start while ENTER is down.
        m.set_breakpoints(&[entry]);
        let mut hit = press(&mut m, &[zx::Key::J]) || type_keys(&mut m, "\"\"\n");
        if !hit {
            hit = run(&mut m, 60 * 50);
        }
        if !hit || m.cpu().pc != entry {
            return Err(format!("did not start: {} not reached in 60 s after .tapein and LOAD \"\"", crate::ui::fmt::addr(entry)));
        }
        // Whatever key was down when it started, let go.
        m.release_all_keys();
        super::keeps_running(&mut m)?;
        Ok(format!(
            "booted esxDOS from {}, typed .tapein {tap} and LOAD \"\": started (reached {}) and kept running",
            esx.dir.display(),
            crate::ui::fmt::addr(entry),
        ))
    })();
    match r {
        Ok(detail) => Check { what, ok: true, detail },
        Err(detail) => Check { what, ok: false, detail },
    }
}

/// Run up to `frames` frames; true when a breakpoint stopped one.
fn run(m: &mut zx::Machine, frames: u32) -> bool {
    (0..frames).any(|_| m.run_frame().breakpoint)
}

/// Press `keys` together for 4 frames, then 8 frames up (the ROM ignores
/// a key pressed again within 5 frames). True when a breakpoint stopped it.
fn press(m: &mut zx::Machine, keys: &[zx::Key]) -> bool {
    for &k in keys {
        m.key(k, true);
    }
    let hit = run(m, 4);
    for &k in keys {
        m.key(k, false);
    }
    hit || run(m, 8)
}

/// Type `s` in 48 BASIC's L mode as a player would: capitals with CAPS
/// SHIFT, the symbols used here with SYMBOL SHIFT, `\n` is ENTER.
fn type_keys(m: &mut zx::Machine, s: &str) -> bool {
    use zx::Key;
    for c in s.chars() {
        let letter = |c: char| -> Key {
            const ROWS: [(char, Key); 26] = [
                ('A', Key::A), ('B', Key::B), ('C', Key::C), ('D', Key::D), ('E', Key::E), ('F', Key::F), ('G', Key::G),
                ('H', Key::H), ('I', Key::I), ('J', Key::J), ('K', Key::K), ('L', Key::L), ('M', Key::M), ('N', Key::N),
                ('O', Key::O), ('P', Key::P), ('Q', Key::Q), ('R', Key::R), ('S', Key::S), ('T', Key::T), ('U', Key::U),
                ('V', Key::V), ('W', Key::W), ('X', Key::X), ('Y', Key::Y), ('Z', Key::Z),
            ];
            ROWS.iter().find(|r| r.0 == c.to_ascii_uppercase()).map(|r| r.1).unwrap_or(Key::Space)
        };
        let digit = [Key::N0, Key::N1, Key::N2, Key::N3, Key::N4, Key::N5, Key::N6, Key::N7, Key::N8, Key::N9];
        let keys: Vec<Key> = match c {
            'a'..='z' => vec![letter(c)],
            'A'..='Z' => vec![Key::Caps, letter(c)],
            '0'..='9' => vec![digit[c as usize - '0' as usize]],
            '.' => vec![Key::Sym, Key::M],
            '/' => vec![Key::Sym, Key::V],
            '"' => vec![Key::Sym, Key::P],
            '_' => vec![Key::Sym, Key::N0],
            '-' => vec![Key::Sym, Key::J],
            '\n' => vec![Key::Enter],
            _ => vec![Key::Space],
        };
        if press(m, &keys) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divmmc_names() {
        assert_eq!(stem("glimmerwood"), "GLIMMERW");
        assert_eq!(stem("dodge-2"), "DODGE2");
        assert_eq!(stem("--"), "GAME");
        assert!(safe_83("GLIMMERW/GLIMMERW.TAP") && safe_83("A_B-1.TZX"));
        assert!(!safe_83("glimmerwood.tap") && !safe_83("LONGFOLDER/A.TAP") && !safe_83("A B.TAP") && !safe_83("A.TAPE"));
        let f = folder("glimmerwood", &[1, 2, 3]);
        assert_eq!(f, vec![("GLIMMERW/GLIMMERW.TAP".to_string(), vec![1, 2, 3])]);
    }
}
