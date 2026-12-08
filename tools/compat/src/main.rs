//! Real-software compatibility sweep for Ferrite.
//!
//! ```text
//! ferrite-compat select [--pool]     build sample.tsv from ZXDB (API searches + details; --pool:
//!                                    pool.tsv and records seeded by zxdb_seed.py, offline)
//! ferrite-compat fetch               download the chosen file of every sample title
//! ferrite-compat run MODE [TAG] [--model M] [--tapes-only]
//!                                    run the sample headless (MODE fast|real|exact),
//!                                    write report/TAG-MODE.csv, screenshots, contact sheets
//!                                    (--model: every title on that model; --tapes-only:
//!                                    skip the rest)
//! ferrite-compat files LIST MODE TAG [--model M]
//!                                    the same for the files named in LIST (one path per
//!                                    line; read only), 48K unless --model
//! ferrite-compat one ID [MODE] [--file NAME] [--model M] [--trace N] [--extra S]
//! ferrite-compat file PATH [MODE] [--model M] [--joy J] [--trace N]
//! ferrite-compat show ID             print what ZXDB says about a title (from the cache)
//! ferrite-compat hashes FILE MODEL FRAMES [TURBO]
//!                                    per-frame hash of the machine state and picture, to
//!                                    compare two builds of the emulator
//! ```
//!
//! `one`/`file` options for looking into a title: `--inspect` (tape blocks,
//! CPU, code at PC, screen text), `--dis ADDR:N`, `--bp ADDR` (log the CPU
//! each time PC gets there; `--bp-log FILE` logs every hit), `--trace N`
//! (a PNG every N frames; `montage DIR` puts them on one sheet), `--frames
//! N`, `--no-keys`, `--model M`, `--file NAME`. Environment: COMPAT_WATCH=A-B
//! (log reads of that range), COMPAT_WATCH_OUT=PORT:MASK (log port writes),
//! COMPAT_TRACE=FRAME (every instruction of that
//! frame and the next), COMPAT_DUMP=FRAME (64K dumps at breakpoint hits),
//! COMPAT_DELAY=N (start the tape load N frames later), COMPAT_LATE=1 (late
//! ULA timings), COMPAT_TURBO=N (the real mode's CPU speed, 4096 by default),
//! COMPAT_OUT=DIR (reports there instead of ROOT/report), COMPAT_THREADS=N
//! (sweep workers; default: the CPUs, at most 30).
//!
//! When the ZXInfo API is down: `python3 -I zxdb_seed.py` (ZXDB dump ->
//! pool.tsv + records seeded into the sweep's private cache), then
//! `select --pool`.
//!
//! Network access goes through zx-library only (its distribution rule and
//! mirror allow-list), with at least one second between requests. Files live
//! in /root/thingy/third_party/compat (outside the repository).

mod image;
mod ocr;
mod run;
mod sample;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use zx_library::*;

pub const ROOT: &str = "/root/thingy/third_party/compat";

pub fn library() -> Library {
    let lib = Library::new(PathBuf::from(ROOT).join("cache"));
    lib.set_min_interval(Duration::from_millis(1000));
    lib
}

/// Where reports go: `COMPAT_OUT` if set, else `ROOT/report`.
fn report_dir() -> PathBuf {
    std::env::var_os("COMPAT_OUT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(ROOT).join("report"))
}

/// Worker threads: `COMPAT_THREADS` if set, else the CPUs (at most 30).
fn threads() -> usize {
    std::env::var("COMPAT_THREADS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(30))
        .max(1)
}

fn csv(s: &str) -> String {
    if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

/// The job for a sample title, from the cache only.
fn job_for(lib: &Library, id: &str, file_override: Option<&str>) -> Result<(run::Job, Entry), String> {
    let e = lib.details(id).map_err(|e| e.to_string())?;
    let f = match file_override {
        Some(name) => e.files.iter().find(|f| f.file_name() == name).ok_or(format!("no file {name}"))?,
        None => lib.best_file(&e).ok_or("no playable file")?,
    };
    let dl = lib.download(&e, f).map_err(|e| e.to_string())?;
    let mut settings = lib.recommended(&e);
    if file_override.is_some() {
        // The chosen file decides the model as in `recommended`.
        match f.kind {
            FileKind::Plus3Disk => settings.model = model::PLUS3.into(),
            FileKind::TrDosDisk => settings.model = model::PENTAGON.into(),
            _ => {}
        }
    }
    Ok((run::Job { id: e.id.clone(), title: e.title.clone(), file_name: dl.file_name, bytes: dl.bytes, settings }, e))
}

struct Row {
    idx: usize,
    sample: sample::SampleRow,
    file: String,
    settings: String,
    outcome: Option<run::Outcome>,
    error: Option<String>,
}

/// Sweep options from the command line.
struct SweepOpts<'a> {
    only: Option<&'a str>,
    /// Run every title on this model.
    model: Option<String>,
    tapes_only: bool,
}

fn run_sample(mode: run::Mode, tag: &str, o: &SweepOpts) {
    let lib = library();
    lib.set_offline(true);
    let rows = sample::read_sample(&PathBuf::from(ROOT).join("sample.tsv"));
    let rows: Vec<_> = rows
        .into_iter()
        .filter(|r| match o.only {
            Some(cat) => r.categories.split(';').any(|c| c.starts_with(cat)) || r.id == cat,
            None => true,
        })
        .collect();
    run_sweep(mode, tag, o, rows, &|r: &sample::SampleRow| job_for(&lib, &r.id, None).map(|(j, _)| j));
}

/// The files listed in `list` (one path per line), only read.
fn run_files(mode: run::Mode, tag: &str, o: &SweepOpts, list: &Path) {
    let text = std::fs::read_to_string(list).unwrap_or_else(|e| panic!("{}: {e}", list.display()));
    let rows: Vec<sample::SampleRow> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, l)| sample::SampleRow {
            id: format!("f{:04}", i + 1),
            title: Path::new(l).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            year: String::new(),
            machine: String::new(),
            score: String::new(),
            votes: String::new(),
            categories: String::new(),
            file: l.to_string(),
            encoding: String::new(),
        })
        .collect();
    let job = |r: &sample::SampleRow| -> Result<run::Job, String> {
        let bytes = std::fs::read(&r.file).map_err(|e| format!("{}: {e}", r.file))?;
        let settings = Settings { model: "48k".into(), joystick: None, needs: Vec::new() };
        Ok(run::Job { id: r.id.clone(), title: r.title.clone(), file_name: r.title.clone(), bytes, settings })
    };
    run_sweep(mode, tag, o, rows, &job);
}

fn run_sweep(
    mode: run::Mode,
    tag: &str,
    o: &SweepOpts,
    rows: Vec<sample::SampleRow>,
    job_of: &(dyn Fn(&sample::SampleRow) -> Result<run::Job, String> + Sync),
) {
    let dir = report_dir().join(format!("{tag}-{}", mode.name()));
    std::fs::create_dir_all(dir.join("shots")).unwrap();
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Row>> = Mutex::new(Vec::new());
    let threads = threads();
    // Quiet panics: they are reported in the CSV.
    std::panic::set_hook(Box::new(|_| {}));
    let t0 = std::time::Instant::now();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(r) = rows.get(i) else { break };
                    let mut row =
                        Row { idx: i, sample: r.clone(), file: String::new(), settings: String::new(), outcome: None, error: None };
                    let job = job_of(r).map(|mut j| {
                        if let Some(m) = &o.model {
                            j.settings.model = m.clone();
                        }
                        j
                    });
                    match job {
                        Ok(job) if (mode != run::Mode::Fast || o.tapes_only) && !run::is_tape(&job.file_name) => {
                            row.file = job.file_name.clone();
                            row.error = Some("skipped: not a tape".into());
                        }
                        Ok(job) => {
                            row.file = job.file_name.clone();
                            row.settings = format!(
                                "{} {} {}",
                                job.settings.model,
                                job.settings.joystick.as_deref().unwrap_or("-"),
                                job.settings.needs.join("|")
                            );
                            let o = run::run(&job, mode, &run::RunOpts::default());
                            run::save_shots(&o, &dir.join("shots"), &r.id);
                            eprintln!(
                                "[{:3}/{}] {} {:<32} {:<13} {} ({} ms)",
                                i + 1,
                                rows.len(),
                                r.id,
                                r.title.chars().take(32).collect::<String>(),
                                o.class.name(),
                                o.detail,
                                o.host_ms
                            );
                            row.outcome = Some(o);
                        }
                        Err(e) => {
                            eprintln!("[{:3}/{}] {} {}: not available: {e}", i + 1, rows.len(), r.id, r.title);
                            row.error = Some(e);
                        }
                    }
                    results.lock().unwrap().push(row);
                }
            });
        }
    });
    let _ = std::panic::take_hook();
    let mut rows = results.into_inner().unwrap();
    rows.sort_by_key(|r| r.idx);
    // CSV.
    let mut out = String::from(
        "id,title,year,machine,categories,file,settings,mode,class,group,detail,model,load_s,emulated_s,tape,pc,changes_after_load,changes_last_10s,responded,notes,host_ms,ay,start,path\n",
    );
    for r in &rows {
        let s = &r.sample;
        let (ay, start) = r.outcome.as_ref().map(|o| (o.ay.to_string(), o.start.clone())).unwrap_or_default();
        let (class, group, detail, model, load_s, emu, tape, pc, ca, cl, resp, notes, ms) = match (&r.outcome, &r.error) {
            (Some(o), _) => (
                o.class.name().to_string(),
                o.class.group().to_string(),
                o.detail.clone(),
                o.model.clone(),
                format!("{:.1}", o.load_frames as f64 / 50.0),
                format!("{:.0}", o.emulated_s),
                o.tape.clone(),
                format!("{:04X}", o.pc),
                o.changes_after_load.to_string(),
                o.changes_last_10s.to_string(),
                o.responded.to_string(),
                o.notes.join(" | "),
                o.host_ms.to_string(),
            ),
            (None, Some(e)) => (
                if e.starts_with("skipped") { "skipped" } else { "unavailable" }.into(),
                if e.starts_with("skipped") { "skipped" } else { "unavailable" }.into(),
                e.clone(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ),
            _ => unreachable!(),
        };
        let fields = [
            s.id.clone(),
            s.title.clone(),
            s.year.clone(),
            s.machine.clone(),
            s.categories.clone(),
            r.file.clone(),
            r.settings.clone(),
            mode.name().to_string(),
            class,
            group,
            detail,
            model,
            load_s,
            emu,
            tape,
            pc,
            ca,
            cl,
            resp,
            notes,
            ms,
            ay,
            start,
            s.file.clone(),
        ];
        out.push_str(&fields.iter().map(|f| csv(f)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    let csv_path = report_dir().join(format!("{tag}-{}.csv", mode.name()));
    std::fs::write(&csv_path, out).unwrap();
    // Summary.
    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
    let mut groups: std::collections::BTreeMap<String, usize> = Default::default();
    for r in &rows {
        let (c, g) = match (&r.outcome, &r.error) {
            (Some(o), _) => (o.class.name(), o.class.group()),
            (None, Some(e)) if e.starts_with("skipped") => ("skipped", "skipped"),
            _ => ("unavailable", "unavailable"),
        };
        *counts.entry(c.to_string()).or_default() += 1;
        *groups.entry(g.to_string()).or_default() += 1;
    }
    eprintln!("{} titles in {:?}", rows.len(), t0.elapsed());
    eprintln!("groups: {groups:?}");
    eprintln!("classes: {counts:?}");
    eprintln!("csv: {}", csv_path.display());
    // Contact sheets, 40 per sheet, in sample order.
    let cells: Vec<(usize, image::Cell)> = rows
        .iter()
        .filter_map(|r| {
            let o = r.outcome.as_ref()?;
            let thumb = image::thumbnail(o.final_shot.as_ref()?);
            let t: String = r.sample.title.chars().take(21).collect();
            Some((
                r.idx,
                image::Cell {
                    thumb,
                    lines: vec![format!("{} {}", r.idx + 1, t), format!("{} {}", o.class.name(), r.sample.id.trim_start_matches('0'))],
                    colour: o.class.colour(),
                },
            ))
        })
        .collect();
    for (n, chunk) in cells.chunks(40).enumerate() {
        let cs: Vec<image::Cell> = chunk.iter().map(|(_, c)| image::Cell { thumb: c.thumb.clone(), lines: c.lines.clone(), colour: c.colour }).collect();
        let first = chunk.first().map(|(i, _)| i + 1).unwrap_or(0);
        let last = chunk.last().map(|(i, _)| i + 1).unwrap_or(0);
        let sheet = image::contact_sheet(&cs, 8, &format!("Ferrite compat {tag} {} - titles {first}-{last}", mode.name()));
        let p = report_dir().join(format!("{tag}-{}-sheet{:02}.png", mode.name(), n + 1));
        sheet.save_png(&p).unwrap();
    }
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn run_one(job: &run::Job, mode: run::Mode, args: &[String]) {
    let mut opts = run::RunOpts::default();
    if let Some(n) = arg_value(args, "--trace") {
        let dir = report_dir().join("trace").join(&job.id);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        opts.trace_shots = Some((n.parse().unwrap(), dir.clone()));
        eprintln!("trace shots in {}", dir.display());
    }
    if let Some(s) = arg_value(args, "--extra") {
        opts.extra_s = s.parse().unwrap();
    }
    if args.iter().any(|a| a == "--no-keys") {
        opts.press_keys = false;
    }
    opts.inspect = args.iter().any(|a| a == "--inspect");
    for (i, a) in args.iter().enumerate() {
        if a == "--dis"
            && let Some((x, n)) = args.get(i + 1).and_then(|v| v.split_once(':'))
        {
            opts.dis.push((u16::from_str_radix(x, 16).unwrap(), n.parse().unwrap()));
            opts.inspect = true;
        }
    }
    opts.max_frames = arg_value(args, "--frames").map(|v| v.parse().unwrap());
    opts.bp_log = arg_value(args, "--bp-log").map(PathBuf::from);
    for (i, a) in args.iter().enumerate() {
        if a == "--bp" {
            opts.bps.push(u16::from_str_radix(&args[i + 1], 16).unwrap());
        }
    }
    eprintln!("{} {}: {} {:?}", job.id, job.title, job.file_name, job.settings);
    let o = run::run(job, mode, &opts);
    let dir = report_dir().join("one");
    std::fs::create_dir_all(&dir).unwrap();
    run::save_shots(&o, &dir, &format!("{}-{}", job.id, mode.name()));
    println!(
        "{} {}: {} ({}) model {} load {:.1}s emu {:.0}s tape {} pc {:04X} changes {}/{} responded {} notes {:?} {} ms",
        job.id,
        job.title,
        o.class.name(),
        o.detail,
        o.model,
        o.load_frames as f64 / 50.0,
        o.emulated_s,
        o.tape,
        o.pc,
        o.changes_after_load,
        o.changes_last_10s,
        o.responded,
        o.notes,
        o.host_ms
    );
    if let Some(t) = &o.inspect {
        print!("{t}");
    }
    println!("shots: {}/{}-{}.png", dir.display(), job.id, mode.name());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode_at = |i: usize| args.get(i).and_then(|m| run::Mode::parse(m)).unwrap_or(run::Mode::Fast);
    match args.first().map(String::as_str) {
        Some("select") => {
            let lib = library();
            let from_pool = args.iter().any(|a| a == "--pool");
            lib.set_offline(from_pool);
            sample::select(&lib, Path::new(ROOT), from_pool)
        }
        Some("fetch") => sample::fetch(&library(), Path::new(ROOT)),
        Some("run") => {
            let mode = run::Mode::parse(args.get(1).map(String::as_str).unwrap_or("fast")).expect("mode");
            let tag = args.get(2).cloned().unwrap_or_else(|| "before".into());
            let only = arg_value(&args, "--only");
            let o = SweepOpts {
                only: only.as_deref(),
                model: arg_value(&args, "--model"),
                tapes_only: args.iter().any(|a| a == "--tapes-only"),
            };
            run_sample(mode, &tag, &o);
        }
        Some("files") => {
            let mode = run::Mode::parse(&args[2]).expect("mode");
            let o = SweepOpts { only: None, model: arg_value(&args, "--model"), tapes_only: true };
            run_files(mode, &args[3], &o, Path::new(&args[1]));
        }
        Some("one") => {
            let lib = library();
            lib.set_offline(args.iter().all(|a| a != "--online"));
            let id = &args[1];
            let (mut job, _) = job_for(&lib, id, arg_value(&args, "--file").as_deref()).expect("job");
            if let Some(m) = arg_value(&args, "--model") {
                job.settings.model = m;
            }
            run_one(&job, mode_at(2), &args);
        }
        Some("file") => {
            let path = &args[1];
            let bytes = std::fs::read(path).unwrap();
            let settings = Settings {
                model: arg_value(&args, "--model").unwrap_or_else(|| "48k".into()),
                joystick: arg_value(&args, "--joy"),
                needs: arg_value(&args, "--needs").map(|n| n.split('|').map(str::to_string).collect()).unwrap_or_default(),
            };
            let name = Path::new(path).file_name().unwrap().to_string_lossy().to_string();
            let job = run::Job { id: "file".into(), title: name.clone(), file_name: name, bytes, settings };
            run_one(&job, mode_at(2), &args);
        }
        Some("show") => sample::show(&library(), &args[1]),
        Some("hashes") => {
            // ferrite-compat hashes FILE MODEL FRAMES [TURBO]: one line per
            // frame, a hash of the whole machine state and of the picture
            // (SPACE / ENTER / 0 / 1 / Q / P pressed in turn every 150 frames),
            // to compare two builds of the emulator.
            let data = std::fs::read(&args[1]).unwrap();
            let model = zx::Model::from_id(&args[2]).expect("model");
            let frames: u64 = args[3].parse().unwrap();
            let turbo: u32 = args.get(4).and_then(|v| v.parse().ok()).unwrap_or(1);
            let mut m = zx::Machine::new(model);
            m.set_cpu_speed(turbo);
            m.load_file(&args[1], &data).unwrap();
            let keys = [zx::Key::Space, zx::Key::Enter, zx::Key::N0, zx::Key::N1, zx::Key::Q, zx::Key::P];
            let fnv = |d: &[u8], h0: u64| d.iter().fold(h0, |h, &b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3));
            for f in 0..frames {
                if f >= 300 && f % 150 == 0 {
                    m.key(keys[(f / 150) as usize % keys.len()], true);
                }
                if f >= 300 && f % 150 == 6 {
                    m.release_all_keys();
                }
                m.run_frame();
                let st = m.save_state();
                let fb: Vec<u8> = m.framebuffer().iter().flat_map(|p| p.to_le_bytes()).collect();
                println!("{f} {:016x} {:016x} pc={:04X}", fnv(&st, 0xcbf2_9ce4_8422_2325), fnv(&fb, 0xcbf2_9ce4_8422_2325), m.cpu().pc);
            }
        }
        Some("montage") => {
            // ferrite-compat montage DIR [EVERY]: the PNGs of a trace as one sheet.
            let dir = PathBuf::from(&args[1]);
            let every: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
            let mut names: Vec<_> = std::fs::read_dir(&dir)
                .unwrap()
                .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().to_string()))
                .filter(|n| n.ends_with(".png") && n != "montage.png")
                .collect();
            names.sort();
            let cells: Vec<image::Cell> = names
                .iter()
                .step_by(every)
                .take(48)
                .filter_map(|n| {
                    let img = image::Image::load_png(&dir.join(n))?;
                    Some(image::Cell { thumb: image::thumbnail(&img), lines: vec![n.clone()], colour: 0x303030 })
                })
                .collect();
            let sheet = image::contact_sheet(&cells, 8, &dir.display().to_string());
            sheet.save_png(&dir.join("montage.png")).unwrap();
            println!("{}", dir.join("montage.png").display());
        }
        _ => eprintln!("usage: see src/main.rs"),
    }
}
