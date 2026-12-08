//! Lessons inside the studio (U3): a chained series, each a data
//! directory under `crates/ferrite/lessons/<id>/` (embedded by build.rs;
//! adding a lesson is adding files):
//!
//! - `lesson.md`: TOML front matter between `+++` lines (`title`,
//!   `order`, `summary`, `open`: the file to open, `kit`, `[assets]` as a
//!   template's), then the text in markdown: what to type or change.
//! - `start/`: the project the learner starts from (`ferrite-game.toml`
//!   with `NAME` and `TITLE`, as a template's).
//! - `answer/`: the model answer: the files that differ from `start/`.
//! - `check.toml`: how the studio checks the learner's project. Each
//!   check has a `hint`, said in plain words when it fails:
//!   - `[[test]]`: a zx-unit test (crates/zx-unit/README.md): a routine
//!     or a BASIC SUB / FUNCTION called with given values;
//!   - `[[run]]`: the program run as a player would (see [`RunCheck`]);
//!   - `[[manifest]]`: keys of `ferrite-game.toml` that must be set;
//!   - `[[release]]`: the release build loads and runs on every model the
//!     manifest names (the Release button's check).
//!
//! The tests (`every_lesson_checks_its_answer`) check every lesson's
//! checks pass on its answer and fail on its starting code.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::project::MANIFEST;
use crate::templates::{self, Assets};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/lesson_files.rs"));
}

/// One lesson.
pub struct Lesson {
    /// The folder's name (`01-print`).
    pub id: &'static str,
    pub title: String,
    pub summary: String,
    pub order: u32,
    /// The file the studio opens when the lesson starts.
    pub open: String,
    pub kit: bool,
    pub assets: Assets,
    /// The text after the front matter (markdown).
    pub text: String,
    /// `check.toml`.
    pub check: &'static str,
}

impl Lesson {
    fn file(&self, path: &str) -> Option<&'static [u8]> {
        let full = format!("{}/{path}", self.id);
        embedded::LESSON_FILES.iter().find(|(p, _)| *p == full).map(|(_, d)| *d)
    }

    /// The project's files: `start/`, with `answer/`'s over them for the
    /// model answer.
    pub fn files(&self, answer: bool) -> Vec<(String, &'static [u8])> {
        let mut out: BTreeMap<String, &'static [u8]> = BTreeMap::new();
        let dirs: &[&str] = if answer { &["start", "answer"] } else { &["start"] };
        for d in dirs {
            let pre = format!("{}/{d}/", self.id);
            for (p, data) in embedded::LESSON_FILES {
                if let Some(rel) = p.strip_prefix(&pre) {
                    out.insert(rel.to_string(), data);
                }
            }
        }
        out.into_iter().collect()
    }

    /// The lesson after this one.
    pub fn next(&self) -> Option<&'static Lesson> {
        let all = all();
        all.iter().position(|l| l.id == self.id).and_then(|i| all.get(i + 1))
    }

    /// Its place in the series, from 1.
    pub fn number(&self) -> usize {
        all().iter().position(|l| l.id == self.id).map_or(0, |i| i + 1)
    }

    /// Where the learner's project for it goes by default.
    pub fn default_dir(&self) -> PathBuf {
        crate::project::games_dir().join("lessons").join(self.id)
    }
}

/// Every lesson, in order. A lesson whose files do not parse is left out
/// (the tests catch it).
pub fn all() -> &'static [Lesson] {
    static ALL: OnceLock<Vec<Lesson>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut v: Vec<Lesson> = embedded::LESSON_FILES
            .iter()
            .filter_map(|(p, data)| p.strip_suffix("/lesson.md").filter(|id| !id.contains('/')).map(|id| (id, *data)))
            .filter_map(|(id, data)| match parse(id, data) {
                Ok(l) => Some(l),
                Err(e) => {
                    log::warn!("lesson {id}: {e}");
                    None
                }
            })
            .collect();
        v.sort_by(|a, b| (a.order, a.id).cmp(&(b.order, b.id)));
        v
    })
}

pub fn find(id: &str) -> Option<&'static Lesson> {
    all().iter().find(|l| l.id == id)
}

fn parse(id: &'static str, data: &[u8]) -> Result<Lesson, String> {
    let text = std::str::from_utf8(data).map_err(|_| "lesson.md is not UTF-8".to_string())?;
    let rest = text.strip_prefix("+++\n").ok_or("lesson.md must start with +++ (the front matter)")?;
    let end = rest.find("\n+++\n").ok_or("the front matter has no closing +++")?;
    let front: toml::Table = toml::from_str(&rest[..end]).map_err(|e| format!("front matter: {e}"))?;
    let body = rest[end + 5..].trim_start_matches('\n').to_string();
    for k in front.keys() {
        if !["title", "summary", "order", "open", "kit", "assets"].contains(&k.as_str()) {
            return Err(format!("front matter: unknown key {k}"));
        }
    }
    let s = |k: &str| front.get(k).and_then(|v| v.as_str()).map(str::to_string);
    let check = embedded::LESSON_FILES
        .iter()
        .find(|(p, _)| *p == format!("{id}/check.toml"))
        .and_then(|(_, d)| std::str::from_utf8(d).ok())
        .ok_or("no check.toml")?;
    Ok(Lesson {
        id,
        title: s("title").ok_or("no title")?,
        summary: s("summary").unwrap_or_default(),
        order: front.get("order").and_then(|v| v.as_integer()).unwrap_or(999) as u32,
        open: s("open").unwrap_or_else(|| "main.bas".into()),
        kit: front.get("kit").and_then(|v| v.as_bool()).unwrap_or(false),
        assets: Assets::parse(front.get("assets"))?,
        text: body,
        check,
    })
}

/// Make the lesson's project in `dir` (made if needed, it must not hold
/// a project): the starting code, or the model answer. Returns the file
/// to open.
pub fn start(lesson: &Lesson, dir: &Path, answer: bool) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if dir.join(MANIFEST).exists() {
        return Err(format!("{} already has a project", dir.display()));
    }
    let files = lesson.files(answer);
    if lesson.kit {
        templates::copy_kit(dir)?;
    }
    let name: String = format!("lesson{}", lesson.number());
    for (path, data) in &files {
        let data: Vec<u8> = if path == MANIFEST {
            // The lesson's title unless the files give one; their model.
            let text = String::from_utf8_lossy(data);
            let m: toml::Table = toml::from_str(&text).map_err(|e| format!("{}/{MANIFEST}: {e}", lesson.id))?;
            let title = m.get("title").and_then(|t| t.as_str()).filter(|t| *t != "TITLE").unwrap_or(&lesson.title);
            let model = match m.get("model").and_then(|t| t.as_str()) {
                Some("128k") => zx_pack::Target::Spectrum128k,
                _ => zx_pack::Target::Spectrum48k,
            };
            templates::fix_manifest(&text, &name, title, model, lesson.kit).into_bytes()
        } else {
            data.to_vec()
        };
        templates::write(&dir.join(path), &data)?;
    }
    let read = |p: &str| files.iter().find(|(f, _)| f == p).map(|(_, d)| d.to_vec()).or_else(|| lesson.file(p).map(<[u8]>::to_vec));
    for (path, data) in lesson.assets.generate(&read)? {
        templates::write(&dir.join(path), &data)?;
    }
    Ok(dir.join(&lesson.open))
}

/// Put the starting code back (the learner's files that the lesson has
/// are replaced; others are left).
pub fn restart(lesson: &Lesson, dir: &Path) -> Result<PathBuf, String> {
    let _ = std::fs::remove_file(dir.join(MANIFEST));
    start(lesson, dir, false)
}

/// One check's outcome.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub name: String,
    pub passed: bool,
    /// What to do, in plain words (the check's hint), when it failed.
    pub hint: String,
    /// What the check saw (expected and got), for the curious.
    pub detail: Vec<String>,
}

/// The result of checking a lesson.
#[derive(Clone, Debug, Default)]
pub struct Verdict {
    /// The program did not build: the message (file:line: what).
    pub build_error: Option<String>,
    pub results: Vec<Outcome>,
}

impl Verdict {
    pub fn done(&self) -> bool {
        self.build_error.is_none() && !self.results.is_empty() && self.results.iter().all(|r| r.passed)
    }

    /// In plain words: "Done!" or what is wrong.
    #[cfg(test)]
    pub fn text(&self) -> String {
        if let Some(e) = &self.build_error {
            return format!("The program does not build yet:\n{e}");
        }
        if self.done() {
            return "Done! Every check passed.".into();
        }
        let mut s = String::new();
        for r in self.results.iter().filter(|r| !r.passed) {
            s.push_str(&format!("✗ {}: {}\n", r.name, r.hint));
        }
        s
    }
}

/// `[[run]]`: the program built, loaded and run as a player would; the
/// checks look at the machine after `frames` frames from the entry point.
///
/// ```toml
/// [[run]]
/// name = "HELLO is printed"
/// frames = 50                     # default 50
/// model = "128k"                  # default the project's
/// keys = ["P"]                    # Spectrum keys held for the whole run
/// joystick = "right fire"         # Kempston: right left down up fire
/// expect_text = { contains = "HELLO", row = 10 }   # or a string anywhere;
///                                                  # glyphs = "GLYPHS": in the Kit's font
/// expect_memory = [{ address = "x", min = 5, max = 200, size = 1 }]  # or value, mask
/// expect_pixels = [{ x = 128, y = 87 }]            # set (screen: y down from the top)
/// expect_attrs = [{ col = 0, row = 11, w = 32, h = 1, value = 0x08, mask = 0x38 }]
/// expect_sound = "beeper"         # or "ay": something was heard
/// expect_ay = [{ reg = 0, value = 254 }]           # AY registers at the end (or min, max)
/// expect_changes = "x"            # the variable is not the same at the end as at frame 1
/// hint = "..."
/// ```
#[derive(Clone, Debug, Default)]
pub struct RunCheck {
    pub frames: u32,
    pub model: Option<zx::Model>,
    pub keys: Vec<zx::Key>,
    pub joystick: u8,
    /// (text, row, the Kit's glyph planes' label for its font).
    pub text: Option<(String, Option<usize>, Option<String>)>,
    /// Read the 128K's second screen (bank 7) instead of the one shown.
    pub screen1: bool,
    pub memory: Vec<MemCheck>,
    pub pixels: Vec<(u8, u8, bool)>,
    pub attrs: Vec<(u8, u8, u8, u8, u8, u8)>,
    pub sound: Option<String>,
    /// AY registers: (register, check).
    pub ay: Vec<(u8, MemCheck)>,
    pub changes: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct MemCheck {
    pub address: String,
    pub size: u8,
    pub value: Option<i64>,
    pub mask: Option<i64>,
    pub min: Option<i64>,
    pub max: Option<i64>,
}

/// The text of a screen's bitmap in the fonts (cells matching none: `?`).
fn screen_text_of(bitmap: &[u8], fonts: &[Vec<u8>]) -> Vec<String> {
    let mut all = vec![zx_unit::ocr::rom_font().to_vec()];
    all.extend(fonts.iter().cloned());
    (0..24)
        .map(|row| {
            let s: String = (0..32)
                .map(|col| {
                    let cell = zx_unit::ocr::cell(bitmap, col, row);
                    if cell.iter().all(|&b| b == 0) {
                        return ' ';
                    }
                    all.iter()
                        .find_map(|f| (0..f.len() / 8).find(|&c| f[c * 8..c * 8 + 8] == cell).map(|c| (b' ' + c as u8) as char))
                        .unwrap_or('?')
                })
                .collect();
            s.trim_end().to_string()
        })
        .collect()
}

impl MemCheck {
    /// What is wrong with `v`, if anything.
    fn compare(&self, v: i64) -> Option<String> {
        let mv = self.mask.map_or(v, |k| v & k);
        let ok = self.value.is_none_or(|x| mv == self.mask.map_or(x, |k| x & k))
            && self.min.is_none_or(|x| v >= x)
            && self.max.is_none_or(|x| v <= x);
        if ok {
            return None;
        }
        let want = match (self.value, self.min, self.max) {
            (Some(x), _, _) => format!("{x}"),
            (_, Some(lo), Some(hi)) => format!("{lo} to {hi}"),
            (_, Some(lo), None) => format!("at least {lo}"),
            (_, None, Some(hi)) => format!("at most {hi}"),
            _ => "?".into(),
        };
        Some(format!("{} is {v}, expected {want}", self.address))
    }
}

fn int(v: &toml::Value) -> Option<i64> {
    match v {
        toml::Value::Integer(i) => Some(*i),
        toml::Value::String(s) => zx_unit::parse_number(s),
        _ => None,
    }
}

fn spectrum_key(name: &str) -> Result<zx::Key, String> {
    let n = name.trim().to_ascii_uppercase();
    Ok(match n.as_str() {
        "CAPS" => zx::Key::Caps,
        "SYM" | "SYMBOL" => zx::Key::Sym,
        "ENTER" => zx::Key::Enter,
        "SPACE" => zx::Key::Space,
        _ => crate::input::keyboard::ALL_KEYS
            .into_iter()
            .find(|k| n.len() == 1 && format!("{k:?}").trim_start_matches("N").eq_ignore_ascii_case(&n))
            .ok_or_else(|| format!("unknown key {name}"))?,
    })
}

impl RunCheck {
    fn parse(t: &toml::Table) -> Result<RunCheck, String> {
        const KEYS: &[&str] = &[
            "name", "hint", "frames", "model", "keys", "joystick", "expect_text", "expect_memory", "expect_pixels",
            "expect_attrs", "expect_sound", "expect_ay", "expect_changes",
        ];
        if let Some(k) = t.keys().find(|k| !KEYS.contains(&k.as_str())) {
            return Err(format!("[[run]]: unknown key {k} (valid: {})", KEYS.join(", ")));
        }
        let list = |k: &str| -> Vec<toml::Value> {
            match t.get(k) {
                Some(toml::Value::Array(a)) => a.clone(),
                Some(v) => vec![v.clone()],
                None => Vec::new(),
            }
        };
        let mut r = RunCheck { frames: t.get("frames").and_then(int).unwrap_or(50) as u32, ..Default::default() };
        if let Some(m) = t.get("model").and_then(|v| v.as_str()) {
            r.model = Some(match m {
                "48k" => zx::Model::Spectrum48k,
                "128k" => zx::Model::Spectrum128k,
                _ => return Err(format!("[[run]]: model {m}: 48k or 128k")),
            });
        }
        for k in list("keys") {
            r.keys.push(spectrum_key(k.as_str().ok_or("keys: names")?)?);
        }
        if let Some(j) = t.get("joystick").and_then(|v| v.as_str()) {
            for w in j.split_whitespace() {
                r.joystick |= match w {
                    "right" => 1,
                    "left" => 2,
                    "down" => 4,
                    "up" => 8,
                    "fire" => 16,
                    _ => return Err(format!("joystick: {w}?")),
                };
            }
        }
        r.text = match t.get("expect_text") {
            Some(toml::Value::String(s)) => Some((s.clone(), None, None)),
            Some(toml::Value::Table(x)) => Some((
                x.get("contains").and_then(|v| v.as_str()).ok_or("expect_text: contains")?.to_string(),
                x.get("row").and_then(int).map(|r| r as usize),
                x.get("glyphs").and_then(|v| v.as_str()).map(str::to_string),
            )),
            Some(_) => return Err("expect_text: a string or { contains, row, glyphs }".into()),
            None => None,
        };
        for m in list("expect_memory") {
            let m = m.as_table().ok_or("expect_memory: tables")?;
            r.memory.push(MemCheck {
                address: match m.get("address") {
                    Some(toml::Value::String(s)) => s.clone(),
                    Some(v) => int(v).ok_or("expect_memory: address")?.to_string(),
                    None => return Err("expect_memory: address".into()),
                },
                size: m.get("size").and_then(int).unwrap_or(1) as u8,
                value: m.get("value").and_then(int),
                mask: m.get("mask").and_then(int),
                min: m.get("min").and_then(int),
                max: m.get("max").and_then(int),
            });
        }
        for p in list("expect_pixels") {
            let p = p.as_table().ok_or("expect_pixels: tables")?;
            let x = p.get("x").and_then(int).ok_or("expect_pixels: x")?;
            let y = p.get("y").and_then(int).ok_or("expect_pixels: y")?;
            let set = p.get("set").and_then(|v| v.as_bool()).unwrap_or(true);
            if !(0..256).contains(&x) || !(0..192).contains(&y) {
                return Err(format!("expect_pixels: ({x}, {y}) is off the screen"));
            }
            r.pixels.push((x as u8, y as u8, set));
        }
        for a in list("expect_attrs") {
            let a = a.as_table().ok_or("expect_attrs: tables")?;
            let g = |k: &str, d: i64| a.get(k).and_then(int).unwrap_or(d) as u8;
            r.attrs.push((g("col", 0), g("row", 0), g("w", 1), g("h", 1), g("value", 0), g("mask", 0xFF)));
        }
        r.screen1 = t.get("expect_text").and_then(|x| x.get("screen")).and_then(int) == Some(1);
        r.sound = t.get("expect_sound").and_then(|v| v.as_str()).map(str::to_string);
        if let Some(s) = &r.sound
            && s != "beeper"
            && s != "ay"
        {
            return Err(format!("expect_sound: {s}: beeper or ay"));
        }
        for a in list("expect_ay") {
            let a = a.as_table().ok_or("expect_ay: tables")?;
            let reg = a.get("reg").and_then(int).filter(|r| (0..16).contains(r)).ok_or("expect_ay: reg 0-15")?;
            r.ay.push((
                reg as u8,
                MemCheck {
                    address: format!("AY register {reg}"),
                    size: 1,
                    value: a.get("value").and_then(int),
                    mask: a.get("mask").and_then(int),
                    min: a.get("min").and_then(int),
                    max: a.get("max").and_then(int),
                },
            ));
        }
        r.changes = list("expect_changes").iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
        Ok(r)
    }

    /// Run it: the failures, in words (empty when it passed).
    fn run(&self, tape: &[u8], entry: u16, model: zx::Model, symbols: &zx_unit::Symbols) -> Vec<String> {
        use zx_unit::Resolve;
        let model = self.model.unwrap_or(model);
        let mut m = Box::new(zx::Machine::new(model));
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        m.set_sample_rate(44100.0);
        if let Err(e) = m.load_file("lesson.tap", tape) {
            return vec![e];
        }
        m.set_breakpoints(&[entry]);
        if !(0..50 * 60).any(|_| m.run_frame().breakpoint && m.cpu().pc == entry) {
            return vec!["the program did not start (it never reached its entry point)".into()];
        }
        m.set_breakpoints(&[]);
        let mut samples = Vec::new();
        m.take_audio(&mut samples); // the loading's
        let addr = |a: &str| symbols.address(a).or_else(|e| symbols.address(&format!("_{a}")).map_err(|_| e));
        let read = |m: &zx::Machine, a: u16, size: u8| {
            if size == 2 { m.peek(a) as i64 | (m.peek(a.wrapping_add(1)) as i64) << 8 } else { m.peek(a) as i64 }
        };
        for k in &self.keys {
            m.key(*k, true);
        }
        if self.joystick != 0 {
            m.joystick(zx::JoystickKind::Kempston, self.joystick);
        }
        let mut failures = Vec::new();
        let mut first: Vec<Option<i64>> = Vec::new();
        let (mut beeper, mut ay) = (false, false);
        for f in 0..self.frames.max(1) {
            m.run_frame();
            samples.clear();
            m.take_audio(&mut samples);
            // A tone: the level swings across its middle again and again
            // (a click or a level change once is not a sound).
            if let Some((lo, hi)) = samples.iter().fold(None, |acc: Option<(f32, f32)>, s| {
                Some(acc.map_or((*s, *s), |(lo, hi)| (lo.min(*s), hi.max(*s))))
            }) && hi - lo > 0.05
            {
                let mid = (lo + hi) / 2.0;
                let crossings = samples.windows(2).filter(|w| (w[0] < mid) != (w[1] < mid)).count();
                if crossings >= 8 {
                    beeper = true;
                }
            }
            if let Some(r) = m.ay_registers() {
                // A channel with its tone or noise on and a volume.
                for c in 0..3 {
                    if r[8 + c] & 0x1F != 0 && (r[7] >> c & 1 == 0 || r[7] >> (c + 3) & 1 == 0) {
                        ay = true;
                    }
                }
            }
            if f == 0 {
                first = self.changes.iter().map(|v| addr(v).ok().map(|a| read(&m, a, 1))).collect();
            }
        }
        if let Some((text, row, glyphs)) = &self.text {
            let fonts: Vec<Vec<u8>> = glyphs.iter().filter_map(|g| addr(g).ok()).map(|a| zx_unit::ocr::glyph_planes(&m, a)).collect();
            let lines = if self.screen1 {
                screen_text_of(&m.ram_bank(7)[..6144], &fonts)
            } else {
                zx_unit::ocr::screen_text_with(&m, &fonts)
            };
            let found = match row {
                Some(r) => lines.get(*r).is_some_and(|l| l.contains(text.as_str())),
                None => lines.iter().any(|l| l.contains(text.as_str())),
            };
            if !found {
                let at = row.map(|r| format!(" on row {r}")).unwrap_or_default();
                let shown: Vec<&str> = lines.iter().map(|l| l.trim_end()).filter(|l| !l.is_empty()).take(4).collect();
                failures.push(format!("expected \"{text}\"{at}; the screen shows {shown:?}"));
            }
        }
        for c in &self.memory {
            let a = match addr(&c.address) {
                Ok(a) => a,
                Err(e) => {
                    failures.push(format!("{}: {e}", c.address));
                    continue;
                }
            };
            if let Some(f) = c.compare(read(&m, a, c.size)) {
                failures.push(f);
            }
        }
        let regs = m.ay_registers();
        for (reg, c) in &self.ay {
            match regs {
                Some(r) => failures.extend(c.compare(r[*reg as usize] as i64)),
                None => failures.push("this machine has no AY chip: set model = \"128k\" in ferrite-game.toml".into()),
            }
        }
        for &(x, y, set) in &self.pixels {
            let a = 0x4000u16 | ((y as u16 & 0xC0) << 5) | ((y as u16 & 7) << 8) | ((y as u16 & 0x38) << 2) | (x as u16 >> 3);
            let on = m.peek(a) & (0x80 >> (x & 7)) != 0;
            if on != set {
                failures.push(format!("the pixel at x {x}, y {y} (from the top) is {}", if on { "set" } else { "not set" }));
            }
        }
        for &(col, row, w, h, value, mask) in &self.attrs {
            let mut bad = 0;
            let mut example = None;
            for r in row..row.saturating_add(h).min(24) {
                for c in col..col.saturating_add(w).min(32) {
                    let v = m.peek(0x5800 + r as u16 * 32 + c as u16);
                    if v & mask != value & mask {
                        bad += 1;
                        example.get_or_insert((c, r, v));
                    }
                }
            }
            if let Some((c, r, v)) = example {
                failures.push(format!(
                    "{bad} cell(s) have other colours: column {c}, row {r} is ink {} paper {}{}",
                    v & 7,
                    v >> 3 & 7,
                    if v & 0x40 != 0 { " bright" } else { "" }
                ));
            }
        }
        match self.sound.as_deref() {
            Some("beeper") if !beeper => failures.push("nothing was heard from the beeper".into()),
            Some("ay") if !ay => failures.push("the AY chip played nothing (no channel with a volume and its tone on)".into()),
            _ => {}
        }
        for (v, was) in self.changes.iter().zip(first) {
            match (addr(v), was) {
                (Ok(a), Some(was)) if read(&m, a, 1) == was => failures.push(format!("{v} stayed {was}")),
                (Err(e), _) => failures.push(format!("{v}: {e}")),
                _ => {}
            }
        }
        failures
    }
}

/// Check the learner's project in `dir` against the lesson.
pub fn check(lesson: &Lesson, dir: &Path) -> Verdict {
    let mut v = Verdict::default();
    let doc: toml::Table = match toml::from_str(lesson.check) {
        Ok(d) => d,
        Err(e) => {
            v.build_error = Some(format!("the lesson's check.toml: {e}"));
            return v;
        }
    };
    let project = zx_unit::DirProject::new(dir);
    let program = match zx_unit::Program::build(&project) {
        Ok(p) => p,
        Err(f) => {
            let mut s = f.message.clone();
            for e in f.errors.iter().take(5) {
                s.push_str(&format!("\n{}:{}: {}", e.file, e.line, e.message));
            }
            v.build_error = Some(s);
            return v;
        }
    };
    let tables = |k: &str| -> Vec<toml::Table> {
        doc.get(k).and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|t| t.as_table().cloned()).collect()).unwrap_or_default()
    };
    let name_hint = |t: &toml::Table, kind: &str, n: usize| {
        (
            t.get("name").and_then(|v| v.as_str()).map_or_else(|| format!("{kind} {}", n + 1), str::to_string),
            t.get("hint").and_then(|v| v.as_str()).unwrap_or("not yet").to_string(),
        )
    };
    // zx-unit tests: the hints taken out, the rest as a test file.
    let tests = tables("test");
    if !tests.is_empty() {
        let mut unit = toml::Table::new();
        for k in ["model", "setup"] {
            if let Some(x) = doc.get(k) {
                unit.insert(k.into(), x.clone());
            }
        }
        let mut hints = Vec::new();
        let list: Vec<toml::Value> = tests
            .iter()
            .enumerate()
            .map(|(n, t)| {
                let mut t = t.clone();
                hints.push(name_hint(&t, "test", n));
                t.remove("hint");
                t.insert("name".into(), hints[n].0.clone().into());
                toml::Value::Table(t)
            })
            .collect();
        unit.insert("test".into(), toml::Value::Array(list));
        let text = toml::to_string(&unit).unwrap_or_default();
        let file = zx_unit::spec::parse("check.toml", &text);
        let report = zx_unit::run_files(&program, &[file], None, &zx_unit::Options::default());
        for (name, hint) in hints {
            let r = report.results.iter().find(|r| r.name == name);
            v.results.push(Outcome {
                passed: r.is_some_and(|r| r.passed),
                detail: r.map_or_else(|| vec!["the test did not run".into()], |r| r.failures.clone()),
                name,
                hint,
            });
        }
        // A file-level error (a bad check.toml).
        let extra: Vec<&zx_unit::TestResult> =
            report.results.iter().filter(|r| !r.passed && !v.results.iter().any(|o| o.name == r.name)).collect();
        for r in extra {
            v.results.push(Outcome { name: r.name.clone(), passed: false, hint: "the lesson's check is broken".into(), detail: r.failures.clone() });
        }
    }
    let runs = tables("run");
    if !runs.is_empty() {
        let built = program.project.as_ref();
        let tape = built.and_then(|b| b.output.files.iter().find(|f| f.name.ends_with(".tap"))).map(|f| f.data.clone());
        for (n, t) in runs.iter().enumerate() {
            let (name, hint) = name_hint(t, "run", n);
            let detail = match (RunCheck::parse(t), &tape, program.entry) {
                (Err(e), _, _) => vec![format!("the lesson's check is broken: {e}")],
                (_, None, _) => vec!["no tape was built".into()],
                (_, _, None) => vec!["the program has no entry point".into()],
                (Ok(c), Some(tape), Some(entry)) => c.run(tape, entry, program.model, &program.symbols),
            };
            v.results.push(Outcome { name, passed: detail.is_empty(), hint, detail });
        }
    }
    let manifest = std::fs::read_to_string(dir.join(MANIFEST)).ok().and_then(|t| toml::from_str::<toml::Table>(&t).ok());
    for (n, t) in tables("manifest").iter().enumerate() {
        let (name, hint) = name_hint(t, "manifest", n);
        let mut detail = Vec::new();
        for key in t.get("set").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|k| k.as_str()) {
            let val = manifest.as_ref().and_then(|m| m.get(key));
            let empty = match val {
                None => true,
                Some(toml::Value::String(s)) => s.trim().is_empty() || s == "TITLE" || s == &lesson.title,
                Some(toml::Value::Array(a)) => a.is_empty(),
                _ => false,
            };
            if empty {
                detail.push(format!("{key} is not set in {MANIFEST}"));
            }
        }
        v.results.push(Outcome { name, passed: detail.is_empty(), hint, detail });
    }
    for (n, t) in tables("release").iter().enumerate() {
        let (name, hint) = name_hint(t, "release", n);
        let mut detail = release_check(dir).err().into_iter().collect::<Vec<_>>();
        // `made = true`: the Release button was pressed (a release folder
        // with a tape in it).
        if t.get("made").and_then(|m| m.as_bool()) == Some(true) && !released(dir) {
            detail.push("no release yet: release/ has no folder with a tape".into());
        }
        v.results.push(Outcome { name, passed: detail.is_empty(), hint, detail });
    }
    v
}

/// A release was made: `release/<date>/` holds a tape.
fn released(dir: &Path) -> bool {
    std::fs::read_dir(dir.join("release")).into_iter().flatten().flatten().any(|e| {
        std::fs::read_dir(e.path())
            .into_iter()
            .flatten()
            .flatten()
            .any(|f| f.file_name().to_str().is_some_and(|n| n.ends_with(".tap") || n.ends_with(".tzx")))
    })
}

/// What the Release button checks before it writes: the release build
/// (turbo and all) loads and runs on every model the manifest names.
fn release_check(dir: &Path) -> Result<(), String> {
    let p = crate::project::Project::open(dir)?;
    let b = p.build().map_err(|f| f.message)?;
    let entry = b.image.entry.ok_or("no entry point")?;
    let tap = format!("{}.tap", p.manifest.output_name());
    let data = b.project.output.file(&tap).ok_or("no tape")?;
    let mut models: Vec<zx::Model> = p.manifest.machines().iter().filter_map(|m| zx::Model::from_id(m.id())).collect();
    models.dedup();
    for m in models {
        crate::release::boot(&tap, data, m, entry, 50 * 60, None)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ferrite-lessons-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// Every lesson parses; there are 8-12, in a chain.
    #[test]
    fn lessons_parse() {
        let n = embedded::LESSON_FILES.iter().filter(|(p, _)| p.ends_with("/lesson.md") && p.matches('/').count() == 1).count();
        assert_eq!(all().len(), n, "a lesson did not parse (see the log)");
        assert!((8..=12).contains(&n), "{n} lessons");
        for l in all() {
            assert!(l.files(false).iter().any(|(p, _)| p == MANIFEST), "{}: no start/{MANIFEST}", l.id);
            assert!(l.files(false).iter().any(|(p, _)| *p == l.open), "{}: no start/{}", l.id, l.open);
            assert!(!l.text.trim().is_empty(), "{}: no text", l.id);
        }
    }

    /// U3: every lesson's check passes on its model answer and fails on
    /// its starting code (saying what is wrong).
    #[test]
    fn every_lesson_checks_its_answer() {
        let root = temp("all");
        let mut problems = Vec::new();
        for l in all() {
            let a = root.join(format!("{}-answer", l.id));
            let s = root.join(format!("{}-start", l.id));
            start(l, &a, true).unwrap();
            start(l, &s, false).unwrap();
            // A lesson about the Release button: press it on the answer.
            if l.check.contains("made = true") {
                let p = crate::project::Project::open(&a).unwrap();
                let o = crate::ui::release::options(&crate::config::Config::default(), p.manifest.wav);
                crate::release::release(&p, &o, &|_| {}).unwrap();
            }
            let va = check(l, &a);
            if !va.done() {
                problems.push(format!("{}: the answer fails: {}\n{:#?}", l.id, va.text(), va.results));
            }
            if std::env::var("FERRITE_LESSON_DEBUG").is_ok() {
                eprintln!("{}: answer {:#?}", l.id, va);
            }
            let vs = check(l, &s);
            if vs.done() {
                problems.push(format!("{}: the starting code passes", l.id));
            } else if vs.text().trim().is_empty() {
                problems.push(format!("{}: the starting code fails without words", l.id));
            }
        }
        let _ = std::fs::remove_dir_all(&root);
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}
