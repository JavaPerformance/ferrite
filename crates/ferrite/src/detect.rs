//! `ferrite --detect FILE... [--json]`: the machine each file is best on
//! (`zx::assess`), how sure, and the evidence; and the hardware options it
//! uses (TurboSound, Specdrum, ULAplus, a joystick...), each with its
//! confidence and evidence. Files are assessed on up to four threads; the
//! output keeps their order.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The most threads a batch uses (a file's two trials share one when
/// there are several files).
const THREADS: usize = 4;

pub fn run_cli(files: &[PathBuf], json: bool) -> ExitCode {
    if files.is_empty() {
        eprintln!("--detect: give the files to assess");
        return ExitCode::from(2);
    }
    let results = assess_all(files);
    let failed = results.iter().any(Result::is_err);
    if json {
        let items: Vec<String> = files.iter().zip(&results).map(|(f, r)| to_json(f, r)).collect();
        println!("[\n{}\n]", items.join(",\n"));
    } else {
        for (f, r) in files.iter().zip(&results) {
            print!("{}", to_text(f, r));
        }
    }
    if failed { ExitCode::from(2) } else { ExitCode::SUCCESS }
}

/// Every file's assessment, in order. One file runs its two trials in
/// parallel; a batch runs a file per thread.
pub fn assess_all(files: &[PathBuf]) -> Vec<Result<zx::Assessment, String>> {
    let budget = zx::Budget { parallel: files.len() == 1, ..zx::Budget::FULL };
    let next = AtomicUsize::new(0);
    let threads = files.len().clamp(1, THREADS);
    let mut out: Vec<Option<Result<zx::Assessment, String>>> = vec![None; files.len()];
    let done: Vec<Vec<(usize, Result<zx::Assessment, String>)>> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(f) = files.get(i) else { break };
                        mine.push((i, assess_file(f, budget)));
                    }
                    mine
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap_or_default()).collect()
    });
    for (i, r) in done.into_iter().flatten() {
        out[i] = Some(r);
    }
    out.into_iter().map(|r| r.unwrap_or_else(|| Err("not assessed".into()))).collect()
}

/// One file, with the game project it belongs to as a clue.
pub fn assess_file(path: &Path, budget: zx::Budget) -> Result<zx::Assessment, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let known = zx::Known { current: None, project: crate::app::automodel::project_clue(path), library: None };
    zx::assess(&name, &data, &known, budget)
}

/// "game.tap: 128K, 97 % (AY: plays)" and the evidence, one per line.
pub fn to_text(path: &Path, r: &Result<zx::Assessment, String>) -> String {
    let a = match r {
        Ok(a) => a,
        Err(e) => return format!("{}: error: {e}\n", path.display()),
    };
    let mut out = format!(
        "{}: {}{} (AY: {})\n",
        path.display(),
        a.headline(),
        if a.certain { ", certain" } else { "" },
        a.ay.id()
    );
    for e in &a.evidence {
        let weight = if e.weight > 0.0 {
            format!("{} {} %", zx::short_name(e.machine), (e.weight * 100.0).floor())
        } else {
            "note".into()
        };
        out += &format!("  - {} ({weight})\n", e.detail);
    }
    for o in &a.options {
        let head = if o.confidence > 0.0 { o.headline() } else { format!("{}, note", o.option.name()) };
        out += &format!("  option {head}{}\n", if o.firm { ", firm" } else { "" });
        for e in &o.evidence {
            let weight = if e.weight > 0.0 { format!("{} %", (e.weight * 100.0).floor()) } else { "note".into() };
            out += &format!("    - {} ({weight})\n", e.detail);
        }
    }
    out
}

/// One file as a JSON object.
pub fn to_json(path: &Path, r: &Result<zx::Assessment, String>) -> String {
    let file = string(&path.display().to_string());
    let a = match r {
        Ok(a) => a,
        Err(e) => return format!("  {{\"file\": {file}, \"error\": {}}}", string(e)),
    };
    let scores: Vec<String> = a.scores.iter().map(|(m, p)| format!("{}: {}", string(m.id()), number(*p))).collect();
    let evidence: Vec<String> = a
        .evidence
        .iter()
        .map(|e| {
            format!(
                "{{\"kind\": {}, \"machine\": {}, \"detail\": {}, \"weight\": {}}}",
                string(&format!("{:?}", e.kind)),
                string(e.machine.id()),
                string(&e.detail),
                number(e.weight)
            )
        })
        .collect();
    let options: Vec<String> = a
        .options
        .iter()
        .map(|o| {
            let ev: Vec<String> = o
                .evidence
                .iter()
                .map(|e| format!("{{\"kind\": {}, \"detail\": {}, \"weight\": {}}}", string(e.kind.id()), string(&e.detail), number(e.weight)))
                .collect();
            format!(
                "{{\"option\": {}, \"name\": {}, \"confidence\": {}, \"firm\": {}, \"evidence\": [{}]}}",
                string(o.option.id()),
                string(o.option.name()),
                number(o.confidence),
                o.firm,
                ev.join(", ")
            )
        })
        .collect();
    format!(
        "  {{\"file\": {file}, \"best\": {}, \"confidence\": {}, \"certain\": {}, \"firm\": {}, \"scores\": {{{}}}, \
         \"ay\": {}, \"extras\": {{\"ulaplus\": {}, \"timex\": {}, \"special_paging\": {}}}, \"evidence\": [{}], \"options\": [{}]}}",
        string(a.best.id()),
        number(a.confidence),
        a.certain,
        a.firm,
        scores.join(", "),
        string(a.ay.id()),
        a.extras.ulaplus,
        a.extras.timex,
        a.extras.special_paging,
        evidence.join(", "),
        options.join(", ")
    )
}

/// A probability with three decimals.
fn number(p: f32) -> String {
    format!("{:.3}", p)
}

/// A JSON string.
fn string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn games() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games")
    }

    #[test]
    fn batch_keeps_order_and_reports_errors() {
        let files = vec![
            games().join("showcase/glimmerwood.tzx"),
            games().join("nonexistent.tap"),
            games().join("hwtest/hwtest.tap"),
        ];
        let r = assess_all(&files);
        assert_eq!(r[0].as_ref().unwrap().best, zx::Model::Spectrum128k);
        assert!(r[1].is_err());
        assert_eq!(r[2].as_ref().unwrap().best, zx::Model::Spectrum48k);
        let text = to_text(&files[0], &r[0]);
        assert!(text.contains(": 128K, 100 %, certain (AY: "), "{text}");
        assert!(text.contains("TZX hardware info"), "{text}");
        let json = to_json(&files[0], &r[0]);
        assert!(json.contains("\"best\": \"128k\"") && json.contains("\"kind\": \"HardwareUses128k\""), "{json}");
        assert!(to_json(&files[1], &r[1]).contains("\"error\": "));
        // hwtest: its project decides its hardware; its probes are notes.
        let json = to_json(&files[2], &r[2]);
        assert!(json.contains("\"options\": ["), "{json}");
        assert!(r[2].as_ref().unwrap().options.iter().all(|o| o.confidence == 0.0), "{:?}", r[2]);
        assert_eq!(string("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
    }
}
