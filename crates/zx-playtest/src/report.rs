//! The session's files: findings.json (for the studio and the AI),
//! report.md and report.html (for people), the clash heat map and the
//! room coverage map as PNG. All local files.

use std::fmt::Write as _;
use std::path::Path;

use zx_sweep::image::Image;

use crate::session::{Coverage, Heat, Session, unhex};

/// The Spectrum's 16 colours (normal, then bright), 0xRRGGBB.
pub const PALETTE: [u32; 16] = [
    0x000000, 0x0000D7, 0xD70000, 0xD700D7, 0x00D700, 0x00D7D7, 0xD7D700, 0xD7D7D7, 0x000000, 0x0000FF, 0xFF0000,
    0xFF00FF, 0x00FF00, 0x00FFFF, 0xFFFF00, 0xFFFFFF,
];

/// A 6912-byte screen as a 256x192 picture.
pub fn screen_image(scr: &[u8]) -> Image {
    let mut img = Image::new(256, 192, 0);
    if scr.len() < 6912 {
        return img;
    }
    for y in 0..192 {
        for col in 0..32 {
            let off = ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col;
            let b = scr[off];
            let a = scr[6144 + (y / 8) * 32 + col];
            let bright = if a & 0x40 != 0 { 8 } else { 0 };
            let ink = PALETTE[(a & 7) as usize + bright];
            let paper = PALETTE[((a >> 3) & 7) as usize + bright];
            for bit in 0..8 {
                img.px[y * 256 + col * 8 + bit] = if b & (0x80 >> bit) != 0 { ink } else { paper };
            }
        }
    }
    img
}

/// A picture as RGBA bytes (for a texture): width, height, bytes.
pub fn to_rgba(img: &Image) -> (usize, usize, Vec<u8>) {
    let mut v = Vec::with_capacity(img.px.len() * 4);
    for &p in &img.px {
        v.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8, 255]);
    }
    (img.w, img.h, v)
}

fn dim(c: u32) -> u32 {
    let (r, g, b) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
    ((r / 3) << 16) | ((g / 3) << 8) | (b / 3)
}

/// The heat colour for a share 0..1 (Okabe-Ito orange to vermilion).
fn heat_colour(x: f64) -> u32 {
    let x = x.clamp(0.0, 1.0);
    let (a, b) = ((230.0, 159.0, 0.0), (213.0, 94.0, 0.0));
    let l = |p: f64, q: f64| (p + (q - p) * x) as u32;
    let lift = 0.2 + 0.8 * x;
    let (r, g, bl) = (l(a.0, b.0), l(a.1, b.1), l(a.2, b.2));
    (((r as f64 * lift) as u32) << 16) | (((g as f64 * lift) as u32) << 8) | (bl as f64 * lift) as u32
}

/// The heat map over the game's screen (dimmed), 2x, with the counts of
/// the hottest cells written in them.
pub fn heat_image(h: &Heat) -> Image {
    let scr = unhex(&h.screen);
    let base = screen_image(&scr);
    let max = h.cells.iter().copied().max().unwrap_or(0).max(1);
    let mut img = Image::new(512, 384 + 24, 0x202227);
    for y in 0..192 {
        for x in 0..256 {
            let c = dim(base.px[y * 256 + x]);
            img.fill_rect(x * 2, y * 2, 2, 2, c);
        }
    }
    for (i, &n) in h.cells.iter().enumerate() {
        if n == 0 {
            continue;
        }
        let (col, row) = (i % 32, i / 32);
        let x = n as f64 / max as f64;
        // Size and brightness both grow with the count (square root:
        // the rare cells stay visible, the screen shows around them).
        let v = x.sqrt();
        let size = 4 + (10.0 * v).round() as usize;
        let off = (16 - size) / 2;
        img.fill_rect(col * 16 + off, row * 16 + off, size, size, heat_colour(v));
        // The hottest cells also get a frame (shape, not only colour).
        if x >= 0.5 {
            img.frame_rect(col * 16, row * 16, 16, 16, 0xFFFFFF);
        }
    }
    let line = format!("clash {} of {} frames; max {} in a cell", h.clash_frames, h.frames, max);
    img.text(4, 384 + 8, &line, 0xAAACB2);
    img
}

/// Rooms on their grid: entered (with the runs that did), never
/// entered (✖ hatched), not on this machine (grey).
pub fn coverage_image(c: &Coverage) -> Image {
    let n = c.names.len();
    let (minx, maxx) = (c.at.iter().map(|a| a.0).min().unwrap_or(0), c.at.iter().map(|a| a.0).max().unwrap_or(0));
    let (miny, maxy) = (c.at.iter().map(|a| a.1).min().unwrap_or(0), c.at.iter().map(|a| a.1).max().unwrap_or(0));
    let (cw, ch) = (120usize, 44usize);
    let cols = (maxx - minx + 1).max(1) as usize;
    let rows = (maxy - miny + 1).max(1) as usize;
    // Rooms sharing a place go side by side.
    let mut img = Image::new(cols * cw + 8, rows * ch + 8 + 20, 0x202227);
    let total_runs = c.runs.iter().copied().max().unwrap_or(0).max(1);
    let mut used = std::collections::HashSet::new();
    for r in 0..n {
        let (mut gx, gy) = ((c.at[r].0 - minx) as usize, (c.at[r].1 - miny) as usize);
        while !used.insert((gx, gy)) {
            gx += 1;
        }
        if gx >= cols {
            continue;
        }
        let (x, y) = (4 + gx * cw, 4 + gy * ch);
        let (fill, label): (u32, String) = if !c.present[r] {
            (0x2A2C31, format!("not on {}", c.machine))
        } else if c.runs[r] == 0 {
            (0x3A1E18, "NEVER".into())
        } else {
            let share = c.runs[r] as f64 / total_runs as f64;
            (0x10301F + ((share * 40.0) as u32) * 0x000100, format!("{} runs", c.runs[r]))
        };
        img.fill_rect(x, y, cw - 4, ch - 4, fill);
        img.frame_rect(x, y, cw - 4, ch - 4, if c.present[r] && c.runs[r] == 0 { 0xFF6E46 } else { 0x6A6E78 });
        if c.present[r] && c.runs[r] == 0 {
            // Hatching: never entered.
            for k in (0..cw + ch).step_by(8) {
                for d in 0..(ch - 4) {
                    let xx = x + k + d;
                    if k + d >= ch - 4 && xx < x + cw - 4 && k + d - (ch - 4) < cw - 4 {
                        let px = x + (k + d - (ch - 4));
                        let py = y + (ch - 5 - d);
                        if px < img.w && py < img.h {
                            img.px[py * img.w + px] = 0x6A2A20;
                        }
                    }
                }
            }
        }
        let name: String = c.names[r].chars().take(13).collect();
        img.text(x + 4, y + 6, &name, 0xFFFFFF);
        // The map physics' verdict: no way in.
        let reach = match c.reachable.as_ref().map(|v| v[r]) {
            Some(false) if c.present[r] => ", blocked",
            _ => "",
        };
        let label = format!("{label}{reach}");
        img.text(x + 4, y + 22, &label.chars().take(14).collect::<String>(), 0xAAACB2);
    }
    let line = format!("{}: {} of {} rooms entered", c.machine, (0..n).filter(|&r| c.present[r] && c.runs[r] > 0).count(), (0..n).filter(|&r| c.present[r]).count());
    img.text(4, rows * ch + 12, &line, 0xAAACB2);
    img
}

fn md_escape(s: &str) -> String {
    s.replace('|', "\\|")
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// report.md.
pub fn markdown(s: &Session) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "# Playtest: {}\n", s.target);
    let _ = writeln!(
        o,
        "{} runs of {} min on {} ({}), seed {}; policies {}. {:.0} s wall on {} threads, {:.1} runs a minute per thread, {:.0} emulated minutes.\n",
        s.runs.len(),
        s.minutes,
        s.machines.join(", "),
        s.file,
        s.seed,
        s.policies.join(", "),
        s.wall_s,
        s.threads,
        s.runs_per_min_per_thread,
        s.emulated_s / 60.0
    );
    let _ = writeln!(o, "## Findings ({})\n", s.groups.len());
    if s.groups.is_empty() {
        let _ = writeln!(o, "Nothing found.\n");
    } else {
        let _ = writeln!(o, "| # | Severity | Finding | Runs | Times | Machines | First seen | Replay |");
        let _ = writeln!(o, "|---:|---|---|---:|---:|---|---|---|");
        for (i, g) in s.groups.iter().enumerate() {
            let e = g.examples.first();
            let first = e.map(|e| format!("run {} at {}", e.run + 1, e.time)).unwrap_or_else(|| "–".into());
            let replay = e
                .and_then(|e| e.replay.as_ref().map(|r| format!("[{}]({r}) at {}", r.rsplit('/').next().unwrap_or(r), frames_time(e.replay_at))))
                .unwrap_or_else(|| "–".into());
            let _ = writeln!(
                o,
                "| {} | {} | {}: {}{} | {} of {} | {} | {} | {} | {} |",
                i + 1,
                g.severity,
                g.title,
                md_escape(&g.key),
                if g.deliberate { " (looks deliberate)" } else { "" },
                g.runs,
                g.of_runs,
                g.count,
                g.machines.join(", "),
                first,
                replay
            );
        }
        let _ = writeln!(o);
        for (i, g) in s.groups.iter().enumerate() {
            let _ = writeln!(o, "### {}. {}: {}\n", i + 1, g.title, g.key);
            let _ = writeln!(o, "{}\n", g.summary);
            for e in &g.examples {
                let replay = match (&e.replay, &e.replay_error) {
                    (Some(r), _) => format!("replay `{r}` (the moment is at {} in it)", frames_time(e.replay_at)),
                    (None, Some(err)) => format!("no replay: {err}"),
                    _ => "no replay".into(),
                };
                let _ = writeln!(o, "* run {} ({}, {}, seed {}) at {}: {}; {}", e.run + 1, e.machine, e.policy, e.seed, e.time, e.evidence, replay);
            }
            let _ = writeln!(o);
        }
    }
    if !s.heat.is_empty() {
        let _ = writeln!(o, "## Clash heat map\n");
        for h in &s.heat {
            let _ = writeln!(o, "![{} clash heat map](heat-{}.png)\n", h.machine, h.machine);
            let _ = writeln!(o, "{}: clash in {} of {} frames.\n", h.machine, h.clash_frames, h.frames);
        }
    }
    if !s.coverage.is_empty() {
        let _ = writeln!(o, "## Rooms\n");
        for c in &s.coverage {
            let _ = writeln!(o, "![{} rooms](rooms-{}.png)\n", c.machine, c.machine);
            let _ = writeln!(o, "| Room | Runs that entered it | Seconds there | Physics model |");
            let _ = writeln!(o, "|---|---:|---:|---|");
            for r in 0..c.names.len() {
                if !c.present[r] {
                    continue;
                }
                let model = match c.reachable.as_ref().map(|v| v[r]) {
                    Some(true) => "reachable",
                    Some(false) => "unreachable",
                    None => "–",
                };
                let _ = writeln!(o, "| {} | {} | {:.0} | {} |", c.names[r], c.runs[r], c.frames[r] as f64 / 50.0, model);
            }
            let _ = writeln!(o);
        }
    }
    if !s.stacks.is_empty() {
        let _ = writeln!(o, "## Stack\n");
        for st in &s.stacks {
            match st.window {
                Some((lo, hi)) => {
                    let _ = writeln!(
                        o,
                        "* {}: deepest {} bytes of the ${lo:04X}-${hi:04X} stack ({} bytes), in run {}",
                        st.machine,
                        st.max_depth,
                        hi - lo,
                        st.run + 1
                    );
                }
                None => {
                    let _ = writeln!(o, "* {}: no stack window known or learned", st.machine);
                }
            }
        }
        let _ = writeln!(o);
    }
    let _ = writeln!(o, "## Runs\n");
    let _ = writeln!(o, "| Run | Machine | Policy | Seed | Outcome | Findings | Overruns / updates | Deepest stack | Rooms | ms |");
    let _ = writeln!(o, "|---:|---|---|---|---|---:|---:|---:|---:|---:|");
    for r in &s.runs {
        let _ = writeln!(
            o,
            "| {} | {} | {} | {} | {} | {} | {} / {} | {} | {} | {} |",
            r.index + 1,
            r.machine,
            r.policy,
            r.seed,
            r.outcome,
            r.findings,
            r.overruns,
            r.updates,
            r.max_depth,
            r.rooms_entered,
            r.host_ms
        );
    }
    if !s.notes.is_empty() {
        let _ = writeln!(o, "\n## Notes\n");
        for n in &s.notes {
            let _ = writeln!(o, "* {n}");
        }
    }
    let _ = writeln!(
        o,
        "\nReplays open in Ferrite (File > Open, or the Playtest tab's Open replay). Every run is deterministic: the same seed plays the same game."
    );
    o
}

fn frames_time(f: u64) -> String {
    let s = f as f64 / 50.0;
    format!("{}:{:05.2}", (s / 60.0) as u64, s % 60.0)
}

/// report.html: the same as the markdown, self-contained but for the
/// pictures and replays beside it.
pub fn html(s: &Session) -> String {
    let mut o = String::new();
    let _ = write!(
        o,
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>Playtest: {}</title>\n<style>\
body{{background:#202227;color:#aaacb2;font:14px/1.45 sans-serif;margin:24px;max-width:1200px}}\
h1,h2,h3{{color:#fff;font-weight:600}} table{{border-collapse:collapse;margin:8px 0}}\
td,th{{border-bottom:1px solid #30333a;padding:3px 8px;text-align:left;vertical-align:top}}\
td.n{{text-align:right;font-family:monospace}} a{{color:#6eafff}} code{{color:#ddd}}\
.error{{color:#ff6e46}} .warning{{color:#f0d23c}} .info{{color:#fff}}</style></head><body>\n",
        html_escape(&s.target)
    );
    let _ = writeln!(o, "<h1>Playtest: {}</h1>", html_escape(&s.target));
    let _ = writeln!(
        o,
        "<p>{} runs of {} min on {} (<code>{}</code>), seed {}; policies {}. {:.0} s wall on {} threads, {:.1} runs a minute per thread.</p>",
        s.runs.len(),
        s.minutes,
        html_escape(&s.machines.join(", ")),
        html_escape(&s.file),
        s.seed,
        html_escape(&s.policies.join(", ")),
        s.wall_s,
        s.threads,
        s.runs_per_min_per_thread
    );
    let _ = writeln!(o, "<h2>Findings ({})</h2>", s.groups.len());
    if s.groups.is_empty() {
        let _ = writeln!(o, "<p>Nothing found.</p>");
    } else {
        let _ = writeln!(o, "<table><tr><th>#</th><th>Severity</th><th>Finding</th><th>Runs</th><th>Times</th><th>Machines</th><th>Evidence</th><th>Replays</th></tr>");
        for (i, g) in s.groups.iter().enumerate() {
            let icon = match g.severity.as_str() {
                "error" => "✖",
                "warning" => "⚠",
                _ => "ℹ",
            };
            let replays: Vec<String> = g
                .examples
                .iter()
                .filter_map(|e| {
                    e.replay.as_ref().map(|r| {
                        let shot = e.shot.as_ref().map_or(String::new(), |p| {
                            format!("<br><img src=\"{}\" width=\"256\" height=\"192\" alt=\"the screen at the moment\">", html_escape(p))
                        });
                        format!("<a href=\"{}\">run {} at {}</a>{shot}", html_escape(r), e.run + 1, e.time)
                    })
                })
                .collect();
            let _ = writeln!(
                o,
                "<tr><td class=n>{}</td><td class=\"{}\">{icon} {}</td><td><b>{}</b>: {}{}</td><td class=n>{} of {}</td><td class=n>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                i + 1,
                g.severity,
                g.severity,
                html_escape(&g.title),
                html_escape(&g.key),
                if g.deliberate { " (looks deliberate)" } else { "" },
                g.runs,
                g.of_runs,
                g.count,
                html_escape(&g.machines.join(", ")),
                html_escape(&g.summary),
                replays.join("<br>")
            );
        }
        let _ = writeln!(o, "</table>");
    }
    for h in &s.heat {
        let _ = writeln!(o, "<h2>Clash heat map: {}</h2><img src=\"heat-{}.png\" alt=\"clash heat map, {}\">", h.machine, h.machine, h.machine);
    }
    for c in &s.coverage {
        let _ = writeln!(o, "<h2>Rooms: {}</h2><img src=\"rooms-{}.png\" alt=\"rooms entered, {}\">", c.machine, c.machine, c.machine);
    }
    let _ = writeln!(o, "<h2>Runs</h2><table><tr><th>Run</th><th>Machine</th><th>Policy</th><th>Seed</th><th>Outcome</th><th>Findings</th><th>Overruns</th><th>Deepest stack</th><th>Rooms</th></tr>");
    for r in &s.runs {
        let _ = writeln!(
            o,
            "<tr><td class=n>{}</td><td>{}</td><td>{}</td><td><code>{}</code></td><td>{}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{}</td></tr>",
            r.index + 1,
            r.machine,
            r.policy,
            r.seed,
            html_escape(&r.outcome),
            r.findings,
            r.overruns,
            r.max_depth,
            r.rooms_entered
        );
    }
    let _ = writeln!(o, "</table>");
    if !s.notes.is_empty() {
        let _ = writeln!(o, "<h2>Notes</h2><ul>");
        for n in &s.notes {
            let _ = writeln!(o, "<li>{}</li>", html_escape(n));
        }
        let _ = writeln!(o, "</ul>");
    }
    let _ = writeln!(o, "</body></html>");
    o
}

/// Write findings.json, report.md, report.html and the pictures into `dir`.
pub fn write(s: &Session, dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let json = serde_json::to_string_pretty(s).map_err(std::io::Error::other)?;
    std::fs::write(dir.join("findings.json"), json)?;
    std::fs::write(dir.join("report.md"), markdown(s))?;
    std::fs::write(dir.join("report.html"), html(s))?;
    for h in &s.heat {
        heat_image(h).save_png(&dir.join(format!("heat-{}.png", h.machine)))?;
    }
    for c in &s.coverage {
        coverage_image(c).save_png(&dir.join(format!("rooms-{}.png", c.machine)))?;
    }
    Ok(())
}
