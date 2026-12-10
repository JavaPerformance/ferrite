//! The play report as Markdown. Everything here comes from the seeded
//! runs, so the same seed writes the same text; host timings are left out.

use std::fmt::Write as _;

use crate::{Report, WINDOW_S};

pub(crate) const VIEW_HEAD: &str = "## The player's view";

fn clock(frames: u64, hz: f64) -> String {
    let s = frames as f64 / hz;
    format!("{}:{:04.1}", (s / 60.0) as u64, s % 60.0)
}

fn median(v: &mut [u64]) -> Option<u64> {
    v.sort();
    (!v.is_empty()).then(|| v[v.len() / 2])
}

pub(crate) fn markdown(r: &Report) -> String {
    let hz = 50.0;
    let mut s = String::new();
    let _ = writeln!(s, "# Play report: {}\n", r.game);
    let _ = writeln!(
        s,
        "Robot players (the playtester, S5) played `{}`: {} run(s) per machine on {}, policies {}, {} minute(s) each, seed {}. \
         The same seed gives the same report. Every number below comes from those runs; the findings' replays are in \
         `playtest/replays/`.\n",
        r.file,
        r.runs_per_machine,
        r.machines.join(", "),
        r.policies.join(", "),
        r.minutes,
        r.seed
    );
    let play_frames: u64 = r.runs.iter().map(|x| x.frames).sum();
    let deaths: usize = r.runs.iter().map(|x| x.deaths.len()).sum();
    let mut firsts: Vec<u64> = r.runs.iter().filter_map(|x| x.deaths.first().map(|d| d.frame)).collect();
    let never = r.runs.iter().filter(|x| x.deaths.is_empty()).count();
    let errors: Vec<_> = r.session.groups.iter().filter(|g| g.severity == "error").collect();
    let warnings = r.session.groups.iter().filter(|g| g.severity == "warning").count();
    let overruns: u64 = r.runs.iter().map(|x| x.overruns).sum();
    let updates: u64 = r.session.runs.iter().map(|x| x.updates).sum();

    let _ = writeln!(s, "## Headline\n");
    let _ = writeln!(s, "| | |\n|---|---|");
    let _ = writeln!(s, "| Runs | {} ({} of play) |", r.runs.len(), clock(play_frames, hz));
    match (&r.watch.lives, median(&mut firsts)) {
        (None, _) => {
            let _ = writeln!(s, "| Time to first death | not known (no `lives` variable in the debug info) |");
        }
        (Some(_), None) => {
            let _ = writeln!(s, "| Time to first death | no run died |");
        }
        (Some(_), Some(m)) => {
            let _ = writeln!(
                s,
                "| Time to first death | {} (median); fastest {}; {} of {} runs never died |",
                clock(m, hz),
                clock(firsts[0], hz),
                never,
                r.runs.len()
            );
        }
    }
    if r.watch.lives.is_some() {
        let per_min = deaths as f64 / (play_frames as f64 / hz / 60.0).max(1e-9);
        let _ = writeln!(s, "| Deaths | {deaths} ({per_min:.1} a minute of play) |");
    }
    if let Some(b) = r.runs.iter().filter_map(|x| x.best_score).max() {
        let _ = writeln!(s, "| Best score | {b} |");
    }
    if let (Some(a), Some(v)) = (&r.watch.area, r.runs.iter().filter_map(|x| x.max_area).max()) {
        let _ = writeln!(s, "| Furthest {} | {v} |", a.name);
    }
    let _ = writeln!(
        s,
        "| Errors found | {}{} |",
        errors.len(),
        if errors.is_empty() { String::new() } else { format!(": {}", errors.iter().map(|g| g.title.as_str()).collect::<Vec<_>>().join(", ")) }
    );
    let _ = writeln!(s, "| Warnings | {warnings} |");
    if updates > 0 || overruns > 0 {
        let _ = writeln!(
            s,
            "| Overruns | {overruns} update(s) late{} |",
            if updates > 0 { format!(" of {updates} ({:.2} %)", 100.0 * overruns as f64 / updates as f64) } else { String::new() }
        );
    }
    if let Some((cell, n, h)) = hottest(r) {
        let _ = writeln!(
            s,
            "| Clash | hottest cell {},{} on the {}: clash in {:.1} % of frames |",
            cell % 32,
            cell / 32,
            h,
            100.0 * n as f64 / r.session.heat.iter().find(|x| x.machine == h).map_or(1, |x| x.frames.max(1)) as f64
        );
    }
    if let Some(c) = r.session.coverage.first() {
        let entered = c.runs.iter().filter(|&&n| n > 0).count();
        let _ = writeln!(s, "| Rooms | {entered} of {} entered |", c.names.len());
    }
    s.push('\n');

    // Deaths per area.
    if let Some(lives) = &r.watch.lives {
        let _ = writeln!(s, "## Deaths per area\n");
        match &r.watch.area {
            None => {
                let _ = writeln!(s, "The build has no area variable (`level`, `round`, `wave`, `room`...): deaths are not split by area.\n");
            }
            Some(a) => {
                let mut by: std::collections::BTreeMap<u64, usize> = std::collections::BTreeMap::new();
                for d in r.runs.iter().flat_map(|x| &x.deaths) {
                    *by.entry(d.area.unwrap_or(0)).or_default() += 1;
                }
                if by.is_empty() {
                    let _ = writeln!(s, "No deaths.\n");
                } else {
                    let _ = writeln!(s, "Deaths are decreases of `{}`; the area is `{}`.\n", lives.name, a.name);
                    let _ = writeln!(s, "| {} | Deaths | Share |\n|---|---|---|", a.name);
                    for (k, n) in &by {
                        let _ = writeln!(s, "| {k} | {n} | {:.0} % |", 100.0 * *n as f64 / deaths.max(1) as f64);
                    }
                    s.push('\n');
                }
            }
        }

        // Difficulty over time.
        let w = (WINDOW_S * hz) as u64;
        let longest = r.runs.iter().map(|x| x.frames).max().unwrap_or(0);
        let windows = longest.div_ceil(w.max(1));
        if windows > 0 {
            let _ = writeln!(s, "## Difficulty over time\n");
            let _ = writeln!(s, "Per {WINDOW_S:.0} seconds of play, over all runs.\n");
            let has_score = r.watch.score.is_some();
            let _ = writeln!(s, "| Time | Runs playing | Deaths |{}", if has_score { " Average score at the end |" } else { "" });
            let _ = writeln!(s, "|---|---|---|{}", if has_score { "---|" } else { "" });
            for i in 0..windows {
                let (a, b) = (i * w, (i + 1) * w);
                let playing = r.runs.iter().filter(|x| x.frames > a).count();
                let d = r.runs.iter().flat_map(|x| &x.deaths).filter(|d| d.frame >= a && d.frame < b).count();
                let mut line = format!("| {}-{} | {playing} | {d} |", clock(a, hz), clock(b.min(longest), hz));
                if has_score {
                    let sc: Vec<u64> = r.runs.iter().filter_map(|x| x.score_at.get(i as usize).copied()).collect();
                    if sc.is_empty() {
                        line += " - |";
                    } else {
                        let _ = write!(line, " {:.0} |", sc.iter().sum::<u64>() as f64 / sc.len() as f64);
                    }
                }
                let _ = writeln!(s, "{line}");
            }
            s.push('\n');
        }
    }

    // Findings.
    let _ = writeln!(s, "## Findings\n");
    if r.session.groups.is_empty() {
        let _ = writeln!(s, "The robots found nothing wrong.\n");
    } else {
        let _ = writeln!(s, "| Severity | What | Runs | Times | First seen | Evidence |\n|---|---|---|---|---|---|");
        for g in &r.session.groups {
            let ex = g.examples.first();
            let _ = writeln!(
                s,
                "| {} | {} | {} of {} | {} | {} | {} |",
                g.severity,
                g.title,
                g.runs,
                g.of_runs,
                g.count,
                ex.map(|e| format!("run {} at {}", e.run + 1, e.time)).unwrap_or_default(),
                g.summary.replace('|', "\\|")
            );
        }
        s.push('\n');
    }

    // Overruns.
    let _ = writeln!(s, "## Overruns and their causes\n");
    if overruns == 0 {
        let _ = writeln!(s, "No update was late in the watch runs.\n");
    } else {
        let _ = writeln!(
            s,
            "{overruns} update(s) were late. In the frames of those updates (the performance recording, S1), the busy time went to:\n"
        );
        let _ = writeln!(s, "| Routine | T-states | Share |\n|---|---|---|");
        for (n, t) in &r.causes.routines {
            let _ = writeln!(s, "| {n} | {t} | {:.0} % |", 100.0 * *t as f64 / r.causes.total_t.max(1) as f64);
        }
        s.push('\n');
    }

    // Clash.
    let _ = writeln!(s, "## Clash hot spots\n");
    let mut any = false;
    for h in &r.session.heat {
        let mut cells: Vec<(usize, u32)> = h.cells.iter().copied().enumerate().filter(|(_, n)| *n > 0).collect();
        if cells.is_empty() {
            continue;
        }
        any = true;
        cells.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let _ = writeln!(s, "{}: clash in {} of {} frames. The hottest cells (column,row):\n", h.machine, h.clash_frames, h.frames);
        for (c, n) in cells.iter().take(5) {
            let _ = writeln!(s, "* {},{}: {n} frames ({:.1} %)", c % 32, c / 32, 100.0 * *n as f64 / h.frames.max(1) as f64);
        }
        s.push('\n');
    }
    if !any {
        let _ = writeln!(s, "No clash was seen.\n");
    }

    // Rooms.
    let _ = writeln!(s, "## Rooms\n");
    match r.session.coverage.first() {
        None => {
            let _ = writeln!(s, "The game has no room map (`room_cur` and a Kit map named \"world\"): unreached rooms are not tracked.\n");
        }
        Some(c) => {
            let never: Vec<&str> = c.names.iter().zip(&c.runs).filter(|(_, n)| **n == 0).map(|(x, _)| x.as_str()).collect();
            let _ = writeln!(s, "Never entered: {}.\n", if never.is_empty() { "none".to_string() } else { never.join(", ") });
        }
    }

    // Runs.
    let _ = writeln!(s, "## Runs\n");
    let _ = writeln!(s, "| Run | Machine | Policy | Seed | Played | Outcome | Deaths | First death | Best score | Overruns |");
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|");
    for x in &r.runs {
        let outcome = r.session.runs.iter().find(|y| y.index == x.index).map_or("", |y| y.outcome.as_str());
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            x.index + 1,
            x.machine,
            x.policy,
            x.seed,
            clock(x.frames, hz),
            outcome,
            x.deaths.len(),
            x.deaths.first().map(|d| clock(d.frame, hz)).unwrap_or_else(|| "-".into()),
            x.best_score.map(|b| b.to_string()).unwrap_or_else(|| "-".into()),
            x.overruns
        );
    }
    s.push('\n');

    let _ = writeln!(s, "{VIEW_HEAD}\n");
    match &r.players_view {
        Some(p) => {
            let _ = writeln!(s, "{}\n", p.trim());
        }
        None => {
            let _ = writeln!(s, "Not written: no model was asked. The AI designer's `play_report` tool adds this paragraph.\n");
        }
    }
    s
}

/// The hottest clash cell over the machines: (cell, frames, machine).
fn hottest(r: &Report) -> Option<(usize, u32, String)> {
    r.session
        .heat
        .iter()
        .flat_map(|h| h.cells.iter().enumerate().map(move |(i, n)| (i, *n, h.machine.clone())))
        .filter(|x| x.1 > 0)
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
}
