//! The sweep: worker threads take files in turn, the main thread writes
//! the screenshots and appends a row to results.jsonl after each file, so
//! a stopped sweep resumes where it was.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::bot::fnv;
use crate::classify::classify;
use crate::report::Record;
use crate::classify::Outcome;
use crate::run::{Force, LoadPath, Media, Settings, media_of, run_file, run_file_on};

/// A file to sweep.
#[derive(Clone, Debug)]
pub struct Job {
    /// Relative to the collection root.
    pub rel: String,
    pub title: String,
    pub files_in_title: usize,
}

pub struct Opts {
    pub root: PathBuf,
    pub out: PathBuf,
    pub threads: usize,
    /// Stop taking new files after this many seconds (resume later).
    pub stop_after: Option<f64>,
    pub settings: Settings,
}

/// Run one job: read (only read) the file, run, classify, render shots.
pub fn one(root: &Path, job: &Job, s: &Settings) -> (Record, Vec<(String, Vec<u8>)>) {
    let path = root.join(&job.rel);
    let name = Path::new(&job.rel).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let data = std::fs::read(&path);
    let (run, data) = match data {
        Ok(d) => (run_file(&name, &d, s, &mut None), d),
        Err(e) => (
            crate::run::Run { choice: None, trace: None, failure: Some(("file-error", format!("read: {e}"))), host_ms: 0, load_host_ms: None },
            Vec::new(),
        ),
    };
    let mut v = classify(&run);
    // Cross-checks for a failure: the same file through the real tape
    // signal (no ROM traps), on the 48K when another machine was chosen,
    // and on the assessment's best machine when the sweep stayed on the
    // 48K. A failure that goes away points at that feature.
    let mut checks = Vec::new();
    if s.checks && v.outcome.flagged() && !matches!(v.outcome, Outcome::FileError | Outcome::Panic) && let Some(c) = &run.choice {
        let mut cross = |label: &str, tag: &'static str, force: Force| {
            let r = run_file_on(&name, &data, s, force, &mut None);
            let w = classify(&r);
            let ev: String = w.evidence.chars().take(100).collect();
            checks.push(format!("{label}: {} ({ev})", w.outcome.id()));
            if w.outcome == Outcome::Ok {
                v.tags.push(tag);
            }
        };
        if media_of(&name) == Media::Tape {
            if s.load == LoadPath::Exact {
                cross("with the trap", "ok-with-traps", Force { traps: true, ..Force::default() });
            } else {
                cross("real signal", "ok-without-traps", Force { no_traps: true, ..Force::default() });
            }
        }
        if !c.model.is_48k_class() {
            cross("on the 48K", "ok-on-48k", Force { machine: Some(zx::Model::Spectrum48k), ..Force::default() });
        } else if !c.best.is_48k_class() {
            cross(&format!("on the {}", c.best.id()), "ok-on-best", Force { machine: Some(c.best), ..Force::default() });
        }
    }
    let hash = format!("{:016x}", fnv(&data));
    let mut shots = Vec::new();
    let mut files = Vec::new();
    let (mut load_s, mut play_s, mut frames, mut first_s) = (0.0, 0.0, 0, None);
    if let Some(tr) = &run.trace {
        for (label, img) in &tr.shots {
            let p = format!("shots/{}-{label}.png", &hash[..16]);
            files.push((p.clone(), img.png()));
            shots.push(p);
        }
        load_s = tr.load_end.map_or(tr.frames, |f| f) as f64 / tr.hz;
        play_s = tr.play_frames as f64 / tr.hz;
        frames = tr.frames;
        first_s = v.first_trouble.map(|f| f as f64 / tr.hz);
    }
    let media = match media_of(&name) {
        Media::Tape => "tape",
        Media::Snapshot => "snapshot",
        Media::Instant => "other",
    };
    let c = run.choice.as_ref();
    let rec = Record {
        file: job.rel.clone(),
        title: job.title.clone(),
        size: data.len() as u64,
        hash,
        files_in_title: job.files_in_title,
        media: media.into(),
        machine: run.trace.as_ref().map(|t| t.model.id().to_string()).or(c.map(|c| c.model.id().to_string())).unwrap_or_default(),
        best: c.map(|c| c.best.id().to_string()).unwrap_or_default(),
        confidence: c.map_or(0.0, |c| c.confidence),
        band: c.map(|c| c.band.id().to_string()).unwrap_or_default(),
        choice: c.map(|c| c.summary.clone()).unwrap_or_default(),
        outcome: v.outcome,
        evidence: v.evidence,
        tags: v.tags.iter().map(|t| t.to_string()).collect(),
        first_trouble_frame: v.first_trouble,
        first_trouble_s: first_s,
        load_s,
        play_s,
        frames,
        host_ms: run.host_ms,
        load_host_ms: run.load_host_ms,
        shots,
        checks,
    };
    (rec, files)
}

/// Sweep `jobs` (those without a row in results.jsonl). Returns the files
/// done now and whether every job has a row.
pub fn sweep(jobs: &[Job], o: &Opts) -> std::io::Result<(usize, bool)> {
    std::fs::create_dir_all(o.out.join("shots"))?;
    let results = o.out.join("results.jsonl");
    let done: std::collections::HashSet<String> = crate::report::read_results(&results).into_iter().map(|r| r.file).collect();
    let todo: Vec<Job> = jobs.iter().filter(|j| !done.contains(&j.rel)).cloned().collect();
    eprintln!("{} files, {} done before, {} to do, {} threads", jobs.len(), done.len(), todo.len(), o.threads);
    if todo.is_empty() {
        return Ok((0, true));
    }
    let todo = Arc::new(todo);
    let next = Arc::new(AtomicUsize::new(0));
    let t0 = Instant::now();
    let (tx, rx) = mpsc::channel();
    let mut handles = Vec::new();
    for _ in 0..o.threads.max(1) {
        let (todo, next, tx) = (todo.clone(), next.clone(), tx.clone());
        let root = o.root.clone();
        let s = o.settings.clone();
        let stop_after = o.stop_after;
        handles.push(std::thread::spawn(move || {
            loop {
                if stop_after.is_some_and(|s| t0.elapsed().as_secs_f64() >= s) {
                    break;
                }
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(job) = todo.get(i) else { break };
                let r = one(&root, job, &s);
                if tx.send(r).is_err() {
                    break;
                }
            }
        }));
    }
    drop(tx);
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(&results)?;
    let mut n = 0usize;
    let mut host_ms = 0u64;
    let grace = Duration::from_secs(o.stop_after.map_or(u64::MAX / 4, |s| s as u64 + 300));
    loop {
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok((rec, files)) => {
                for (p, bytes) in files {
                    std::fs::write(o.out.join(p), bytes)?;
                }
                writeln!(log, "{}", rec.to_json())?;
                log.flush()?;
                n += 1;
                host_ms += rec.host_ms;
                if n.is_multiple_of(50) || n == todo.len() {
                    let el = t0.elapsed().as_secs_f64();
                    eprintln!(
                        "{n}/{} in {el:.0} s ({:.2} s/file wall, {:.2} s/file CPU); last: {} -> {}",
                        todo.len(),
                        el / n as f64,
                        host_ms as f64 / 1000.0 / n as f64,
                        rec.file,
                        rec.outcome.id()
                    );
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if t0.elapsed() > grace {
                    eprintln!("workers did not finish in time: leaving (the process exit stops them)");
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let all_done = next.load(Ordering::Relaxed) >= todo.len() && n == todo.len();
    if all_done || handles.iter().all(|h| h.is_finished()) {
        for h in handles {
            let _ = h.join();
        }
    }
    Ok((n, all_done))
}
