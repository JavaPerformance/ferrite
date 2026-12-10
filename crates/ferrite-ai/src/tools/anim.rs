//! The animation studio's operations (U5.3) for the AI: in-betweens
//! (`make_inbetweens`: between two key frames by morphing their shapes,
//! or between two poses of a cut-out rig), whole cycles from a rig
//! (`make_cycle`: walk, run, jump, attack; baked to frames on request),
//! smoothing a jerky motion path (`smooth_path`), a formation on a path
//! (`formation`: N actors, their spacing along it, the K3 wave it makes)
//! and a consistency critique (`critique_animation`: silhouette or size
//! jumps between frames, hit boxes off the pixels, the motion's fit, the
//! cost). Every change goes through `gfx_propose`'s path: an approval
//! card first, one undo step in the studio. Nothing applies silently.

use std::fmt::Write as _;

use serde_json::{Map, Value, json};
use zx_assets::anim as za;
use zx_assets::model::{Document, Item, Kind};
use zx_assets::path::{self, PathItem};
use zx_assets::rig::{self, Rig};
use zx_assets::text::item_text;

use super::{ApprovalRequest, Args, Effect, Tool, ToolOutput, object};
use crate::workspace::Workspace;

pub fn tools() -> Vec<Tool> {
    let file = json!({"type": "string", "description": "Project-relative .zxa or .anim file."});
    vec![
        Tool::new(
            "make_inbetweens",
            "In-between frames from two key poses, as an approved change to a graphics asset file. Pictures: from \
             and to name two images of one size; count new images NAME_1.. are made by morphing the silhouette \
             and the ink between them (lined up by the hotspots), hit boxes eased between. A cut-out rig: rig \
             names it, from and to are pose ticks; count poses are added between them (their angles eased).",
            Effect::Writes,
            object(
                json!({
                    "file": file.clone(),
                    "from": {"type": ["string", "integer"], "description": "An image, or a rig's pose tick."},
                    "to": {"type": ["string", "integer"]},
                    "count": {"type": "integer", "minimum": 1, "maximum": 8},
                    "rig": {"type": "string", "description": "In-between poses of this rig instead of pictures."},
                    "name": {"type": "string", "description": "The new images' name (default: from's name + _ib)."},
                    "summary": {"type": "string"}
                }),
                &["file", "from", "to"],
            ),
            make_inbetweens,
        )
        .approval(|ws, a| approval(ws, a, "make_inbetweens", as_inbetweens)),
        Tool::new(
            "make_cycle",
            "Poses a cut-out rig for a whole cycle (kind: walk, run, jump, attack) on its bones named head, torso, \
             arm_l, arm_r, leg_l, leg_r (others stay still); with bake, also bakes frames (count, default 8) and a \
             sequence RIG_cycle showing them (rotation by nearest neighbour, then the fix-pixels pass). An \
             approved change.",
            Effect::Writes,
            object(
                json!({
                    "file": file.clone(),
                    "rig": {"type": "string"},
                    "kind": {"type": "string", "enum": rig::CYCLES},
                    "bake": {"type": "boolean"},
                    "count": {"type": "integer", "minimum": 1, "maximum": 16},
                    "summary": {"type": "string"}
                }),
                &["file", "rig", "kind"],
            ),
            make_cycle,
        )
        .approval(|ws, a| approval(ws, a, "make_cycle", as_cycle)),
        Tool::new(
            "smooth_path",
            "Smooths a jerky motion path (its handles become even tangents through the nodes; strength 0-1, \
             default 1; the nodes stay). Says how jerky it was and is (the sharpest turn in degrees) and the \
             actor path table it compiles to. An approved change.",
            Effect::Writes,
            object(json!({"file": file.clone(), "path": {"type": "string"}, "strength": {"type": "number", "minimum": 0, "maximum": 1}, "summary": {"type": "string"}}), &["file", "path"]),
            smooth_path,
        )
        .approval(|ws, a| approval(ws, a, "smooth_path", as_smooth)),
        Tool::new(
            "formation",
            "Sets a motion path's formation: n actors on the same path, spacing updates apart (their offset along \
             it), each start moved by dx, dy, every other one on the mirrored path (mirror), of actor type. Says \
             the actor path tables it compiles to: path steps, bytes, the drawn error, the wave's bytes. An approved change.",
            Effect::Writes,
            object(
                json!({
                    "file": file.clone(),
                    "path": {"type": "string"},
                    "n": {"type": "integer", "minimum": 1, "maximum": 32},
                    "spacing": {"type": "integer", "minimum": 1, "maximum": 254},
                    "dx": {"type": "integer"},
                    "dy": {"type": "integer"},
                    "mirror": {"type": "boolean"},
                    "type": {"type": "integer", "minimum": 1, "maximum": 255},
                    "summary": {"type": "string"}
                }),
                &["file", "path", "n", "spacing"],
            ),
            formation,
        )
        .approval(|ws, a| approval(ws, a, "formation", as_formation)),
        Tool::new(
            "critique_animation",
            "A consistency critique of a sequence (an animation item): silhouette or size jumps between its \
             frames, hit boxes that do not match the pixels, how its motion compiles (path steps, the drawn \
             error), how jerky the path it follows is, its bytes as exported and its T-states an update.",
            Effect::ReadOnly,
            object(json!({"file": file, "sequence": {"type": "string"}}), &["file", "sequence"]),
            critique_animation,
        ),
    ]
}

fn load(ws: &Workspace, file: &str) -> Result<Document, String> {
    super::assets::load_doc(ws, file)
}

fn path_of(doc: &Document, name: &str) -> Result<PathItem, String> {
    za::path_item(doc, name).ok_or_else(|| format!("no path {name:?}"))
}

fn rig_of(doc: &Document, name: &str) -> Result<Rig, String> {
    doc.items
        .iter()
        .find_map(|it| match it {
            Item::Stub(s) if s.kind == Kind::Rig && s.name == name => Some(Rig::from_stub(s)),
            _ => None,
        })
        .ok_or_else(|| format!("no rig {name:?}"))?
}

/// A change as gfx_propose's input: the items' text and the summary.
fn proposal(file: &str, summary: String, items: Vec<Item>, a: &Args) -> Map<String, Value> {
    let text: String = items.iter().map(item_text).collect::<Vec<_>>().join("");
    let mut m = Map::new();
    m.insert("file".into(), json!(file));
    m.insert("summary".into(), json!(a.str("summary").map(str::trim).filter(|s| !s.is_empty()).map_or(summary, str::to_string)));
    m.insert("items".into(), json!(text));
    m
}

type Make = fn(&Workspace, &Args) -> Result<Map<String, Value>, String>;

fn approval(ws: &Workspace, a: &Args, tool: &str, make: Make) -> Vec<ApprovalRequest> {
    match make(ws, a) {
        Ok(m) => super::assets::propose_approval_for(ws, &Args(&m), tool),
        Err(_) => Vec::new(),
    }
}

fn run(ws: &mut Workspace, a: &Args, make: Make) -> Result<ToolOutput, String> {
    let m = make(ws, a)?;
    super::assets::propose(ws, &Args(&m))
}

fn tick(a: &Args, k: &str) -> Result<u32, String> {
    match a.value(k) {
        Some(Value::Number(n)) => n.as_u64().map(|v| v as u32).ok_or(format!("{k}: a tick")),
        Some(Value::String(s)) => s.parse().map_err(|_| format!("{k}: a tick")),
        _ => Err(format!("{k} missing")),
    }
}

fn as_inbetweens(ws: &Workspace, a: &Args) -> Result<Map<String, Value>, String> {
    let file = a.req_str("file")?;
    let doc = load(ws, file)?;
    let count = a.int("count").unwrap_or(1).clamp(1, 8) as usize;
    if let Some(r) = a.str("rig") {
        let rg = rig_of(&doc, r)?;
        let (from, to) = (tick(a, "from")?, tick(a, "to")?);
        if to <= from {
            return Err("to: a later tick than from".into());
        }
        let q = rig::inbetweens(&rg, from, to, count);
        return Ok(proposal(file, format!("{count} in-between pose{} of {r} between {from} and {to}", if count == 1 { "" } else { "s" }), vec![Item::Stub(q.to_stub())], a));
    }
    let (from, to) = (a.req_str("from")?, a.req_str("to")?);
    let fa = doc.image(from).ok_or_else(|| format!("no image {from:?}"))?;
    let fb = doc.image(to).ok_or_else(|| format!("no image {to:?}"))?;
    let base = a.str("name").map(str::to_string).unwrap_or_else(|| format!("{from}_ib"));
    let imgs = za::inbetween_images(fa, fb, count, &base)?;
    if let Some(clash) = imgs.iter().find(|i| doc.get(&i.name).is_some()) {
        return Err(format!("{} exists: give another name", clash.name));
    }
    Ok(proposal(file, format!("{count} in-betweens from {from} to {to}"), imgs.into_iter().map(Item::Image).collect(), a))
}

fn make_inbetweens(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    run(ws, a, as_inbetweens)
}

fn as_cycle(ws: &Workspace, a: &Args) -> Result<Map<String, Value>, String> {
    let file = a.req_str("file")?;
    let doc = load(ws, file)?;
    let name = a.req_str("rig")?;
    let kind = a.req_str("kind")?;
    let q = rig::cycle(&rig_of(&doc, name)?, kind)?;
    let mut items = vec![Item::Stub(q.to_stub())];
    let mut what = format!("a {kind} cycle for {name} ({} poses)", q.poses.len());
    if a.bool_or("bake", false) {
        let n = a.int("count").unwrap_or(8).clamp(1, 16) as usize;
        let (imgs, seq, fixed) = rig::bake(&q, &format!("{name}_cycle"), n, true);
        let _ = write!(what, ", baked to {n} frames ({} pixels fixed)", fixed.iter().sum::<usize>());
        items.extend(imgs.into_iter().map(Item::Image));
        items.push(Item::Anim(seq));
    }
    Ok(proposal(file, what, items, a))
}

fn make_cycle(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    run(ws, a, as_cycle)
}

fn fit_text(e: &path::Export) -> String {
    format!("{} path steps ({} bytes) for {} updates, drawn within {:.2} px; wave {} bytes", e.fit.steps.len(), e.fit.bytes(), e.fit.frames, e.fit.max_err, e.wave_bytes)
}

fn as_smooth(ws: &Workspace, a: &Args) -> Result<Map<String, Value>, String> {
    let file = a.req_str("file")?;
    let doc = load(ws, file)?;
    let name = a.req_str("path")?;
    let p = path_of(&doc, name)?;
    let strength = a.value("strength").and_then(Value::as_f64).unwrap_or(1.0);
    let q = path::smooth(&p, strength);
    if q == p {
        return Err(format!("{name} is as smooth as this makes it"));
    }
    let what = format!("smooth {name}: sharpest turn {:.0}° to {:.0}°; {}", path::jerk(&p), path::jerk(&q), fit_text(&path::export(&q)));
    Ok(proposal(file, what, vec![Item::Stub(q.to_stub())], a))
}

fn smooth_path(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    run(ws, a, as_smooth)
}

fn as_formation(ws: &Workspace, a: &Args) -> Result<Map<String, Value>, String> {
    let file = a.req_str("file")?;
    let doc = load(ws, file)?;
    let name = a.req_str("path")?;
    let mut p = path_of(&doc, name)?;
    let f = &mut p.formation;
    f.n = a.int("n").unwrap_or(1).clamp(1, 32) as u8;
    f.spacing = a.int("spacing").unwrap_or(8).clamp(1, 254) as u8;
    f.dx = a.int("dx").unwrap_or(0).clamp(-64, 64) as i16;
    f.dy = a.int("dy").unwrap_or(0).clamp(-64, 64) as i16;
    f.mirror = a.bool_or("mirror", false);
    f.ty = a.int("type").unwrap_or(f.ty as i64).clamp(1, 255) as u8;
    let head = format!("formation of {} on {name}, {} updates apart{}", f.n, f.spacing, if f.mirror { ", mirrored" } else { "" });
    let what = format!("{head}: {}", fit_text(&path::export(&p)));
    Ok(proposal(file, what, vec![Item::Stub(p.to_stub())], a))
}

fn formation(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    run(ws, a, as_formation)
}

fn critique_animation(ws: &mut Workspace, a: &Args) -> Result<ToolOutput, String> {
    let file = a.req_str("file")?;
    let doc = load(ws, file)?;
    let name = a.req_str("sequence")?;
    let seq = doc.anim(name).ok_or_else(|| format!("no sequence (animation) {name:?}"))?;
    let mut out = String::new();
    let len = za::length(&doc, seq);
    let _ = writeln!(out, "{name}: {} frames shown, {len} updates at {} fps", za::frames_of(seq).len(), seq.fps);
    let found = za::critique(&doc, seq);
    if found.is_empty() {
        let _ = writeln!(out, "consistency: no size or silhouette jumps; hit boxes fit the pixels");
    }
    for f in &found {
        let _ = writeln!(out, "finding: {}", f.text);
    }
    let e = za::sequence_export(&doc, seq, "gfx_");
    if let Some(f) = &e.fit {
        let _ = writeln!(out, "motion: {} path steps ({} bytes), the drawn pixel within {:.2} px", f.steps.len(), f.bytes(), f.max_err);
        if f.too_fast > 0 {
            let _ = writeln!(out, "finding: {} updates faster than the engine's 7.9 pixels an update", f.too_fast);
        }
    }
    if let Some(p) = za::followed_path(&doc, seq) {
        let j = path::jerk(&p);
        let _ = writeln!(out, "path {}: sharpest turn {j:.0}°{}", p.name, if j > 30.0 { " (jerky: smooth_path)" } else { "" });
    }
    let style = super::assets::style_sheet(ws)?.map(|x| x.1).unwrap_or_default();
    let c = za::sequence_cost(&doc, seq, &style, style.target.unwrap_or(zx_assets::Target::Zx48), 1);
    let _ = writeln!(
        out,
        "cost: {} bytes as exported (frames {}, steps {}, path {}, wave {}, tracks {}); {} T an update for one in flight ({:.1} % of a frame)",
        e.total(),
        e.frame_bytes,
        e.step_bytes,
        e.path_bytes,
        e.wave_bytes,
        e.track_bytes,
        c.total,
        c.pct()
    );
    Ok(ToolOutput::text(out))
}
