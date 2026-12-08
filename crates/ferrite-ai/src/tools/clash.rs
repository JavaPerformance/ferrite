//! The clash studio (U5.2) for the AI, on the same model as the studio's
//! view (`zx_assets::clash`):
//! * `clash_report`: replays a recorded session of the project (S4's
//!   `.fzr`, or a fresh 60 s recording made headless and kept in memory)
//!   with the probe that reads the Kit's sprite table each time the
//!   engine has drawn; the heat map: where, how often, who; a PNG.
//! * `propose_colour_plan`: a new colour plan (`colours.asm`, the file the
//!   game assembles and reads): explicit settings, or one of the
//!   optimiser's plans scored on the session. A write the user approves
//!   first, seeing the file's diff and the worst frame before and after.
//! * `ulaplus_palette`: a ULAplus palette as the Kit's palette block
//!   (`palette.asm`, `up_palette`): read it (a colour set or all), or
//!   change entries (a write the user approves).

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use zx_assets::clash::{self, Frame, GAME_OWN, Heat, Lock, Own, PLAN_FILE, Plan, Probe, SpritePlan};
use zx_assets::ulaplus::Palette;
use zx_gfx::Image;

use super::{ApprovalRequest, Args, Effect, ProposalPicture, Tool, ToolOutput, object};
use crate::workspace::Workspace;

const SESSION: &str = "build/clash/session.fzr";
const PALETTE_FILE: &str = "palette.asm";
const PALETTE_LABEL: &str = "up_palette";

pub fn tools() -> Vec<Tool> {
    let session = json!({"type": "string", "description": "A recorded session of this game, project-relative (.fzr: the studio's Time travel > Save replay, the clash studio's build/clash/session.fzr, the playtester's). Default: build/clash/session.fzr when it exists, else a new recording."});
    vec![
        Tool::new(
            "clash_report",
            "The colour clash heat map of a recorded session of the project's game (Game Kit Sprites 2 games): \
             the session is replayed headless and, each time the engine has drawn, the Kit's sprite table is \
             read (which sprite is where, which cells it colours, with what). Reports how many frames clashed, \
             the score (clashing cell-frames), the hottest cells (column,row) with the first frame each \
             clashed in, the worst frame, and who clashed: a victim showing a culprit's colour (sprite \
             classes from colours.asm, else frame names; background; lock). A PNG of the map over the worst \
             frame. record: true makes a new 60 s recording first (the attract mode plays; bot: a seed makes \
             a random player press keys instead), kept in memory.",
            Effect::ReadOnly,
            object(
                json!({
                    "session": session.clone(),
                    "record": {"type": "boolean", "description": "Record a new session headless first (default: only when there is none)."},
                    "frames": {"type": "integer", "minimum": 250, "maximum": 15000, "description": "Frames to record (default 3000: 60 s)."},
                    "bot": {"type": "integer", "minimum": 0, "description": "A seeded bot plays instead of the attract mode."}
                }),
                &[],
            ),
            clash_report,
        )
        .approval(report_approval),
        Tool::new(
            "propose_colour_plan",
            "Change the project's colour plan, colours.asm (the game assembles it and reads its CP_ names, so \
             the engine uses exactly this plan): regions (hud_top: rows 0..hud_top-1 are the HUD; hud_bottom: \
             rows from it to 23; hud: the HUD's attribute), the playfield (field_paper 0-7, field_ink: an INK \
             with +64 BRIGHT, or 255 for the game's own), sprite classes (class, ink: INK +64 BRIGHT or 255 for \
             the game's own, own: ink = colours its cells' INK, whole = INK and PAPER, never = takes the \
             cell's colours), locks (col, row, attr) and unlock (col, row). Or optimise: true runs the clash \
             optimiser on the session's frames and proposes its plan number `choice` (1-3; the answer lists \
             all three with their scores). The user approves the write first, seeing the diff and the worst \
             frame before and after. Build the game again to see it run.",
            Effect::Writes,
            object(
                json!({
                    "optimise": {"type": "boolean"},
                    "choice": {"type": "integer", "minimum": 1, "maximum": 3},
                    "session": session,
                    "hud_top": {"type": "integer", "minimum": 0, "maximum": 24},
                    "hud_bottom": {"type": "integer", "minimum": 0, "maximum": 24},
                    "hud": {"type": "integer", "minimum": 0, "maximum": 255},
                    "field_paper": {"type": "integer", "minimum": 0, "maximum": 7},
                    "field_ink": {"type": "integer", "minimum": 0, "maximum": 255},
                    "sprites": {"type": "array", "items": {"type": "object", "properties": {
                        "class": {"type": "string"},
                        "ink": {"type": "integer", "minimum": 0, "maximum": 255},
                        "own": {"type": "string", "enum": ["ink", "whole", "never"]},
                        "remove": {"type": "boolean"}
                    }, "required": ["class"], "additionalProperties": false}},
                    "locks": {"type": "array", "items": {"type": "object", "properties": {
                        "col": {"type": "integer", "minimum": 0, "maximum": 31},
                        "row": {"type": "integer", "minimum": 0, "maximum": 23},
                        "attr": {"type": "integer", "minimum": 0, "maximum": 255}
                    }, "required": ["col", "row", "attr"], "additionalProperties": false}},
                    "unlock": {"type": "array", "items": {"type": "object", "properties": {
                        "col": {"type": "integer", "minimum": 0, "maximum": 31},
                        "row": {"type": "integer", "minimum": 0, "maximum": 23}
                    }, "required": ["col", "row"], "additionalProperties": false}},
                    "summary": {"type": "string"}
                }),
                &[],
            ),
            propose_colour_plan,
        )
        .approval(plan_approval),
        Tool::new(
            "ulaplus_palette",
            "The project's ULAplus palette (palette.asm, label up_palette: the Kit's palette block, \
             `ld hl,up_palette : call up_load`; the standard colours when there is none yet): 64 entries of \
             GRB 3:3:2 (G 0-7 in bits 7-5, R 0-7 in 4-2, B 0-3 in 1-0), four colour sets of 16 (INK 0-7 then \
             PAPER 0-7; an attribute's FLASH*2+BRIGHT picks the set). Lists a set (or all) with each entry's \
             RGB and the standard colour shown without ULAplus, and a PNG. entries changes some ({index 0-63, \
             grb}, or {set, paper, colour, grb}): a write the user approves first.",
            Effect::Writes,
            object(
                json!({
                    "set": {"type": "integer", "minimum": 0, "maximum": 3},
                    "entries": {"type": "array", "items": {"type": "object", "properties": {
                        "index": {"type": "integer", "minimum": 0, "maximum": 63},
                        "set": {"type": "integer", "minimum": 0, "maximum": 3},
                        "paper": {"type": "boolean"},
                        "colour": {"type": "integer", "minimum": 0, "maximum": 7},
                        "grb": {"type": "integer", "minimum": 0, "maximum": 255}
                    }, "required": ["grb"], "additionalProperties": false}}
                }),
                &[],
            ),
            ulaplus_palette,
        )
        .approval(palette_approval),
    ]
}

// ------------------------------------------------------------ sessions

/// The project's game, built: its tape, model and probe.
struct Game {
    tap_name: String,
    tap: Vec<u8>,
    model: zx::Model,
    probe: Probe,
}

fn game(ws: &Workspace) -> Result<Game, String> {
    let (b, m) = super::build::build_project(ws)?;
    let f = b.output.files.iter().find(|f| f.name.ends_with(".tap")).ok_or("the build made no .tap")?;
    let model = match m.model {
        zx_pack::Target::Spectrum128k => zx::Model::Spectrum128k,
        _ => zx::Model::Spectrum48k,
    };
    Ok(Game { tap_name: f.name.clone(), tap: f.data.clone(), model, probe: Probe::new(&b.output.symbols, "gfx_")? })
}

fn machine(model: zx::Model) -> zx::Machine {
    let mut m = zx::Machine::new(model);
    m.set_options(zx::Options { tape_sound: false, ..Default::default() });
    m
}

/// Record `frames` frames from the tape (no keys, or a seeded bot from
/// 25 s on): the replay file's bytes.
fn record(g: &Game, frames: u64, bot: Option<u64>) -> Result<Vec<u8>, String> {
    let mut m = machine(g.model);
    m.load_file(&g.tap_name, &g.tap)?;
    let mut h = zx_history::History::new(zx_history::Settings::default());
    let media = zx_history::Media { name: g.tap_name.clone(), data: Arc::new(g.tap.clone()) };
    h.begin(&m, zx_history::Origin::load(g.tap_name.clone(), Some(media)));
    let mut bot = bot.map(zx_history::Bot::new);
    for _ in 0..frames {
        if let Some(b) = &mut bot
            && h.position().frame > 50 * 25
        {
            b.frame(&mut m);
        }
        h.before_frame(&mut m);
        while m.run_frame().breakpoint {}
        h.after_run(&m);
    }
    h.save_replay(&m, "Ferrite clash_report")
}

/// Replay with the probe: every drawn frame (the studio's `clash::replay`).
fn replay(fzr: &[u8], probe: &Probe) -> Result<(Vec<Frame>, f64), String> {
    let r = zx_history::file::parse(fzr)?;
    let mut m = machine(r.model);
    let mut h = zx_history::History::new(zx_history::Settings::default());
    h.play_replay(&mut m, &r)?;
    if let Some(at) = probe.at {
        m.set_breakpoints(&[at]);
    }
    m.set_frame_skip(true);
    let mut frames: Vec<Frame> = Vec::new();
    let mut audio = Vec::new();
    while h.mode() == zx_history::Mode::Replay {
        h.before_frame(&mut m);
        let n = h.position().frame + 1;
        loop {
            if !m.run_frame().breakpoint {
                break;
            }
            let f = probe.observe(&|a| m.peek(a), n, true);
            match frames.last_mut() {
                Some(l) if l.n == n => *l = f,
                _ => frames.push(f),
            }
        }
        h.after_run(&m);
        audio.clear();
        m.take_audio(&mut audio);
        if probe.at.is_none() {
            frames.push(probe.observe(&|a| m.peek(a), h.position().frame, true));
        }
    }
    Ok((frames, r.frame_hz))
}

struct Recorded {
    frames: Vec<Frame>,
    hz: f64,
    from: String,
}

fn session(ws: &Workspace, a: &Args, g: &Game) -> Result<Recorded, String> {
    let given = a.str("session");
    let fresh = a.bool_or("record", false) || (given.is_none() && !ws.exists(SESSION));
    let (fzr, from) = if fresh {
        let frames = a.u64_or("frames", 3000).clamp(250, 15000);
        (record(g, frames, a.int("bot").map(|b| b as u64))?, format!("a new {:.0} s recording", frames as f64 / 50.0))
    } else {
        let rel = given.unwrap_or(SESSION);
        (ws.read(rel)?, rel.to_string())
    };
    let (frames, hz) = replay(&fzr, &g.probe)?;
    Ok(Recorded { frames, hz, from })
}

fn current_plan(ws: &Workspace) -> Result<(Plan, Option<String>), String> {
    if !ws.exists(PLAN_FILE) {
        return Ok((Plan::default(), None));
    }
    let text = ws.read_text(PLAN_FILE)?;
    Ok((Plan::parse(&text).map_err(|e| format!("{PLAN_FILE}: {e}"))?, Some(text)))
}

/// A frame drawn with these attributes, clash outlined (and heat).
fn picture(f: &Frame, attrs: &[u8], hits: &[clash::Hit], heat: Option<&Heat>) -> Image {
    let mut img = f.screen(attrs).render(false);
    let mut put = |x: usize, y: usize, rgb: [u8; 3], a: f32| {
        let o = (y * 256 + x) * 4;
        for (k, v) in rgb.iter().enumerate() {
            img.data[o + k] = (img.data[o + k] as f32 * (1.0 - a) + *v as f32 * a) as u8;
        }
    };
    if let Some(h) = heat {
        let max = h.cells.iter().copied().max().unwrap_or(1).max(1) as f32;
        for (c, n) in h.cells.iter().enumerate() {
            if *n > 0 {
                let t = (*n as f32 / max).sqrt();
                for y in 0..8 {
                    for x in 0..8 {
                        put((c % 32) * 8 + x, (c / 32) * 8 + y, [255, (200.0 * (1.0 - t)) as u8, 0], 0.35 + 0.5 * t);
                    }
                }
            }
        }
    }
    for hit in hits {
        let (cx, cy) = ((hit.cell % 32) * 8, (hit.cell / 32) * 8);
        for i in 0..8 {
            for (x, y) in [(cx + i, cy), (cx + i, cy + 7), (cx, cy + i), (cx + 7, cy + i)] {
                put(x, y, [255, 230, 0], 1.0);
            }
        }
    }
    img
}

fn scaled(img: &Image, s: usize) -> Image {
    let mut out = Image::new(img.width * s, img.height * s);
    for y in 0..out.height {
        for x in 0..out.width {
            let (o, i) = ((y * out.width + x) * 4, ((y / s) * img.width + x / s) * 4);
            out.data[o..o + 4].copy_from_slice(&img.data[i..i + 4]);
        }
    }
    out
}

fn report_approval(_ws: &Workspace, a: &Args) -> Vec<ApprovalRequest> {
    if a.bool_or("record", false) { super::machine::long_run(a, "frames", 2 * a.u64_or("frames", 3000)) } else { Vec::new() }
}

fn clash_report(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let g = game(ws)?;
    let (plan, _) = current_plan(ws)?;
    let s = session(ws, a, &g)?;
    let heat = Heat::of_session(&s.frames, &plan);
    let mut out = format!("Session: {} ({} frames drawn).\n", s.from, s.frames.len());
    out += &heat.report(s.hz);
    let worst = heat.worst_frame().and_then(|w| s.frames.iter().find(|f| f.n == w.0));
    let mut res = ToolOutput::text(out);
    if let Some(f) = worst {
        let c = clash::observed(f).unwrap_or_else(|| plan.colour(&plan, f, 8));
        let hits = clash::hits(f, &c, &plan.locks, &|o| plan.name_of(o));
        let img = scaled(&picture(f, &c.attrs, &hits, Some(&heat)), 2);
        res = res.with_image(img.encode_png(), img.width as u32, img.height as u32);
    }
    Ok(res)
}

// ---------------------------------------------------------------- plans

struct Proposed {
    plan: Plan,
    after: String,
    lines: Vec<String>,
    pictures: Vec<ProposalPicture>,
}

fn own_word(w: &str) -> Result<Own, String> {
    Own::ALL.into_iter().find(|o| o.word() == w).ok_or_else(|| format!("own is ink, whole or never, not '{w}'"))
}

fn propose(ws: &Workspace, a: &Args) -> Result<Proposed, String> {
    let (base, text) = current_plan(ws)?;
    let mut lines = Vec::new();
    let mut rec: Option<(Recorded, Plan)> = None;
    let mut plan = if a.bool_or("optimise", false) {
        let g = game(ws)?;
        let s = session(ws, a, &g)?;
        let o = clash::optimise(&base, &s.frames, Duration::from_secs(10));
        let k = a.u64_or("choice", 1).clamp(1, 3) as usize;
        let mut list = format!("current score {}; plans:", o.current);
        for (i, c) in o.plans.iter().enumerate() {
            let _ = write!(list, " {}. {} (score {})", i + 1, c.title, c.score);
        }
        lines.push(list);
        let c = o.plans.get(k - 1).ok_or_else(|| format!("the optimiser found {} plans with less clash; choice {k} is not one", o.plans.len()))?;
        lines.push(format!("plan {k}: {}, score {} → {}", c.title, o.current, c.score));
        let p = c.plan.clone();
        rec = Some((s, base.clone()));
        p
    } else {
        base.clone()
    };
    if let Some(v) = a.int("hud_top") {
        plan.hud_top = v as u8;
    }
    if let Some(v) = a.int("hud_bottom") {
        plan.hud_bottom = v as u8;
    }
    if plan.hud_top > plan.hud_bottom {
        return Err(format!("hud_top ({}) is below hud_bottom ({})", plan.hud_top, plan.hud_bottom));
    }
    if let Some(v) = a.int("hud") {
        plan.hud = v as u8;
    }
    if let Some(v) = a.int("field_paper") {
        plan.field_paper = v as u8;
    }
    if let Some(v) = a.int("field_ink") {
        plan.field_ink = v as u8;
    }
    for s in a.array("sprites") {
        let class = s.get("class").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
        if class.is_empty() || !class.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("a sprite class is letters, digits and _, not '{class}'"));
        }
        if s.get("remove").and_then(Value::as_bool).unwrap_or(false) {
            plan.sprites.retain(|p| p.class != class);
            continue;
        }
        let ink = s.get("ink").and_then(Value::as_u64).map(|v| v as u8);
        let own = s.get("own").and_then(Value::as_str).map(own_word).transpose()?;
        match plan.sprites.iter_mut().find(|p| p.class == class) {
            Some(p) => {
                p.ink = ink.unwrap_or(p.ink);
                p.own = own.unwrap_or(p.own);
            }
            None => plan.sprites.push(SpritePlan { class, ink: ink.unwrap_or(GAME_OWN), own: own.unwrap_or(Own::Ink) }),
        }
    }
    for l in a.array("locks") {
        let g = |k: &str| l.get(k).and_then(Value::as_u64).unwrap_or(0) as u8;
        let lock = Lock { col: g("col"), row: g("row"), attr: g("attr") };
        plan.locks.retain(|x| (x.col, x.row) != (lock.col, lock.row));
        plan.locks.push(lock);
    }
    for l in a.array("unlock") {
        let g = |k: &str| l.get(k).and_then(Value::as_u64).unwrap_or(0) as u8;
        plan.locks.retain(|x| (x.col, x.row) != (g("col"), g("row")));
    }
    if plan == base {
        return Err("that is the plan already: nothing to change".into());
    }
    lines.extend(plan.changes_from(&base));
    let name = ws.root().file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let after = match &text {
        Some(t) => plan.write(t),
        None => plan.new_file(&name),
    };
    // Before and after: the worst frame of the session, when there is one.
    if rec.is_none() && ws.exists(SESSION) {
        rec = game(ws).ok().and_then(|g| session(ws, a, &g).ok()).map(|s| (s, base.clone()));
    }
    let mut pictures = Vec::new();
    if let Some((s, recorded_under)) = &rec {
        let before = Heat::of_plan(&base, recorded_under, &s.frames);
        let after_h = Heat::of_plan(&plan, recorded_under, &s.frames);
        lines.push(format!("clash on the session: {} → {} cell-frames", before.total, after_h.total));
        if let Some(f) = before.worst_frame().and_then(|w| s.frames.iter().find(|f| f.n == w.0)) {
            let (cb, ca) = (base.colour(recorded_under, f, 8), plan.colour(recorded_under, f, 8));
            let hb = clash::hits(f, &cb, &base.locks, &|o| base.name_of(o));
            let ha = clash::hits(f, &ca, &plan.locks, &|o| plan.name_of(o));
            pictures.push(ProposalPicture {
                label: format!("frame {} (the worst)", f.n),
                before: Some(scaled(&picture(f, &cb.attrs, &hb, None), 2).encode_png()),
                after: Some(scaled(&picture(f, &ca.attrs, &ha, None), 2).encode_png()),
                note: format!("{} → {} clash cells", hb.len(), ha.len()),
            });
        }
    }
    Ok(Proposed { plan, after, lines, pictures })
}

fn plan_approval(ws: &Workspace, a: &Args) -> Vec<ApprovalRequest> {
    let Ok(p) = propose(ws, a) else { return Vec::new() };
    let mut v = super::files::write_approval_with(ws, "propose_colour_plan", PLAN_FILE, Some(p.after.into_bytes()));
    for r in &mut v {
        r.summary = format!("{}: {}", r.summary, p.lines.join("; "));
        if let Some(prop) = &mut r.proposal {
            prop.pictures = p.pictures.clone();
        }
    }
    v
}

fn propose_colour_plan(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let p = propose(ws, a)?;
    let existed = ws.write(PLAN_FILE, p.after.as_bytes())?;
    let mut out = format!("{} {PLAN_FILE}{}\n", if existed { "Changed" } else { "Created" }, a.str("summary").map(|s| format!(": {}", s.trim())).unwrap_or_default());
    for l in &p.lines {
        let _ = writeln!(out, "  {l}");
    }
    let _ = writeln!(out, "Build the game again: the engine reads the plan from {PLAN_FILE} ({} sprite classes, {} locks).", p.plan.sprites.len(), p.plan.locks.len());
    Ok(ToolOutput::text(out))
}

// -------------------------------------------------------------- palette

fn palette_now(ws: &Workspace) -> Result<(Palette, bool), String> {
    if !ws.exists(PALETTE_FILE) {
        return Ok((Palette::default(), false));
    }
    Ok((Palette::from_asm(&ws.read_text(PALETTE_FILE)?, PALETTE_LABEL).map_err(|e| format!("{PALETTE_FILE}: {e}"))?, true))
}

fn palette_changed(ws: &Workspace, a: &Args) -> Result<Option<(Palette, Palette)>, String> {
    let entries = a.array("entries");
    if entries.is_empty() {
        return Ok(None);
    }
    let (old, _) = palette_now(ws)?;
    let mut p = old;
    for e in entries {
        let grb = e.get("grb").and_then(Value::as_u64).unwrap_or(0) as u8;
        let i = match e.get("index").and_then(Value::as_u64) {
            Some(i) => i as usize,
            None => {
                let (Some(set), Some(c)) = (e.get("set").and_then(Value::as_u64), e.get("colour").and_then(Value::as_u64)) else {
                    return Err("an entry needs index, or set and colour (and paper)".into());
                };
                Palette::index(set as usize, e.get("paper").and_then(Value::as_bool).unwrap_or(false), c as usize)
            }
        };
        p.0[i] = grb;
    }
    Ok(Some((old, p)))
}

fn swatches(p: &Palette, sets: &[usize]) -> Image {
    let (w, h) = (16 * 16, sets.len() * 28);
    let mut img = Image::new(w, h);
    for (row, &set) in sets.iter().enumerate() {
        for k in 0..16 {
            let i = set * 16 + k;
            for (dy, rgb) in [(0usize, p.rgb(i)), (18, Palette::fallback_rgb(i))] {
                let hh = if dy == 0 { 16 } else { 8 };
                for y in 0..hh {
                    for x in 0..15 {
                        let o = (((row * 28) + dy + y) * w + k * 16 + x) * 4;
                        img.data[o..o + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                    }
                }
            }
        }
    }
    img
}

fn palette_approval(ws: &Workspace, a: &Args) -> Vec<ApprovalRequest> {
    let Ok(Some((old, new))) = palette_changed(ws, a) else { return Vec::new() };
    let mut v = super::files::write_approval_with(ws, "ulaplus_palette", PALETTE_FILE, Some(new.to_asm(PALETTE_LABEL).into_bytes()));
    let n = (0..64).filter(|i| old.0[*i] != new.0[*i]).count();
    for r in &mut v {
        r.summary = format!("{}: {n} ULAplus entries", r.summary);
        if let Some(prop) = &mut r.proposal {
            let all = [0, 1, 2, 3];
            prop.pictures = vec![ProposalPicture {
                label: "the palette (each set: ULAplus over the standard colours)".into(),
                before: Some(scaled(&swatches(&old, &all), 2).encode_png()),
                after: Some(scaled(&swatches(&new, &all), 2).encode_png()),
                note: format!("{n} entries"),
            }];
        }
    }
    v
}

fn ulaplus_palette(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let (p, written) = match palette_changed(ws, a)? {
        Some((_, new)) => {
            ws.write(PALETTE_FILE, new.to_asm(PALETTE_LABEL).as_bytes())?;
            (new, true)
        }
        None => (palette_now(ws)?.0, false),
    };
    let sets: Vec<usize> = match a.int("set") {
        Some(s) => vec![s as usize],
        None => vec![0, 1, 2, 3],
    };
    let mut out = String::new();
    if written {
        let _ = writeln!(out, "Wrote {PALETTE_FILE} ({PALETTE_LABEL}: ld hl,{PALETTE_LABEL} : call up_load).");
    } else if !ws.exists(PALETTE_FILE) {
        let _ = writeln!(out, "No {PALETTE_FILE} yet: the standard colours as ULAplus shows them.");
    }
    for &set in &sets {
        let _ = writeln!(out, "{}:", zx_assets::ulaplus::SETS[set]);
        for k in 0..16 {
            let i = set * 16 + k;
            let [r, g, b] = p.rgb(i);
            let [fr, fg, fb] = Palette::fallback_rgb(i);
            let _ = writeln!(out, "  {i:2} {} ${:02X} #{r:02X}{g:02X}{b:02X} (without ULAplus #{fr:02X}{fg:02X}{fb:02X})", Palette::describe(i), p.0[i]);
        }
    }
    let img = scaled(&swatches(&p, &sets), 2);
    Ok(ToolOutput::text(out).with_image(img.encode_png(), img.width as u32, img.height as u32))
}
