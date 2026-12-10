//! `ferrite-sweep`: the compatibility sweep (docs/compat/SWEEP.md).
//!
//!     ferrite-sweep all    [--root DIR] [--out DIR] [--threads N] [--fresh]
//!     ferrite-sweep select [--root DIR] [--out DIR]
//!     ferrite-sweep run    [--root DIR] [--out DIR] [--threads N] [--stop-after SECS]
//!                          [--sample N] [--pick LIST] [--fresh]
//!                          [--tape-policy auto|128-basic|usr0] [--ask best|48k]
//!                          [--no-checks] [--load trap|exact]
//!     ferrite-sweep report [--out DIR] [--label TEXT]
//!     ferrite-sweep one FILE [--out DIR] [--log] [--machine ID] [--tape-mode auto|128-basic|usr0|48-basic]
//!                          [--no-traps] [--no-accel] [--load trap|exact]
//!     ferrite-sweep tests  [--root DIR] [--out DIR] [--threads N] [--pick LIST]
//!
//! Defaults: --root /root/Downloads/Games/Games (only read), --out
//! <repo>/tmp/compat, --threads 4. `run` resumes from results.jsonl;
//! `--fresh` starts over. `--sample N` sweeps N titles spread evenly over
//! the selection; `--pick LIST` adds the titles whose file or title
//! contains a line of LIST. `tests` runs the third-party test programs
//! (default --root /root/thingy/third_party/zxtests/x) into <out>/suites.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::json;
use zx_sweep::catalog::{self, Selection};
use zx_sweep::report;
use zx_sweep::run::{Force, Settings, TapePolicy, run_file_on};
use zx_sweep::sweep::{Job, Opts, sweep};

struct Args {
    cmd: String,
    file: Option<String>,
    root: PathBuf,
    out: PathBuf,
    threads: usize,
    stop_after: Option<f64>,
    sample: Option<usize>,
    pick: Option<PathBuf>,
    fresh: bool,
    log: bool,
    label: Option<String>,
    machine: Option<zx::Model>,
    tape_mode: Option<zx::Tape128Mode>,
    root_set: bool,
    no_traps: bool,
    no_accel: bool,
    /// Tape policy, ask band and cross-checks (`run`, `all`, `one`).
    settings: Settings,
}

fn args() -> Result<Args, String> {
    let mut a = Args {
        cmd: String::new(),
        file: None,
        root: PathBuf::from("/root/Downloads/Games/Games"),
        out: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tmp/compat"),
        threads: 4,
        stop_after: None,
        sample: None,
        pick: None,
        fresh: false,
        log: false,
        label: None,
        machine: None,
        tape_mode: None,
        root_set: false,
        no_traps: false,
        no_accel: false,
        settings: Settings::default(),
    };
    let mut it = std::env::args().skip(1);
    let val = |it: &mut std::iter::Skip<std::env::Args>, k: &str| it.next().ok_or(format!("{k} needs a value"));
    while let Some(x) = it.next() {
        match x.as_str() {
            "--root" => {
                a.root = val(&mut it, &x)?.into();
                a.root_set = true;
            }
            "--out" => a.out = val(&mut it, &x)?.into(),
            "--threads" => a.threads = val(&mut it, &x)?.parse().map_err(|e| format!("--threads: {e}"))?,
            "--stop-after" => a.stop_after = Some(val(&mut it, &x)?.parse().map_err(|e| format!("--stop-after: {e}"))?),
            "--sample" => a.sample = Some(val(&mut it, &x)?.parse().map_err(|e| format!("--sample: {e}"))?),
            "--pick" => a.pick = Some(val(&mut it, &x)?.into()),
            "--label" => a.label = Some(val(&mut it, &x)?),
            "--tape-mode" => {
                let v = val(&mut it, &x)?;
                a.tape_mode = Some(zx::Tape128Mode::from_id(&v).ok_or(format!("--tape-mode: {v}? (auto, 128-basic, usr0, 48-basic)"))?);
            }
            "--machine" => {
                let v = val(&mut it, &x)?;
                a.machine = Some(zx::Model::from_id(&v).ok_or(format!("--machine: {v}? (48k, 128k, plus2a, ...)"))?);
            }
            "--tape-policy" => {
                let v = val(&mut it, &x)?;
                a.settings.tape_policy = TapePolicy::from_id(&v).ok_or(format!("--tape-policy: {v}? (auto, 128-basic, usr0)"))?;
            }
            "--ask" => {
                let v = val(&mut it, &x)?;
                a.settings.ask_on_48k = match v.as_str() {
                    "48k" => true,
                    "best" => false,
                    _ => return Err(format!("--ask: {v}? (best, 48k)")),
                };
            }
            "--no-checks" => a.settings.checks = false,
            "--load" => {
                let v = val(&mut it, &x)?;
                a.settings.load = zx_sweep::run::LoadPath::from_id(&v).ok_or(format!("--load: {v}? (trap, exact)"))?;
            }
            "--fresh" => a.fresh = true,
            "--no-traps" => a.no_traps = true,
            "--no-accel" => a.no_accel = true,
            "--log" => a.log = true,
            "-h" | "--help" => return Err(String::new()),
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            s if a.cmd.is_empty() => a.cmd = s.to_string(),
            s if a.file.is_none() => a.file = Some(s.to_string()),
            s => return Err(format!("unexpected {s}")),
        }
    }
    if a.threads > 4 {
        eprintln!("note: --threads {} is above the agreed budget of 4", a.threads);
    }
    Ok(a)
}

fn usage() -> &'static str {
    "ferrite-sweep all|select|run|report|one [FILE] [--root DIR] [--out DIR] [--threads N] [--stop-after SECS] [--sample N] [--pick LIST] [--fresh] [--log] [--label TEXT] [--tape-policy auto|128-basic|usr0] [--ask best|48k] [--no-checks] [--load trap|exact]"
}

fn write_selection(sel: &Selection, root: &Path, out: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(out)?;
    let mut tsv = String::from("file\ttitle\tfiles_in_title\tsize\n");
    for w in &sel.works {
        tsv += &format!("{}\t{}\t{}\t{}\n", w.chosen.rel, w.title, w.files, w.chosen.size);
    }
    std::fs::write(out.join("selection.tsv"), tsv)?;
    let skipped: serde_json::Map<String, serde_json::Value> = sel.skipped.iter().map(|(k, v)| (k.id().to_string(), json!(v))).collect();
    let non_game: serde_json::Map<String, serde_json::Value> =
        sel.non_game_titles.iter().map(|(k, v)| (k.id().to_string(), json!(v))).collect();
    let by_ext = {
        let mut m = std::collections::BTreeMap::new();
        for w in &sel.works {
            *m.entry(w.chosen.ext.clone()).or_insert(0usize) += 1;
        }
        m
    };
    let j = json!({
        "collection": root.display().to_string(),
        "directories": sel.dirs,
        "files": sel.files,
        "titles": sel.works.len(),
        "chosen_by_format": by_ext,
        "files_skipped": skipped,
        "non_game_titles_skipped": non_game,
    });
    std::fs::write(out.join("selection.json"), serde_json::to_string_pretty(&j).unwrap())
}

fn read_selection(out: &Path) -> Option<Vec<Job>> {
    let text = std::fs::read_to_string(out.join("selection.tsv")).ok()?;
    Some(
        text.lines()
            .skip(1)
            .filter_map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                (f.len() >= 3).then(|| Job { rel: f[0].into(), title: f[1].into(), files_in_title: f[2].parse().unwrap_or(1) })
            })
            .collect(),
    )
}

fn do_select(a: &Args) -> Result<Selection, String> {
    let entries = catalog::scan(&a.root).map_err(|e| format!("{}: {e}", a.root.display()))?;
    let sel = catalog::select(entries);
    write_selection(&sel, &a.root, &a.out).map_err(|e| e.to_string())?;
    eprintln!(
        "{} files in {} directories -> {} titles; skipped files: {:?}; non-game titles: {:?}",
        sel.files,
        sel.dirs,
        sel.works.len(),
        sel.skipped.iter().map(|(k, v)| (k.id(), *v)).collect::<Vec<_>>(),
        sel.non_game_titles.iter().map(|(k, v)| (k.id(), *v)).collect::<Vec<_>>()
    );
    Ok(sel)
}

fn do_run(a: &Args) -> Result<bool, String> {
    let all = match read_selection(&a.out) {
        Some(j) if !a.fresh => j,
        _ => {
            do_select(a)?;
            read_selection(&a.out).ok_or("no selection")?
        }
    };
    if a.fresh {
        let _ = std::fs::remove_file(a.out.join("results.jsonl"));
        let _ = std::fs::remove_dir_all(a.out.join("shots"));
    }
    let mut jobs: Vec<Job> = match a.sample {
        Some(n) if n < all.len() => (0..n).map(|i| all[i * all.len() / n].clone()).collect(),
        _ if a.pick.is_some() => Vec::new(),
        _ => all.clone(),
    };
    if let Some(p) = &a.pick {
        let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
        for want in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let found: Vec<&Job> = all.iter().filter(|j| j.rel.contains(want) || j.title.contains(want)).collect();
            if found.is_empty() {
                eprintln!("pick: nothing matches {want:?}");
            }
            for j in found {
                if !jobs.iter().any(|x| x.rel == j.rel) {
                    jobs.push(j.clone());
                }
            }
        }
    }
    let o = Opts { root: a.root.clone(), out: a.out.clone(), threads: a.threads, stop_after: a.stop_after, settings: a.settings.clone() };
    let (n, complete) = sweep(&jobs, &o).map_err(|e| e.to_string())?;
    eprintln!("{n} files swept now; {}", if complete { "all done" } else { "more to do: run again to resume" });
    // Record the job list for the report.
    let list: String = jobs.iter().map(|j| format!("{}\n", j.rel)).collect();
    std::fs::write(a.out.join("jobs.txt"), list).map_err(|e| e.to_string())?;
    Ok(complete)
}

fn do_report(a: &Args) -> Result<(), String> {
    let mut records = report::read_results(&a.out.join("results.jsonl"));
    if let Ok(list) = std::fs::read_to_string(a.out.join("jobs.txt")) {
        let jobs: std::collections::HashSet<&str> = list.lines().collect();
        records.retain(|r| jobs.contains(r.file.as_str()));
    }
    if records.is_empty() {
        return Err("no results".into());
    }
    report::write_tsv(&records, &a.out.join("results.tsv")).map_err(|e| e.to_string())?;
    let selection: serde_json::Value = std::fs::read_to_string(a.out.join("selection.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(json!(null));
    let s = report::summary(&records, json!({ "selection": selection, "settings": format!("{:?}", Settings::default()) }));
    std::fs::write(a.out.join("summary.json"), serde_json::to_string_pretty(&s).unwrap()).map_err(|e| e.to_string())?;
    let label = a.label.clone().unwrap_or_else(|| "Ferrite compatibility sweep".into());
    let sheets = report::write_sheets(&records, &a.out, &label).map_err(|e| e.to_string())?;
    eprintln!("{} rows; outcomes {}; {} sheets in {}", records.len(), s["outcomes"], sheets.len(), a.out.join("sheets").display());
    Ok(())
}

fn do_one(a: &Args) -> Result<(), String> {
    let file = a.file.as_ref().ok_or("one: which file?")?;
    let data = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let name = Path::new(file).file_name().unwrap().to_string_lossy().to_string();
    let mut log = a.log.then(Vec::new);
    let run = run_file_on(&name, &data, &a.settings, Force { machine: a.machine, tape_mode: a.tape_mode, no_traps: a.no_traps, no_accel: a.no_accel, traps: false }, &mut log);
    let v = zx_sweep::classify::classify(&run);
    if let Some(l) = &log {
        for line in l {
            println!("{line}");
        }
    }
    if let Some(c) = &run.choice {
        println!("machine {} ({}; {})", c.model.id(), c.band.id(), c.summary);
    }
    if let Some(tr) = &run.trace {
        println!(
            "load_end {:?} play {} frames {} tape {}/{} started {:?} cap {} presses {} responses {} changes {}",
            tr.load_end,
            tr.play_frames,
            tr.frames,
            tr.tape_block_end,
            tr.tape_blocks,
            tr.tape_started,
            tr.cap_hit,
            tr.presses.len(),
            tr.responses,
            tr.changes
        );
        println!("signs {:?}", tr.signs);
        println!("di_halts {:?} regs {:?}", tr.di_halts, tr.regs);
        println!("exec {:?}", tr.exec.iter().map(|(a, b)| format!("{a:04X}-{b:04X}")).collect::<Vec<_>>());
        println!("text {:?}", tr.text);
        if let Some(f) = v.first_trouble {
            let before: Vec<String> = tr
                .presses
                .iter()
                .filter(|p| p.frame <= f && p.frame + 250 >= f)
                .map(|p| format!("{:.1}s {}", p.frame as f64 / tr.hz, p.what))
                .collect();
            println!("presses in the 5 s before the trouble: {before:?}");
        }
        let dir = a.out.join("one");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for (label, img) in &tr.shots {
            let p = dir.join(format!("{}-{label}.png", name.replace(' ', "_")));
            img.save_png(&p).map_err(|e| e.to_string())?;
            println!("shot {}", p.display());
        }
    }
    println!("loaded in {:?} ms of host time", run.load_host_ms);
    println!("{} | {} | first trouble {:?} | tags {:?} | {} ms", v.outcome.id(), v.evidence, v.first_trouble, v.tags, run.host_ms);
    Ok(())
}

/// The third-party test programs (one version of the long Z80 exercisers).
fn do_tests(a: &Args) -> Result<(), String> {
    let dir = if a.root_set { a.root.clone() } else { PathBuf::from("/root/thingy/third_party/zxtests/x") };
    let out = a.out.join("suites");
    let picks: Vec<String> = match &a.pick {
        Some(p) => std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect(),
        None => Vec::new(),
    };
    let keep = |name: &str| {
        let ok = !name.contains("Instruction Set Exerciser") || name.contains("(2018)");
        ok && (picks.is_empty() || picks.iter().any(|p| name.contains(p.as_str())))
    };
    let t0 = std::time::Instant::now();
    let runs = zx_sweep::suites::run_all(&dir, &out, a.threads, &keep).map_err(|e| e.to_string())?;
    println!("{} programs in {:.0} s; {} with an error; results in {}", runs.len(), t0.elapsed().as_secs_f64(), runs.iter().filter(|r| r.error.is_some()).count(), out.display());
    Ok(())
}

fn main() -> ExitCode {
    let a = match args() {
        Ok(a) => a,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("{e}");
            }
            eprintln!("{}", usage());
            return ExitCode::from(2);
        }
    };
    // Keep panics in the emulator to one line each (they are recorded).
    std::panic::set_hook(Box::new(|info| {
        let loc = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        eprintln!("panic at {loc}");
    }));
    let r = match a.cmd.as_str() {
        "select" => do_select(&a).map(|_| ()),
        "run" => do_run(&a).map(|_| ()),
        "report" => do_report(&a),
        "all" => do_run(&a).and_then(|complete| if complete { do_report(&a) } else { Ok(()) }),
        "one" => do_one(&a),
        "tests" => do_tests(&a),
        _ => Err(usage().into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
