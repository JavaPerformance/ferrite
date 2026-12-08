//! A plain-text form of [`Song`]: one line per pattern row, sample tick
//! and setting, so that songs diff and merge well in version control.
//! Lossless: `from_text(&to_text(&song)) == song` for every valid song.
//!
//! ```text
//! ; whole-line comments start with ; or #, other lines may end with ; comment
//! [song]
//! title = Demo
//! author = Me
//! version = 6            ; Pro Tracker 3.x digit
//! header = vortex        ; optional: "Vortex Tracker II" header (version 6)
//! tone_table = 2
//! speed = 6
//! order = 0 1 1 2
//! loop = 1
//!
//! [ornament 1]
//! loop = 0
//! offsets = 0 4 7
//!
//! [sample 1]
//! loop = 2
//! TnE +0000_ +00_ F_      ; one line per tick
//!
//! [pattern 0]
//! ....|..|A-4 1.1F ....|--- .... ....|R-- .... B006
//! ```
//!
//! Sample tick: mixer letters (upper case = on) for tone, noise and
//! envelope; tone offset (signed hex) and `^` to accumulate (`_` not);
//! noise / envelope offset (signed hex, -10..+0F) and `^`/`_`; amplitude
//! (hex) and volume slide `+`, `-` or `_`.
//!
//! Pattern row: envelope period (hex, `....` = 0), noise (hex, `..` =
//! none), then per channel: note (`C-4`, `C#4`, `---` none, `R--` off), a
//! four-character group of sample (1-9, A-V), envelope (1-E shape, F off, G
//! shape 15, `h`-`v` shape 1-15 written with the channel's envelope left
//! off), ornament (0-F) and volume (1-F), `.` where not set, and the
//! effect `CDPP` (command, delay, parameter, hex) or `....`:
//!
//! | Effect | Text |
//! |---|---|
//! | glissando +p / -p | `1dpp` / `2dpp` |
//! | portamento | `3dpp` |
//! | sample offset, ornament offset | `40pp`, `50pp` |
//! | on/off (on x, off y frames) | `60xy` |
//! | envelope slide +p / -p | `9dpp` / `Adpp` |
//! | speed | `B0pp` |
//!
//! Values that do not fit (delay > F, step > FF) use a long form instead:
//! `{gliss 20 -300}`, `{porta 20 5}`, `{onoff 20 30}`, `{envslide 20 300}`,
//! `{soffset n}`, `{ooffset n}`, `{speed n}` (decimal).

use std::fmt::Write as _;

use crate::model::*;

/// A parse error with its 1-based line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for TextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for TextError {}

const SAMPLE_DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV";

/// The text form of `song`.
pub fn to_text(song: &Song) -> String {
    let mut s = String::new();
    s.push_str("; zx-music song\n[song]\n");
    let _ = writeln!(s, "title = {}", song.title);
    let _ = writeln!(s, "author = {}", song.author);
    let _ = writeln!(s, "version = {}", song.version);
    if song.vortex_header {
        s.push_str("header = vortex\n");
    }
    let _ = writeln!(s, "tone_table = {}", song.tone_table);
    let _ = writeln!(s, "speed = {}", song.speed);
    let order: Vec<String> = song.order.iter().map(|p| p.to_string()).collect();
    let _ = writeln!(s, "order = {}", order.join(" "));
    let _ = writeln!(s, "loop = {}", song.loop_position);
    for (i, o) in song.ornaments.iter().enumerate() {
        let Some(o) = o else { continue };
        let _ = writeln!(s, "\n[ornament {i}]\nloop = {}", o.loop_start);
        let v: Vec<String> = o.offsets.iter().map(|x| x.to_string()).collect();
        let _ = writeln!(s, "offsets = {}", v.join(" "));
    }
    for (i, smp) in song.samples.iter().enumerate() {
        let Some(smp) = smp else { continue };
        let _ = writeln!(s, "\n[sample {i}]\nloop = {}", smp.loop_start);
        for t in &smp.ticks {
            s.push_str(&tick_text(t));
            s.push('\n');
        }
    }
    for (i, p) in song.patterns.iter().enumerate() {
        let _ = writeln!(s, "\n[pattern {i}]");
        for r in &p.rows {
            s.push_str(&row_text(r));
            s.push('\n');
        }
    }
    s
}

fn signed_hex(v: i32, digits: usize) -> String {
    format!("{}{:0w$X}", if v < 0 { '-' } else { '+' }, v.unsigned_abs(), w = digits)
}

fn tick_text(t: &SampleTick) -> String {
    let flag = |on: bool, c: char| if on { c } else { c.to_ascii_lowercase() };
    format!(
        "{}{}{} {}{} {}{} {:X}{}",
        flag(t.tone_on, 'T'),
        flag(t.noise_on, 'N'),
        flag(t.envelope_on, 'E'),
        signed_hex(t.tone as i32, 4),
        if t.tone_accumulate { '^' } else { '_' },
        signed_hex(t.offset as i32, 2),
        if t.offset_accumulate { '^' } else { '_' },
        t.volume,
        match t.volume_slide {
            VolumeSlide::None => '_',
            VolumeSlide::Up => '+',
            VolumeSlide::Down => '-',
        }
    )
}

/// One pattern row as text.
pub fn row_text(r: &Row) -> String {
    let mut s = String::new();
    if r.envelope_period == 0 {
        s.push_str("....");
    } else {
        let _ = write!(s, "{:04X}", r.envelope_period);
    }
    s.push('|');
    match r.noise {
        Some(n) => {
            let _ = write!(s, "{n:02X}");
        }
        None => s.push_str(".."),
    }
    for c in &r.cells {
        s.push('|');
        s.push_str(&cell_text(c));
    }
    s
}

fn cell_text(c: &Cell) -> String {
    let note = match c.note {
        Note::Empty => "---".to_string(),
        Note::Off => "R--".to_string(),
        Note::On(n) => note_name(n),
    };
    let hex = |v: Option<u8>| v.map_or('.', |v| SAMPLE_DIGITS[v as usize & 31] as char);
    let env = match c.envelope {
        None => '.',
        Some(EnvelopeCmd::Off) => 'F',
        Some(EnvelopeCmd::Shape(15)) => 'G',
        Some(EnvelopeCmd::Shape(x)) => SAMPLE_DIGITS[x as usize & 15] as char,
        Some(EnvelopeCmd::ShapeOnly(x)) => (b'g' + (x & 15)) as char,
    };
    format!("{note} {}{env}{}{} {}", hex(c.sample), hex(c.ornament), hex(c.volume), effect_text(c.effect))
}

fn effect_text(e: Option<Effect>) -> String {
    let Some(e) = e else { return "....".into() };
    let short = |c: char, d: u8, p: u32| (d <= 15 && p <= 255).then(|| format!("{c}{d:X}{p:02X}"));
    let s = match e {
        Effect::Glissando { delay, step } => short(if step < 0 { '2' } else { '1' }, delay, step.unsigned_abs() as u32),
        Effect::Portamento { delay, step } => short('3', delay, step as u32),
        Effect::SampleOffset(n) => short('4', 0, n as u32),
        Effect::OrnamentOffset(n) => short('5', 0, n as u32),
        Effect::OnOff { on, off } => (on <= 15 && off <= 15).then(|| format!("60{on:X}{off:X}")),
        Effect::EnvelopeSlide { delay, step } => short(if step < 0 { 'A' } else { '9' }, delay, step.unsigned_abs() as u32),
        Effect::Speed(n) => short('B', 0, n as u32),
    };
    s.unwrap_or_else(|| match e {
        Effect::Glissando { delay, step } => format!("{{gliss {delay} {step}}}"),
        Effect::Portamento { delay, step } => format!("{{porta {delay} {step}}}"),
        Effect::SampleOffset(n) => format!("{{soffset {n}}}"),
        Effect::OrnamentOffset(n) => format!("{{ooffset {n}}}"),
        Effect::OnOff { on, off } => format!("{{onoff {on} {off}}}"),
        Effect::EnvelopeSlide { delay, step } => format!("{{envslide {delay} {step}}}"),
        Effect::Speed(n) => format!("{{speed {n}}}"),
    })
}

enum Section {
    None,
    Song,
    Ornament(usize),
    Sample(usize),
    Pattern(usize),
}

/// Parse the text form. The result is checked with [`Song::validate`].
pub fn from_text(text: &str) -> Result<Song, TextError> {
    let mut song = Song { patterns: Vec::new(), order: Vec::new(), ..Song::default() };
    let mut sec = Section::None;
    let mut patterns: Vec<Option<Pattern>> = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line_no = i + 1;
        let err = |m: String| TextError { line: line_no, message: m };
        let t = raw.trim();
        if t.is_empty() || t.starts_with(';') || t.starts_with('#') {
            continue;
        }
        // Title and author are taken verbatim; elsewhere `;` starts a comment.
        let verbatim = matches!(sec, Section::Song) && key_value(t).is_some_and(|(k, _)| k == "title" || k == "author");
        let t = if verbatim { t } else { strip_comment(t).trim() };
        if t.is_empty() {
            continue;
        }
        if t.starts_with('[') {
            let inner = t.strip_prefix('[').and_then(|x| x.strip_suffix(']')).ok_or_else(|| err("bad section header".into()))?;
            let mut it = inner.split_whitespace();
            let kind = it.next().unwrap_or("");
            let num = |it: &mut std::str::SplitWhitespace| -> Result<usize, TextError> {
                it.next().and_then(|n| n.parse().ok()).ok_or_else(|| err(format!("[{kind}] needs a number")))
            };
            sec = match kind {
                "song" => Section::Song,
                "ornament" => {
                    let n = num(&mut it)?;
                    if n > 15 {
                        return Err(err("ornament numbers are 0-15".into()));
                    }
                    song.ornaments[n] = Some(Ornament { loop_start: 0, offsets: Vec::new() });
                    Section::Ornament(n)
                }
                "sample" => {
                    let n = num(&mut it)?;
                    if n == 0 || n > 31 {
                        return Err(err("sample numbers are 1-31".into()));
                    }
                    song.samples[n] = Some(Sample { loop_start: 0, ticks: Vec::new() });
                    Section::Sample(n)
                }
                "pattern" => {
                    let n = num(&mut it)?;
                    if n > MAX_PATTERN {
                        return Err(err(format!("pattern numbers are 0-{MAX_PATTERN}")));
                    }
                    if patterns.len() <= n {
                        patterns.resize(n + 1, None);
                    }
                    patterns[n] = Some(Pattern::default());
                    Section::Pattern(n)
                }
                _ => return Err(err(format!("unknown section [{kind}]"))),
            };
            continue;
        }
        match sec {
            Section::None => return Err(err("text before the first [section]".into())),
            Section::Song => {
                let (k, v) = key_value(t).ok_or_else(|| err("expected key = value".into()))?;
                let num = |v: &str| v.parse::<u8>().map_err(|_| err(format!("{k}: bad number {v:?}")));
                match k {
                    "title" => song.title = v.to_string(),
                    "author" => song.author = v.to_string(),
                    "version" => song.version = num(v)?,
                    "header" => song.vortex_header = v == "vortex",
                    "tone_table" => song.tone_table = num(v)?,
                    "speed" => song.speed = num(v)?,
                    "loop" => song.loop_position = num(v)?,
                    "order" => song.order = v.split_whitespace().map(num).collect::<Result<_, _>>()?,
                    _ => return Err(err(format!("unknown setting {k:?}"))),
                }
            }
            Section::Ornament(n) => {
                let (k, v) = key_value(t).ok_or_else(|| err("expected loop = or offsets =".into()))?;
                let o = song.ornaments[n].as_mut().unwrap();
                match k {
                    "loop" => o.loop_start = v.parse().map_err(|_| err("bad loop".into()))?,
                    "offsets" => {
                        o.offsets = v.split_whitespace().map(|x| x.parse::<i8>()).collect::<Result<_, _>>().map_err(|_| err("bad offset".into()))?
                    }
                    _ => return Err(err(format!("unknown ornament setting {k:?}"))),
                }
            }
            Section::Sample(n) => {
                let smp = song.samples[n].as_mut().unwrap();
                if let Some((k, v)) = key_value(t) {
                    if k != "loop" {
                        return Err(err(format!("unknown sample setting {k:?}")));
                    }
                    smp.loop_start = v.parse().map_err(|_| err("bad loop".into()))?;
                } else {
                    smp.ticks.push(parse_tick(t).ok_or_else(|| err(format!("bad sample tick {t:?}")))?);
                }
            }
            Section::Pattern(n) => {
                let row = parse_row(t).map_err(err)?;
                patterns[n].as_mut().unwrap().rows.push(row);
            }
        }
    }
    song.patterns = patterns.into_iter().map(Option::unwrap_or_default).collect();
    if let Some(e) = song.validate().into_iter().next() {
        return Err(TextError { line: 0, message: e.message });
    }
    Ok(song)
}

fn strip_comment(line: &str) -> &str {
    match line.find(';') {
        Some(i) => &line[..i],
        None => line,
    }
}

fn key_value(t: &str) -> Option<(&str, &str)> {
    let (k, v) = t.split_once('=')?;
    let k = k.trim();
    (!k.is_empty() && !k.contains(' ')).then(|| (k, v.trim()))
}

fn parse_signed_hex(s: &str) -> Option<i32> {
    let (neg, d) = match s.as_bytes().first()? {
        b'+' => (false, &s[1..]),
        b'-' => (true, &s[1..]),
        _ => (false, s),
    };
    let v = i32::from_str_radix(d, 16).ok()?;
    Some(if neg { -v } else { v })
}

fn parse_tick(t: &str) -> Option<SampleTick> {
    let f: Vec<&str> = t.split_whitespace().collect();
    if f.len() != 4 || f[0].len() != 3 {
        return None;
    }
    let m = f[0].as_bytes();
    let flag = |c: u8, up: u8| match c {
        x if x == up => Some(true),
        x if x == up.to_ascii_lowercase() => Some(false),
        _ => None,
    };
    let acc = |s: &str| -> Option<(i32, bool)> {
        let (v, a) = s.split_at(s.len().checked_sub(1)?);
        let a = match a {
            "^" => true,
            "_" => false,
            _ => return None,
        };
        Some((parse_signed_hex(v)?, a))
    };
    let (tone, tone_acc) = acc(f[1])?;
    let (offset, off_acc) = acc(f[2])?;
    let (vol, slide) = f[3].split_at(f[3].len().checked_sub(1)?);
    Some(SampleTick {
        tone_on: flag(m[0], b'T')?,
        noise_on: flag(m[1], b'N')?,
        envelope_on: flag(m[2], b'E')?,
        tone: i16::try_from(tone).ok()?,
        tone_accumulate: tone_acc,
        offset: i8::try_from(offset).ok().filter(|o| (-16..=15).contains(o))?,
        offset_accumulate: off_acc,
        volume: u8::from_str_radix(vol, 16).ok().filter(|&v| v <= 15)?,
        volume_slide: match slide {
            "_" => VolumeSlide::None,
            "+" => VolumeSlide::Up,
            "-" => VolumeSlide::Down,
            _ => return None,
        },
    })
}

/// Parse one pattern row (the format of [`row_text`]).
pub fn parse_row(t: &str) -> Result<Row, String> {
    let f: Vec<&str> = t.split('|').collect();
    if f.len() != 5 {
        return Err("a row has envelope|noise|A|B|C".into());
    }
    let mut row = Row::default();
    let p = f[0].trim();
    if p != "...." {
        row.envelope_period = u16::from_str_radix(p, 16).map_err(|_| format!("bad envelope period {p:?}"))?;
    }
    let n = f[1].trim();
    if n != ".." {
        row.noise = Some(u8::from_str_radix(n, 16).map_err(|_| format!("bad noise {n:?}"))?);
    }
    for c in 0..3 {
        row.cells[c] = parse_cell(f[2 + c].trim()).map_err(|m| format!("channel {}: {m}", (b'A' + c as u8) as char))?;
    }
    Ok(row)
}

fn parse_cell(t: &str) -> Result<Cell, String> {
    let mut it = t.splitn(3, ' ');
    let note = it.next().unwrap_or("");
    let group = it.next().ok_or("missing sample/envelope/ornament/volume group")?;
    let effect = it.next().ok_or("missing effect")?.trim();
    let mut cell = Cell {
        note: match note {
            "---" => Note::Empty,
            "R--" => Note::Off,
            _ if note.len() == 3 => {
                let oct = note[2..].parse::<u8>().map_err(|_| format!("bad note {note:?}"))?;
                Note::On(note_number(&note[..2], oct).ok_or(format!("bad note {note:?}"))?)
            }
            _ => return Err(format!("bad note {note:?}")),
        },
        ..Cell::default()
    };
    let g = group.as_bytes();
    if g.len() != 4 {
        return Err(format!("bad group {group:?}"));
    }
    let digit = |c: u8, max: u8| -> Result<Option<u8>, String> {
        if c == b'.' {
            return Ok(None);
        }
        let v = SAMPLE_DIGITS.iter().position(|&d| d == c.to_ascii_uppercase()).ok_or(format!("bad digit {:?}", c as char))? as u8;
        if v > max {
            return Err(format!("{:?} out of range", c as char));
        }
        Ok(Some(v))
    };
    cell.sample = digit(g[0], 31)?;
    cell.envelope = match g[1] {
        b'.' => None,
        b'F' | b'f' => Some(EnvelopeCmd::Off),
        b'G' => Some(EnvelopeCmd::Shape(15)),
        c @ b'h'..=b'v' => Some(EnvelopeCmd::ShapeOnly(c - b'g')),
        c => Some(EnvelopeCmd::Shape(digit(c, 14)?.unwrap())),
    };
    cell.ornament = digit(g[2], 15)?;
    cell.volume = digit(g[3], 15)?;
    cell.effect = parse_effect(effect)?;
    Ok(cell)
}

fn parse_effect(t: &str) -> Result<Option<Effect>, String> {
    if t == "...." {
        return Ok(None);
    }
    if let Some(inner) = t.strip_prefix('{').and_then(|x| x.strip_suffix('}')) {
        let f: Vec<&str> = inner.split_whitespace().collect();
        let n = |i: usize| -> Result<i64, String> { f.get(i).and_then(|x| x.parse().ok()).ok_or(format!("bad effect {t:?}")) };
        let b = |v: i64| u8::try_from(v).map_err(|_| format!("{v} out of range in {t:?}"));
        let w = |v: i64| i16::try_from(v).map_err(|_| format!("{v} out of range in {t:?}"));
        return Ok(Some(match *f.first().unwrap_or(&"") {
            "gliss" => Effect::Glissando { delay: b(n(1)?)?, step: w(n(2)?)? },
            "porta" => Effect::Portamento { delay: b(n(1)?)?, step: b(n(2)?)? },
            "soffset" => Effect::SampleOffset(b(n(1)?)?),
            "ooffset" => Effect::OrnamentOffset(b(n(1)?)?),
            "onoff" => Effect::OnOff { on: b(n(1)?)?, off: b(n(2)?)? },
            "envslide" => Effect::EnvelopeSlide { delay: b(n(1)?)?, step: w(n(2)?)? },
            "speed" => Effect::Speed(b(n(1)?)?),
            _ => return Err(format!("unknown effect {t:?}")),
        }));
    }
    if t.len() != 4 || !t.is_ascii() {
        return Err(format!("bad effect {t:?}"));
    }
    let hx = |s: &str| u8::from_str_radix(s, 16).map_err(|_| format!("bad effect {t:?}"));
    let (c, d, p) = (&t[0..1], hx(&t[1..2])?, hx(&t[2..4])?);
    Ok(Some(match c.to_ascii_uppercase().as_str() {
        "1" => Effect::Glissando { delay: d, step: p as i16 },
        "2" => Effect::Glissando { delay: d, step: -(p as i16) },
        "3" => Effect::Portamento { delay: d, step: p },
        "4" => Effect::SampleOffset(p),
        "5" => Effect::OrnamentOffset(p),
        "6" => Effect::OnOff { on: p >> 4, off: p & 15 },
        "9" => Effect::EnvelopeSlide { delay: d, step: p as i16 },
        "A" => Effect::EnvelopeSlide { delay: d, step: -(p as i16) },
        "B" => Effect::Speed(p),
        _ => return Err(format!("unknown effect {t:?}")),
    }))
}
