//! Third-party test programs (docs/compat/SWEEP.md, "Test suites"): each
//! runs headless on the machine its name asks for; the text it prints is
//! read off the screen (ROM font) and its pass/fail words are counted. A
//! test that reports nothing readable keeps a screenshot for a person to
//! compare with a real machine.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use serde_json::{Value, json};
use zx::{Key, Machine, Model};

use crate::bot::fnv;

/// A TR-DOS ROM already on this machine, for the Beta 128 disk tests.
const TRDOS_ROM: &str = "/root/thingy/third_party/trdos/trdos505.rom";
use crate::image::Image;
use crate::ocr::{readable, screen_text};

/// Files the machine can load (a .zip holds one of these).
pub fn runnable(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    [".tap", ".tzx", ".z80", ".sna", ".szx", ".zip"].iter().any(|e| low.ends_with(e))
}

/// How one program is run: the machine, a frame limit and the text that
/// says it has finished (none: it has finished when its screen has been
/// still for 25 s).
pub struct Plan {
    pub model: Model,
    pub max_frames: u64,
    pub done: &'static [&'static str],
}

pub fn plan(name: &str) -> Plan {
    let n = name.to_ascii_lowercase();
    let model = if n.contains("+3") || n.contains("+2a") || n.contains("128e") {
        Model::SpectrumPlus3
    } else if n.contains("pentagon") {
        Model::Pentagon128
    } else if n.contains("128") {
        Model::Spectrum128k
    } else {
        Model::Spectrum48k
    };
    let (max_frames, done): (u64, &'static [&'static str]) = if n.contains("instruction set exerciser") {
        // ZEXALL/ZEXDOC on a 3.5 MHz Spectrum: about 4 hours.
        (900_000, &["tests complete"])
    } else if n.starts_with("zilog z80 cpu test suite") {
        (150_000, &["tests passed", "tests failed"])
    } else {
        (9_000, &[])
    };
    Plan { model, max_frames, done }
}

pub struct TestRun {
    pub file: String,
    pub model: Model,
    pub frames: u64,
    pub host_ms: u128,
    /// Every readable line seen, in order of first appearance.
    pub lines: Vec<String>,
    /// The readable lines of the final screen.
    pub last: Vec<String>,
    pub pass_words: usize,
    pub fail_words: usize,
    /// Finished by its own words (a `done` phrase) or by a still screen.
    pub finished: bool,
    pub error: Option<String>,
}

impl TestRun {
    pub fn to_json(&self) -> Value {
        json!({
            "file": self.file, "model": self.model.id(), "frames": self.frames, "host_ms": self.host_ms as u64,
            "pass_words": self.pass_words, "fail_words": self.fail_words, "finished": self.finished,
            "error": self.error, "last": self.last, "lines": self.lines,
        })
    }
}

/// Words that say a test passed or failed.
pub fn count_words(lines: &[String]) -> (usize, usize) {
    let (mut pass, mut fail) = (0, 0);
    for l in lines {
        let low = l.to_ascii_lowercase();
        for w in low.split(|c: char| !c.is_ascii_alphanumeric()) {
            match w {
                "pass" | "passed" | "ok" => pass += 1,
                "fail" | "failed" | "error" | "errors" => fail += 1,
                _ => {}
            }
        }
    }
    (pass, fail)
}

/// Runs one program; the final screen goes to `shot`.
pub fn run_test(path: &Path, shot: &Path) -> TestRun {
    let t0 = Instant::now();
    let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let p = plan(&file);
    let mut tr = TestRun {
        file: file.clone(),
        model: p.model,
        frames: 0,
        host_ms: 0,
        lines: Vec::new(),
        last: Vec::new(),
        pass_words: 0,
        fail_words: 0,
        finished: false,
        error: None,
    };
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) => {
            tr.error = Some(e.to_string());
            return tr;
        }
    };
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut m = Machine::new(p.model);
        m.set_options(zx::Options { tape_sound: false, ..Default::default() });
        m.set_frame_skip(true);
        if let Err(e) = m.load_file(&file, &data) {
            // A TR-DOS disk: plug in a Beta 128 with a local TR-DOS ROM
            // (never fetched; the test is skipped when there is none).
            let rom = std::fs::read(TRDOS_ROM).ok().filter(|_| e.contains("Beta 128"));
            let Some(rom) = rom else { return Err(e) };
            m.attach_beta128(rom, true)?;
            m.load_file(&file, &data)?;
        }
        let mut seen: HashSet<String> = HashSet::new();
        let mut lines = Vec::new();
        let (mut last_hash, mut last_change) = (0u64, 0u64);
        let (mut enters, mut enter_until) = (0u32, None::<u64>);
        let mut finished_at = None;
        let mut f = 0u64;
        while f < p.max_frames {
            m.run_frame();
            f += 1;
            if enter_until == Some(f) {
                m.key(Key::Enter, false);
                enter_until = None;
            }
            if f % 10 != 0 {
                continue;
            }
            let scr = m.save_screen();
            let mut h = fnv(&scr);
            h ^= m.border() as u64;
            if h != last_hash {
                last_hash = h;
                last_change = f;
                for l in readable(&screen_text(&scr)) {
                    if lines.len() < 600 && seen.insert(l.clone()) {
                        lines.push(l);
                    }
                }
            }
            if let Some(end) = finished_at {
                if f >= end {
                    break;
                }
                continue;
            }
            let still = f - last_change;
            let text = lines.join("\n").to_ascii_lowercase();
            if p.done.iter().any(|d| text.contains(d)) {
                finished_at = Some(f + 100);
                continue;
            }
            // A still screen: maybe a "press a key" prompt (three ENTERs).
            if still >= 250 && enters < 3 && enter_until.is_none() && f >= 250 * (enters as u64 + 1) {
                m.key(Key::Enter, true);
                enter_until = Some(f + 5);
                enters += 1;
                last_change = f;
            }
            if p.done.is_empty() && still >= 1250 && enters >= 3 {
                finished_at = Some(f);
                break;
            }
        }
        let last = readable(&screen_text(&m.save_screen()));
        let (w, h) = m.framebuffer_size();
        let img = Image::from_frame(m.framebuffer(), w, h);
        let _ = img.save_png(shot);
        Ok((f, lines, last, finished_at.is_some()))
    }));
    match r {
        Ok(Ok((frames, lines, last, finished))) => {
            let (pw, fw) = count_words(&lines);
            tr.frames = frames;
            tr.lines = lines;
            tr.last = last;
            tr.pass_words = pw;
            tr.fail_words = fw;
            tr.finished = finished;
        }
        Ok(Err(e)) => tr.error = Some(e),
        Err(_) => tr.error = Some("emulator panic".into()),
    }
    tr.host_ms = t0.elapsed().as_millis();
    tr
}

/// Runs every program in `dir` (those `keep` accepts) on `threads` threads;
/// writes tests.tsv, tests.json and shots/ under `out`.
pub fn run_all(dir: &Path, out: &Path, threads: usize, keep: &dyn Fn(&str) -> bool) -> std::io::Result<Vec<TestRun>> {
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && p.file_name().is_some_and(|f| runnable(&f.to_string_lossy()) && keep(&f.to_string_lossy())))
        .collect();
    files.sort();
    let shots = out.join("shots");
    std::fs::create_dir_all(&shots)?;
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, TestRun)>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(p) = files.get(i) else { break };
                    let name = p.file_name().unwrap().to_string_lossy().into_owned();
                    let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
                    let r = run_test(p, &shots.join(format!("{safe}.png")));
                    eprintln!(
                        "{:>4}/{} {:>7} ms {} {} pass {} fail {}{}",
                        i + 1,
                        files.len(),
                        r.host_ms,
                        r.model.id(),
                        name,
                        r.pass_words,
                        r.fail_words,
                        r.error.as_ref().map(|e| format!(" ERROR {e}")).unwrap_or_default()
                    );
                    results.lock().unwrap().push((i, r));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(i, _)| *i);
    let runs: Vec<TestRun> = results.into_iter().map(|(_, r)| r).collect();
    let mut tsv = String::from("file\tmodel\tframes\tfinished\tpass_words\tfail_words\terror\tlast_screen\n");
    for r in &runs {
        tsv.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            r.file,
            r.model.id(),
            r.frames,
            r.finished,
            r.pass_words,
            r.fail_words,
            r.error.clone().unwrap_or_default(),
            r.last.join(" | ").replace('\t', " ")
        ));
    }
    std::fs::write(out.join("tests.tsv"), tsv)?;
    let j: Vec<Value> = runs.iter().map(|r| r.to_json()).collect();
    std::fs::write(out.join("tests.json"), serde_json::to_string_pretty(&j).unwrap_or_default())?;
    Ok(runs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_and_words() {
        assert_eq!(plan("ULA 128 Timing Test (2012)(x)[!].tap").model, Model::Spectrum128k);
        assert_eq!(plan("Float+3 (2017)(x)[!].tap").model, Model::SpectrumPlus3);
        assert_eq!(plan("EI48K (2021)(x)[!].tap").model, Model::Spectrum48k);
        let l = |s: &str| vec![s.to_string()];
        assert_eq!(count_words(&l("LD A,I PASS, LD A,R FAIL")), (1, 1));
        assert_eq!(count_words(&l("aluop a,nn....  OK")), (1, 0));
        assert!(runnable("x.TZX") && !runnable("x.asm"));
    }
}
