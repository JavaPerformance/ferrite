//! Results: one JSON line per file (results.jsonl, appended as the sweep
//! goes, so a sweep can be stopped and resumed), and from them the TSV,
//! the JSON summary and the contact sheets.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::classify::Outcome;
use crate::image::Image;

/// One row.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub file: String,
    pub title: String,
    pub size: u64,
    pub hash: String,
    /// Files of the title the sweep could have run.
    pub files_in_title: usize,
    pub media: String,
    pub machine: String,
    pub best: String,
    pub confidence: f32,
    pub band: String,
    pub choice: String,
    pub outcome: Outcome,
    pub evidence: String,
    pub tags: Vec<String>,
    pub first_trouble_frame: Option<u64>,
    pub first_trouble_s: Option<f64>,
    pub load_s: f64,
    pub play_s: f64,
    pub frames: u64,
    pub host_ms: u64,
    /// Host time from loading the file to the end of loading.
    pub load_host_ms: Option<u64>,
    /// Relative to the output directory, in `shots_at` order.
    pub shots: Vec<String>,
    /// Re-runs of a failure with one thing changed ("real signal: ok (...)").
    pub checks: Vec<String>,
}

impl Record {
    pub fn to_json(&self) -> Value {
        json!({
            "file": self.file, "title": self.title, "size": self.size, "hash": self.hash,
            "files_in_title": self.files_in_title, "media": self.media, "machine": self.machine,
            "best": self.best, "confidence": (self.confidence * 1000.0).round() / 1000.0, "band": self.band,
            "choice": self.choice, "outcome": self.outcome.id(), "evidence": self.evidence, "tags": self.tags,
            "first_trouble_frame": self.first_trouble_frame,
            "first_trouble_s": self.first_trouble_s.map(|s| (s * 10.0).round() / 10.0),
            "load_s": (self.load_s * 10.0).round() / 10.0, "play_s": (self.play_s * 10.0).round() / 10.0,
            "frames": self.frames, "host_ms": self.host_ms, "load_host_ms": self.load_host_ms, "shots": self.shots, "checks": self.checks,
        })
    }

    pub fn from_json(v: &Value) -> Option<Record> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let u = |k: &str| v.get(k).and_then(Value::as_u64);
        let f = |k: &str| v.get(k).and_then(Value::as_f64);
        Some(Record {
            file: s("file"),
            title: s("title"),
            size: u("size").unwrap_or(0),
            hash: s("hash"),
            files_in_title: u("files_in_title").unwrap_or(1) as usize,
            media: s("media"),
            machine: s("machine"),
            best: s("best"),
            confidence: f("confidence").unwrap_or(0.0) as f32,
            band: s("band"),
            choice: s("choice"),
            outcome: Outcome::from_id(v.get("outcome")?.as_str()?)?,
            evidence: s("evidence"),
            tags: v.get("tags").and_then(Value::as_array).map(|a| a.iter().filter_map(|t| t.as_str().map(String::from)).collect()).unwrap_or_default(),
            first_trouble_frame: u("first_trouble_frame"),
            first_trouble_s: f("first_trouble_s"),
            load_s: f("load_s").unwrap_or(0.0),
            play_s: f("play_s").unwrap_or(0.0),
            frames: u("frames").unwrap_or(0),
            host_ms: u("host_ms").unwrap_or(0),
            load_host_ms: u("load_host_ms"),
            shots: v.get("shots").and_then(Value::as_array).map(|a| a.iter().filter_map(|t| t.as_str().map(String::from)).collect()).unwrap_or_default(),
            checks: v.get("checks").and_then(Value::as_array).map(|a| a.iter().filter_map(|t| t.as_str().map(String::from)).collect()).unwrap_or_default(),
        })
    }
}

/// The rows of results.jsonl (the last row per file wins).
pub fn read_results(path: &Path) -> Vec<Record> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut by_file: BTreeMap<String, Record> = BTreeMap::new();
    for line in text.lines() {
        if let Ok(v) = serde_json::from_str::<Value>(line)
            && let Some(r) = Record::from_json(&v)
        {
            by_file.insert(r.file.clone(), r);
        }
    }
    by_file.into_values().collect()
}

fn tsv_field(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

pub const TSV_HEADER: &str = "file\ttitle\tsize\tmachine\tbest\tconfidence\tband\toutcome\tevidence\ttags\tfirst_trouble_frame\tfirst_trouble_s\tload_s\tplay_s\thost_ms\tshot_5s\tshot_20s\tshot_60s\tchecks";

pub fn write_tsv(records: &[Record], path: &Path) -> std::io::Result<()> {
    let mut out = String::from(TSV_HEADER);
    out.push('\n');
    for r in records {
        let shot = |i: usize| r.shots.get(i).cloned().unwrap_or_default();
        out += &format!(
            "{}\t{}\t{}\t{}\t{}\t{:.3}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.1}\t{:.1}\t{}\t{}\t{}\t{}\t{}\n",
            tsv_field(&r.file),
            tsv_field(&r.title),
            r.size,
            r.machine,
            r.best,
            r.confidence,
            r.band,
            r.outcome.id(),
            tsv_field(&r.evidence),
            r.tags.join(","),
            r.first_trouble_frame.map(|f| f.to_string()).unwrap_or_default(),
            r.first_trouble_s.map(|s| format!("{s:.1}")).unwrap_or_default(),
            r.load_s,
            r.play_s,
            r.host_ms,
            shot(0),
            shot(1),
            shot(2),
            tsv_field(&r.checks.join("; "))
        );
    }
    std::fs::write(path, out)
}

fn counts<'a>(records: impl Iterator<Item = &'a Record>) -> Value {
    let mut m: BTreeMap<&str, usize> = BTreeMap::new();
    for r in records {
        *m.entry(r.outcome.id()).or_default() += 1;
    }
    json!(m)
}

/// The JSON summary: counts overall, per machine, per band, per tag.
pub fn summary(records: &[Record], extra: Value) -> Value {
    let mut machines: BTreeMap<&str, Vec<&Record>> = BTreeMap::new();
    let mut bands: BTreeMap<&str, Vec<&Record>> = BTreeMap::new();
    let mut tags: BTreeMap<String, BTreeMap<&str, usize>> = BTreeMap::new();
    for r in records {
        machines.entry(&r.machine).or_default().push(r);
        bands.entry(&r.band).or_default().push(r);
        for t in &r.tags {
            *tags.entry(t.clone()).or_default().entry(r.outcome.id()).or_default() += 1;
        }
    }
    let host: u64 = records.iter().map(|r| r.host_ms).sum();
    json!({
        "swept": records.len(),
        "outcomes": counts(records.iter()),
        "by_machine": machines.iter().map(|(k, v)| (k.to_string(), counts(v.iter().copied()))).collect::<BTreeMap<_, _>>(),
        "by_band": bands.iter().map(|(k, v)| (k.to_string(), counts(v.iter().copied()))).collect::<BTreeMap<_, _>>(),
        "by_tag": tags,
        "host_seconds_total": host as f64 / 1000.0,
        "emulated_seconds_total": records.iter().map(|r| r.frames as f64 / 50.0).sum::<f64>().round(),
        "run": extra,
    })
}

// ------------------------------------------------------------ sheets

/// Badge colours (the word on the badge carries the meaning; the colour
/// only helps).
fn colour(o: Outcome) -> u32 {
    match o {
        Outcome::Ok => 0x1E6B1E,
        Outcome::Hang | Outcome::NeedsKey => 0x8A6A00,
        Outcome::LoadError => 0x1E4E8A,
        Outcome::Basic => 0x6A1E8A,
        Outcome::Reset | Outcome::Crash | Outcome::Panic => 0xA01E1E,
        Outcome::FileError => 0x505050,
    }
}

/// A small icon beside the word: a tick, a cross, a pause sign, a key...
fn icon(img: &mut Image, x: usize, y: usize, o: Outcome, c: u32) {
    let px = |img: &mut Image, dx: usize, dy: usize| img.fill_rect(x + dx, y + dy, 1, 1, c);
    match o {
        Outcome::Ok => {
            for (dx, dy) in [(0, 4), (1, 5), (2, 6), (3, 5), (4, 4), (5, 3), (6, 2), (7, 1)] {
                px(img, dx, dy);
                px(img, dx, dy + 1);
            }
        }
        Outcome::Crash | Outcome::Panic | Outcome::Reset => {
            for d in 0..8 {
                px(img, d, d);
                px(img, 7 - d, d);
            }
        }
        Outcome::Hang => {
            img.fill_rect(x + 1, y, 2, 8, c);
            img.fill_rect(x + 5, y, 2, 8, c);
        }
        Outcome::NeedsKey => {
            img.frame_rect(x, y, 8, 8, c);
            img.fill_rect(x + 3, y + 3, 2, 2, c);
        }
        Outcome::LoadError => {
            // A cassette: two reels.
            img.frame_rect(x, y + 1, 8, 6, c);
            img.fill_rect(x + 2, y + 3, 1, 2, c);
            img.fill_rect(x + 5, y + 3, 1, 2, c);
        }
        Outcome::Basic => {
            // A cursor block.
            img.fill_rect(x + 1, y, 6, 8, c);
        }
        Outcome::FileError => {
            img.fill_rect(x + 3, y, 2, 5, c);
            img.fill_rect(x + 3, y + 6, 2, 2, c);
        }
    }
}

pub const THUMB_W: usize = 176;
pub const THUMB_H: usize = 148;
const COLS: usize = 8;
const ROWS: usize = 6;

/// One cell of a contact sheet.
pub struct Cell {
    pub thumb: Image,
    pub outcome: Outcome,
    pub lines: [String; 2],
}

/// A page: a heading, a legend line, `COLS` x `ROWS` cells with a badge
/// (icon + word) on each thumbnail and two text lines under it.
pub fn sheet(cells: &[Cell], heading: &str) -> Image {
    let (cw, ch) = (THUMB_W + 6, THUMB_H + 2 + 16 + 8);
    let rows = cells.len().div_ceil(COLS).max(1);
    let top = 28;
    let mut img = Image::new(COLS * cw + 6, top + rows * ch + 4, 0x181818);
    img.text(6, 4, heading, 0xFFFFFF);
    img.text(6, 15, "Badges: OK, LOAD ERR, BASIC, RESET, CRASH, HANG, NEEDS KEY (stop the tape), FILE ERR, PANIC", 0xB0B0B0);
    for (i, c) in cells.iter().enumerate() {
        let (x, y) = (6 + (i % COLS) * cw, top + (i / COLS) * ch);
        img.blit(&c.thumb, x, y);
        let word = c.outcome.badge();
        let bw = 8 + 4 + word.len() * 8 + 4;
        let col = colour(c.outcome);
        img.fill_rect(x, y, bw, 12, col);
        img.frame_rect(x, y, bw, 12, 0x000000);
        icon(&mut img, x + 3, y + 2, c.outcome, 0xFFFFFF);
        img.text(x + 14, y + 2, word, 0xFFFFFF);
        for (j, l) in c.lines.iter().enumerate() {
            let s: String = l.chars().take(THUMB_W / 8).collect();
            img.text(x, y + THUMB_H + 2 + j * 8, &s, if j == 0 { 0xFFFFFF } else { 0xA0A0A0 });
        }
    }
    img
}

/// The thumbnail for a record (its last screenshot).
fn thumb(out: &Path, r: &Record) -> Image {
    r.shots
        .last()
        .and_then(|p| Image::load_png(&out.join(p)))
        .map(|i| i.resize_nearest(THUMB_W, THUMB_H))
        .unwrap_or_else(|| {
            let mut i = Image::new(THUMB_W, THUMB_H, 0x303030);
            i.text(40, 70, "no picture", 0xFFFFFF);
            i
        })
}

fn short(s: &str, n: usize) -> String {
    let s: String = s.chars().filter(|c| c.is_ascii()).collect();
    if s.len() <= n { s } else { format!("{}~", &s[..n - 1]) }
}

/// The sheets: flagged files first (by outcome, then title), then the ok
/// files on pages per first letter. Returns the files written.
pub fn write_sheets(records: &[Record], out: &Path, label: &str) -> std::io::Result<Vec<PathBuf>> {
    let dir = out.join("sheets");
    std::fs::create_dir_all(&dir)?;
    for e in std::fs::read_dir(&dir)?.flatten() {
        if e.path().extension().is_some_and(|x| x == "png") {
            std::fs::remove_file(e.path())?;
        }
    }
    let order = [
        Outcome::Panic,
        Outcome::Crash,
        Outcome::Reset,
        Outcome::Basic,
        Outcome::NeedsKey,
        Outcome::Hang,
        Outcome::LoadError,
        Outcome::FileError,
    ];
    let mut flagged: Vec<&Record> = records.iter().filter(|r| r.outcome.flagged()).collect();
    flagged.sort_by_key(|r| (order.iter().position(|o| *o == r.outcome).unwrap_or(99), r.title.to_lowercase()));
    let mut ok: BTreeMap<char, Vec<&Record>> = BTreeMap::new();
    for r in records.iter().filter(|r| !r.outcome.flagged()) {
        let c = r.title.chars().next().map(|c| c.to_ascii_uppercase()).filter(|c| c.is_ascii_uppercase()).unwrap_or('#');
        ok.entry(c).or_default().push(r);
    }
    let cell = |r: &Record| {
        let when = r.first_trouble_s.map(|s| format!(" @{s:.0}s")).unwrap_or_default();
        Cell {
            thumb: thumb(out, r),
            outcome: r.outcome,
            lines: [short(&r.title, 22), short(&format!("{} {}{when}", r.machine, r.evidence), 22)],
        }
    };
    let per = COLS * ROWS;
    let mut written = Vec::new();
    let pages = flagged.len().div_ceil(per);
    for (p, chunk) in flagged.chunks(per).enumerate() {
        let cells: Vec<Cell> = chunk.iter().map(|r| cell(r)).collect();
        let path = dir.join(format!("flagged-{:03}.png", p + 1));
        sheet(&cells, &format!("{label}: flagged, page {} of {pages} ({} files)", p + 1, flagged.len())).save_png(&path)?;
        written.push(path);
    }
    for (letter, mut rs) in ok {
        rs.sort_by_key(|r| r.title.to_lowercase());
        let pages = rs.len().div_ceil(per);
        for (p, chunk) in rs.chunks(per).enumerate() {
            let cells: Vec<Cell> = chunk.iter().map(|r| cell(r)).collect();
            let name = if letter == '#' { "0-9".to_string() } else { letter.to_string() };
            let path = dir.join(format!("ok-{name}-{:02}.png", p + 1));
            sheet(&cells, &format!("{label}: ok, {name}, page {} of {pages} ({} files)", p + 1, rs.len())).save_png(&path)?;
            written.push(path);
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip() {
        let r = Record {
            file: "A/A (1984)(B).tap".into(),
            title: "A (1984)(B)".into(),
            size: 1234,
            hash: "00ff".into(),
            files_in_title: 3,
            media: "tape".into(),
            machine: "48k".into(),
            best: "48k".into(),
            confidence: 0.93,
            band: "stay".into(),
            choice: "48K, 93 %".into(),
            outcome: Outcome::Hang,
            evidence: "screen still".into(),
            tags: vec!["busy".into()],
            first_trouble_frame: Some(500),
            first_trouble_s: Some(10.0),
            load_s: 3.5,
            play_s: 60.0,
            frames: 3500,
            host_ms: 120,
            load_host_ms: Some(40),
            shots: vec!["shots/a-5s.png".into()],
            checks: vec!["real signal: ok (x)".into()],
        };
        assert_eq!(Record::from_json(&r.to_json()), Some(r));
    }

    #[test]
    fn sheet_has_badges() {
        let cells: Vec<Cell> = Outcome::ALL
            .iter()
            .map(|&o| Cell { thumb: Image::new(THUMB_W, THUMB_H, 0x0000CD), outcome: o, lines: [o.id().into(), "x".into()] })
            .collect();
        let img = sheet(&cells, "test");
        assert_eq!(img.w, COLS * (THUMB_W + 6) + 6);
        // Each badge's word is drawn in white over its colour.
        let white = img.px.iter().filter(|&&p| p == 0xFFFFFF).count();
        assert!(white > 500);
    }
}
