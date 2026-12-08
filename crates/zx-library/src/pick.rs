//! Choosing what to play and how: file choice, model, joystick, hardware.

use crate::entry::{Entry, FileKind, GameFile};

/// Machine models (`Settings::model`).
pub mod model {
    pub const K16: &str = "16k";
    pub const K48: &str = "48k";
    pub const K128: &str = "128k";
    pub const PLUS3: &str = "plus3";
    pub const PENTAGON: &str = "pentagon";
    /// Timex Computer 2048 (`zx::Model::TimexTc2048`).
    pub const TC2048: &str = "tc2048";
}

/// Joystick interfaces (`Settings::joystick`), named as `zx::JoystickKind`.
pub mod joystick {
    /// Kempston, port 0x1F.
    pub const KEMPSTON: &str = "kempston";
    /// Interface 2 left port: keys 6-0 (`zx::JoystickKind::Sinclair1`).
    pub const SINCLAIR1: &str = "sinclair1";
    /// Interface 2 right port: keys 1-5 (`zx::JoystickKind::Sinclair2`).
    pub const SINCLAIR2: &str = "sinclair2";
    /// Protek / AGF cursor joystick: keys 5-8 and 0.
    pub const CURSOR: &str = "cursor";
    /// Fuller box, port 0x7F.
    pub const FULLER: &str = "fuller";
}

/// Extra hardware (`Settings::needs`). Hardware without a constant here is
/// passed through with its ZXDB title.
pub mod needs {
    /// `Options::kempston_mouse`.
    pub const KEMPSTON_MOUSE: &str = "Kempston mouse";
    pub const AMX_MOUSE: &str = "AMX mouse";
    /// An AY on a 16K/48K (`Options::ay_on_48k`).
    pub const AY: &str = "AY";
    pub const TURBOSOUND: &str = "TurboSound";
    pub const SPECDRUM: &str = "SpecDrum";
    pub const FULLER_BOX: &str = "Fuller Box";
    pub const ULAPLUS: &str = "ULAplus";
    pub const MULTIFACE: &str = "Multiface";
    pub const INTERFACE1: &str = "Interface 1";
    pub const CURRAH_SPEECH: &str = "Currah µSpeech";
    pub const LIGHT_GUN: &str = "Light gun";
    pub const DIVMMC: &str = "DivMMC";
    pub const PRINTER: &str = "ZX Printer";
    /// Beta Disk interface (built into the Pentagon) for TRD/SCL images.
    pub const TRDOS: &str = "Beta Disk (TR-DOS)";
    /// The protection needs the Lenslok viewer (shown on screen).
    pub const LENSLOK: &str = "Lenslok";
    /// 128K title to be loaded from 48 BASIC entered with USR 0.
    pub const USR0: &str = "USR 0 mode";
}

/// How to run an entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// One of `model::*`: "48k", "128k", "plus3", "16k", "pentagon".
    pub model: String,
    /// One of `joystick::*`, or None when the title has no joystick support.
    pub joystick: Option<String>,
    /// Extra hardware (`needs::*` or a ZXDB hardware title).
    pub needs: Vec<String>,
}

/// Model for a ZXDB machine type.
pub fn model_for_machine(machine_type: Option<&str>) -> &'static str {
    match machine_type.unwrap_or("") {
        "ZX-Spectrum 16K" => model::K16,
        "ZX-Spectrum 16K/48K" | "ZX-Spectrum 48K" => model::K48,
        // Runs on both: the 128K gets the AY music and the bigger version.
        "ZX-Spectrum 48K/128K" => model::K128,
        "ZX-Spectrum 128K" | "ZX-Spectrum 128K (load in USR0 mode)" | "ZX-Spectrum 128 +2" => model::K128,
        "ZX-Spectrum 128 +2A/+3" | "ZX-Spectrum 128 +2B" | "ZX-Spectrum 128 +3" => model::PLUS3,
        "Pentagon 128" | "Scorpion" => model::PENTAGON,
        // Titles for the TC2048 (some also run on the TS2068, which is not
        // emulated) use its screen modes: a 48K cannot show them.
        "Timex TC2048" | "Timex TC2048/Tx2068" => model::TC2048,
        _ => model::K48,
    }
}

/// Words of a file name / comment, split at non-alphanumerics and CamelCase
/// and letter/digit boundaries: "Acheton(SideB).dsk" -> acheton side b dsk.
fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev: Option<char> = None;
    for c in s.chars() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev = None;
            continue;
        }
        if let Some(p) = prev {
            let boundary = (p.is_lowercase() && c.is_uppercase()) || (p.is_alphabetic() != c.is_alphabetic());
            if boundary && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        }
        cur.extend(c.to_lowercase());
        prev = Some(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Penalty for files that are not the plain, complete game for `model`.
fn variant_penalty(f: &GameFile, model: &str) -> u32 {
    let name = f.file_name();
    let stem = name.split('.').next().unwrap_or(name);
    let mut w = words(stem);
    // Dots in names ("ChaseH.Q.48.tap") hide words from `stem`.
    let full = name.strip_suffix(".zip").unwrap_or(name);
    let full = full.rsplit_once('.').map(|(s, _)| s).unwrap_or(full);
    w.extend(words(full));
    if let Some(c) = &f.comments {
        w.extend(words(c));
    }
    if let Some(o) = &f.origin {
        w.extend(words(o));
    }
    let has = |x: &str| w.iter().any(|y| y == x);
    let mut p = 0;
    if has("demo") || has("preview") {
        p += 100;
    }
    // Second side / part / tape / disk of a set: start from the first.
    for (i, x) in w.iter().enumerate() {
        let next = w.get(i + 1).map(String::as_str);
        let later = |n: Option<&str>| matches!(n, Some("b" | "c" | "d" | "2" | "3" | "4" | "5" | "6" | "ii" | "iii"));
        if matches!(x.as_str(), "side" | "part" | "tape" | "disk" | "disc" | "cassette") && later(next) {
            p += 50;
            break;
        }
    }
    if ["unofficial", "hack", "hacked", "crack", "cracked", "trainer", "trained", "cheat", "infinite"]
        .iter()
        .any(|x| has(x))
    {
        p += 30;
    }
    // Model-specific versions: prefer the one for the recommended model.
    let is48 = has("48") || has("48k");
    let is128 = has("128") || has("128k");
    match model {
        model::K128 | model::PLUS3 | model::PENTAGON if is48 && !is128 => p += 10,
        model::K16 | model::K48 | model::TC2048 if is128 && !is48 => p += 10,
        _ => {}
    }
    // "Game_2.tzx", "(alt)": an alternative dump of the same release.
    if full.rsplit_once('_').is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        || has("alt")
        || has("alternate")
        || has("alternative")
    {
        p += 5;
    }
    p
}

/// Format preference for a model (lower is better).
fn format_rank(f: &GameFile, model: &str) -> u32 {
    let ext = f.extension();
    let tape = match ext.as_str() {
        "tzx" => 0,
        "tap" => 1,
        "pzx" => 2,
        _ => 3, // csw, wav
    };
    let snap = match ext.as_str() {
        "z80" | "szx" => 0,
        "sna" => 1,
        _ => 3,
    };
    let trdos = if ext == "trd" { 0 } else { 1 };
    match (model, f.kind) {
        (model::PLUS3, FileKind::Plus3Disk) => 0,
        (model::PLUS3, FileKind::Tape) => 10 + tape,
        (model::PENTAGON, FileKind::TrDosDisk) => trdos,
        (model::PENTAGON, FileKind::Tape) => 10 + tape,
        (_, FileKind::Tape) => tape,
        (_, FileKind::Snapshot) => 20 + snap,
        (_, FileKind::Plus3Disk) => 30,
        (_, FileKind::Cartridge) => 40,
        (_, FileKind::TrDosDisk) => 50 + trdos,
        _ => 100,
    }
}

fn origin_rank(f: &GameFile) -> u32 {
    match f.origin.as_deref() {
        Some(o) if o.starts_with("Original release") => 0,
        None => 1,
        Some(o) if o.starts_with("Unidentified copy") => 1,
        Some(o) if o.starts_with("Re-release") => 2,
        Some(_) => 3,
    }
}

/// Hosts of the ZXDB file mirrors (zxinfo.dk serves them under /media).
const MIRROR_HOSTS: [&str; 5] = [
    "spectrumcomputing.co.uk",
    "www.spectrumcomputing.co.uk",
    "worldofspectrum.net",
    "www.worldofspectrum.net",
    "zxinfo.dk",
];

/// The path on the ZXDB mirrors of a file ("/pub/...", "/zxdb/...", and
/// with `screens` also "/zxscreens/..."), accepting full URLs that point at
/// a mirror. None for anything else: /denied/ files, other sites, odd paths.
pub(crate) fn mirror_path(path: &str, screens: bool) -> Option<String> {
    let p = if path.starts_with('/') {
        path.to_string()
    } else {
        let rest = path.strip_prefix("https://").or_else(|| path.strip_prefix("http://"))?;
        let (host, p) = rest.split_at(rest.find('/')?);
        let host = host.to_ascii_lowercase();
        if !MIRROR_HOSTS.contains(&host.as_str()) {
            return None;
        }
        match host.as_str() {
            "zxinfo.dk" => p.strip_prefix("/media")?.to_string(),
            _ => p.to_string(),
        }
    };
    let ok_prefix = p.starts_with("/pub/") || p.starts_with("/zxdb/") || (screens && p.starts_with("/zxscreens/"));
    let clean = !p.split('/').any(|s| s == ".." || s == ".") && !p.contains(['?', '#', '\\']) && !p.contains("//");
    (ok_prefix && clean).then_some(p)
}

/// The file is served from the ZXDB mirrors (not /denied/, not elsewhere).
pub(crate) fn on_mirrors(path: &str) -> bool {
    mirror_path(path, false).is_some()
}

/// What to play: a program file (tape, +3 disk, snapshot, cartridge, TR-DOS
/// disk), ranked by
/// 1. not a variant: demos, second sides/parts, hacks/trainers, versions
///    for the other model, alternative dumps lose;
/// 2. format for the recommended model: TZX > TAP > PZX > CSW > snapshot >
///    +3 disk > cartridge > TR-DOS for the 16K/48K/128K; +3 disk first for
///    +3 titles, TRD/SCL first for Pentagon titles;
/// 3. original release > unknown origin > re-release > other;
/// 4. release order (the original release first), then ZXDB order.
///
/// For distributable entries only files on the ZXDB mirrors are considered.
/// For other entries the pick is informative: `download` refuses it.
pub fn best_file(entry: &Entry) -> Option<&GameFile> {
    let model = model_for_machine(entry.machine_type.as_deref());
    entry
        .files
        .iter()
        .enumerate()
        .filter(|(_, f)| f.kind.is_program())
        .filter(|(_, f)| !entry.is_distributable() || on_mirrors(&f.path))
        .min_by_key(|(i, f)| {
            (variant_penalty(f, model), format_rank(f, model), origin_rank(f), f.release.unwrap_or(u32::MAX), *i)
        })
        .map(|(_, f)| f)
}

/// Settings from the machine type, controls, required hardware and features.
pub fn recommended(entry: &Entry) -> Settings {
    let mut model = model_for_machine(entry.machine_type.as_deref());
    let mut needs: Vec<String> = Vec::new();
    let mut add = |n: &str| {
        if !needs.iter().any(|x| x == n) {
            needs.push(n.to_string());
        }
    };
    // The chosen file decides when the machine type alone does not.
    match best_file(entry).map(|f| f.kind) {
        Some(FileKind::Plus3Disk) if model != model::PLUS3 => model = model::PLUS3,
        Some(FileKind::TrDosDisk) => {
            model = model::PENTAGON;
            add(needs::TRDOS);
        }
        _ => {}
    }
    let mt = entry.machine_type.as_deref().unwrap_or("");
    if mt.contains("USR0") {
        add(needs::USR0);
    }
    if !mt.is_empty()
        && !mt.starts_with("ZX-Spectrum")
        && !matches!(model_for_machine(Some(mt)), model::PENTAGON | model::TC2048)
    {
        add(&format!("{mt} (not a ZX Spectrum model)"));
    }

    let mut joys: Vec<&'static str> = Vec::new();
    for c in &entry.controls {
        let c = c.to_ascii_lowercase();
        if c.contains("kempston") {
            joys.push(joystick::KEMPSTON);
        } else if c.contains("interface 2") && c.contains("left") {
            joys.push(joystick::SINCLAIR1);
        } else if c.contains("interface 2") || c.contains("sinclair") {
            joys.push(joystick::SINCLAIR2);
        } else if c.contains("cursor") || c.contains("protek") || c.contains("agf") {
            joys.push(joystick::CURSOR);
        } else if c.contains("fuller") {
            joys.push(joystick::FULLER);
        }
    }
    for h in &entry.requires_hardware {
        let l = h.to_ascii_lowercase();
        if l.contains("kempston mouse") {
            add(needs::KEMPSTON_MOUSE);
        } else if l.contains("amx") && l.contains("mouse") {
            add(needs::AMX_MOUSE);
        } else if l.contains("kempston") && l.contains("joystick") {
            joys.push(joystick::KEMPSTON);
        } else if l.contains("fuller") {
            joys.push(joystick::FULLER);
            add(needs::FULLER_BOX);
        } else if l.contains("interface 2") {
            joys.push(joystick::SINCLAIR2);
        } else if l.contains("protek") || l.contains("agf") || l.contains("cursor") {
            joys.push(joystick::CURSOR);
        } else if l.contains("turbosound") || l.contains("turbo sound") {
            add(needs::TURBOSOUND);
        } else if l.contains("melodik") || l.contains("zonx") || l.contains("ay-3") || l == "ay" {
            add(needs::AY);
        } else if l.contains("specdrum") {
            add(needs::SPECDRUM);
        } else if l.contains("multiface") {
            add(needs::MULTIFACE);
        } else if l.contains("interface 1") || l.contains("microdrive") {
            add(needs::INTERFACE1);
        } else if l.contains("currah") || l.contains("speech") {
            add(needs::CURRAH_SPEECH);
        } else if l.contains("light gun") || l.contains("lightgun") || l.contains("phaser") || l.contains("gunstick") {
            add(needs::LIGHT_GUN);
        } else if l.contains("divide") || l.contains("divmmc") || l.contains("esxdos") {
            add(needs::DIVMMC);
        } else if l.contains("ulaplus") {
            add(needs::ULAPLUS);
        } else if l.contains("beta") || l.contains("tr-dos") {
            add(needs::TRDOS);
        } else if l.contains("printer") {
            add(needs::PRINTER);
        } else {
            add(h);
        }
    }
    let small = matches!(model, model::K16 | model::K48 | model::TC2048);
    for f in &entry.features {
        match f.as_str() {
            "AY Sound" | "AY Speech" if small => add(needs::AY),
            "ULAplus Support" => add(needs::ULAPLUS),
            "Lenslok Protection" => add(needs::LENSLOK),
            _ => {}
        }
    }
    // Kempston first: every frontend maps a pad to it. Then Interface 2's
    // usual right port, its left port, cursor, Fuller.
    let order = [joystick::KEMPSTON, joystick::SINCLAIR2, joystick::SINCLAIR1, joystick::CURSOR, joystick::FULLER];
    let joystick = order.iter().find(|j| joys.contains(j)).map(|j| j.to_string());
    Settings { model: model.to_string(), joystick, needs }
}

/// A POKEs file among the additional downloads.
pub fn pokes(entry: &Entry) -> Option<GameFile> {
    entry.additional.iter().filter(|f| f.kind == FileKind::Pokes).min_by_key(|f| !on_mirrors(&f.path)).cloned()
}

/// Instructions: English (or unspecified) first, then text > HTML > PDF >
/// other documents > scans.
pub fn instructions(entry: &Entry) -> Option<GameFile> {
    entry
        .additional
        .iter()
        .enumerate()
        .filter(|(_, f)| f.kind == FileKind::Instructions)
        .min_by_key(|(i, f)| {
            let lang = match f.language.as_deref() {
                Some(l) if l.contains("English") => 0,
                None => 1,
                Some(_) => 2,
            };
            let ext = f.extension();
            let fmt = if f.type_name.to_ascii_lowercase().contains("scanned") {
                5
            } else {
                match ext.as_str() {
                    "txt" => 0,
                    "html" | "htm" => 1,
                    "pdf" => 2,
                    "rtf" | "doc" => 3,
                    _ => 4,
                }
            };
            (!on_mirrors(&f.path), lang, fmt, *i)
        })
        .map(|(_, f)| f.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_split() {
        assert_eq!(words("Acheton(SideB)"), ["acheton", "side", "b"]);
        assert_eq!(words("ChaseH.Q.48"), ["chase", "h", "q", "48"]);
        assert_eq!(words("RoboCop(TheHitSquad)"), ["robo", "cop", "the", "hit", "squad"]);
        assert_eq!(words("Game128K"), ["game", "128", "k"]);
    }
}
