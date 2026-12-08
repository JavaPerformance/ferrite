//! File type detection and .zip extraction.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileKind {
    Sna,
    Z80,
    Szx,
    Tape,
    Scr,
    Disk,
    /// A ROM image (custom ROM or Interface 2 cartridge).
    Rom,
    /// A TR-DOS disk (.trd, .scl, .fdi, .udi) for the Beta 128.
    TrDos,
}

const KNOWN: [&str; 17] =
    ["sna", "z80", "slt", "szx", "rzx", "tap", "tzx", "csw", "pzx", "wav", "dsk", "trd", "scl", "fdi", "udi", "rom", "scr"];

pub(crate) fn extension(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

pub(crate) fn detect(name: &str, data: &[u8]) -> Option<FileKind> {
    if data.starts_with(b"ZXST") {
        return Some(FileKind::Szx);
    }
    if data.starts_with(b"MV - CPC") || data.starts_with(b"EXTENDED CPC DSK") {
        return Some(FileKind::Disk);
    }
    if data.starts_with(b"ZXTape!")
        || data.starts_with(b"Compressed Square Wave")
        || data.starts_with(b"PZXT")
        || data.starts_with(b"RIFF")
    {
        return Some(FileKind::Tape);
    }
    match extension(name).as_str() {
        "sna" => return Some(FileKind::Sna),
        // .slt: a .z80 with the levels of a multi-load game after it.
        "z80" | "slt" => return Some(FileKind::Z80),
        "szx" => return Some(FileKind::Szx),
        "tap" | "tzx" | "csw" | "pzx" | "wav" => return Some(FileKind::Tape),
        "scr" => return Some(FileKind::Scr),
        "dsk" => return Some(FileKind::Disk),
        "rom" => return Some(FileKind::Rom),
        "trd" | "scl" | "fdi" | "udi" => return Some(FileKind::TrDos),
        _ => {}
    }
    match data.len() {
        49_179 | 131_103 | 147_487 => Some(FileKind::Sna),
        6912 => Some(FileKind::Scr),
        _ => None,
    }
}

fn u16_at(d: &[u8], o: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?) as usize)
}

fn u32_at(d: &[u8], o: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?) as usize)
}

/// If `data` is a .zip archive, return the name and contents of the member
/// to load: one with a known Spectrum extension, preferring (see
/// [`member_rank`]) the first side or part, not a demo or alternative
/// version, and the 128K version on a 128K machine (`is_128` false: the 48K
/// one); then the archive's order. Archives of the Spectrum sites often hold
/// all the sides of a tape, or a 48K and a 128K version, in any order.
pub(crate) fn unzip(data: &[u8], is_128: bool) -> Option<Result<(String, Vec<u8>), String>> {
    if !data.starts_with(b"PK\x03\x04") {
        return None;
    }
    Some(unzip_inner(data, is_128))
}

/// Sort key of a member name: later sides / parts (by their number),
/// demos, the version for the other model, alternative dumps go after the
/// plain first file. "Game - Side 3.tzx" -> side 3.
pub(crate) fn member_rank(name: &str, is_128: bool) -> (u32, u32) {
    let lower = name.to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    let stem = base.rsplit_once('.').map_or(base, |(s, _)| s);
    let words: Vec<&str> = stem.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |w: &str| words.contains(&w);
    let mut rank = 0;
    let mut part = 0;
    for pair in words.windows(2) {
        if matches!(pair[0], "side" | "part" | "tape" | "disk" | "disc" | "cassette") {
            let n = match pair[1] {
                "a" | "one" => 1,
                w if w.len() == 1 && w.as_bytes()[0].is_ascii_lowercase() => (w.as_bytes()[0] - b'a') as u32 + 1,
                w => w.parse::<u32>().unwrap_or(1).max(1),
            };
            if n > 1 {
                rank += 100;
            }
            part = n;
            break;
        }
    }
    if has("demo") || has("preview") {
        rank += 50;
    }
    let is48 = has("48k") || has("48");
    let is128v = has("128k") || has("128");
    if (is_128 && is48 && !is128v) || (!is_128 && is128v && !is48) {
        rank += 10;
    }
    if has("alternate") || has("alt") || has("alternative") {
        rank += 5;
    }
    (rank, part)
}

fn unzip_inner(d: &[u8], is_128: bool) -> Result<(String, Vec<u8>), String> {
    let bad = || "corrupt .zip file".to_string();
    // End of central directory: scan back over a possible comment.
    let min = d.len().saturating_sub(22 + 65_535);
    let eocd = (min..d.len().saturating_sub(21))
        .rev()
        .find(|&i| d[i..].starts_with(b"PK\x05\x06"))
        .ok_or_else(bad)?;
    let entries = u16_at(d, eocd + 10).ok_or_else(bad)?;
    let mut o = u32_at(d, eocd + 16).ok_or_else(bad)?;
    let mut candidates = Vec::new();
    for _ in 0..entries {
        if !d.get(o..).is_some_and(|s| s.starts_with(b"PK\x01\x02")) {
            return Err(bad());
        }
        let method = u16_at(d, o + 10).ok_or_else(bad)?;
        let csize = u32_at(d, o + 20).ok_or_else(bad)?;
        let usize_ = u32_at(d, o + 24).ok_or_else(bad)?;
        let nlen = u16_at(d, o + 28).ok_or_else(bad)?;
        let xlen = u16_at(d, o + 30).ok_or_else(bad)?;
        let clen = u16_at(d, o + 32).ok_or_else(bad)?;
        let local = u32_at(d, o + 42).ok_or_else(bad)?;
        let name = String::from_utf8_lossy(d.get(o + 46..o + 46 + nlen).ok_or_else(bad)?).into_owned();
        o += 46 + nlen + xlen + clen;
        let ext = extension(&name);
        if let Some(rank) = KNOWN.iter().position(|k| *k == ext) {
            candidates.push((rank, name, method, csize, usize_, local));
        }
    }
    // Programs before screens, then the first side / part etc., then the
    // archive's order (the sort is stable).
    candidates.sort_by_key(|c| ((KNOWN[c.0] == "scr") as u8, member_rank(&c.1, is_128)));
    let (_, name, method, csize, usize_, local) =
        candidates.into_iter().next().ok_or("no Spectrum file in the .zip")?;
    if !d.get(local..).is_some_and(|s| s.starts_with(b"PK\x03\x04")) {
        return Err(bad());
    }
    let start = local + 30 + u16_at(d, local + 26).ok_or_else(bad)? + u16_at(d, local + 28).ok_or_else(bad)?;
    let raw = d.get(start..start + csize).ok_or_else(bad)?;
    let data = match method {
        0 => raw.to_vec(),
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, 64 << 20).map_err(|_| bad())?,
        m => return Err(format!("unsupported .zip compression method {m}")),
    };
    if data.len() != usize_ {
        return Err(bad());
    }
    let base = name.rsplit('/').next().unwrap_or(&name).to_string();
    Ok((base, data))
}

#[cfg(test)]
mod tests {
    use super::member_rank;

    #[test]
    fn member_ranks() {
        fn first<'a>(names: &[&'a str], is_128: bool) -> &'a str {
            let mut v: Vec<(usize, &str)> = names.iter().copied().enumerate().collect();
            v.sort_by_key(|(i, n)| (member_rank(n, is_128), *i));
            v[0].1
        }
        let sides = ["Academy - Side 3.tzx", "Academy - Side 4.tzx", "Academy - Side 2.tzx", "Academy - Side 1.tzx"];
        assert_eq!(first(&sides, false), "Academy - Side 1.tzx");
        assert_eq!(first(&["Game - Side B.tap", "Game - Side A.tap"], true), "Game - Side A.tap");
        assert_eq!(first(&["Gusano - Part 2.z80", "Gusano - Part 1.z80"], false), "Gusano - Part 1.z80");
        let prayer = ["Prayer - Part 2.tap", "Prayer - Demo.tap", "Prayer - Part 1.tap"];
        assert_eq!(first(&prayer, false), "Prayer - Part 1.tap");
        let versions = ["Renegade - 48k.tzx", "Renegade - 128k.tzx"];
        assert_eq!(first(&versions, true), "Renegade - 128k.tzx");
        assert_eq!(first(&versions, false), "Renegade - 48k.tzx");
        assert_eq!(first(&["Space Crusade - 48K.tzx", "Space Crusade - 128k.tzx"], true), "Space Crusade - 128k.tzx");
        assert_eq!(first(&["Maziacs.tzx", "Maziacs - Alternate.tzx"], false), "Maziacs.tzx");
        assert_eq!(first(&["Re-Evolucion - Part 0.tzx", "Re-Evolucion - Part 1.tzx"], false), "Re-Evolucion - Part 0.tzx");
        // Only sides of the 48K version: side A first, whatever the model.
        assert_eq!(first(&["Elite - 48k - Side B.tzx", "Elite - 48k - Side A.tzx"], true), "Elite - 48k - Side A.tzx");
        // Plain archive order otherwise.
        assert_eq!(first(&["b.tap", "a.tap"], false), "b.tap");
    }
}
