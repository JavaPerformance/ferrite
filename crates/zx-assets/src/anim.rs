//! U5.3a: keyframe animation on K3's sequences. An animation item
//! ([`AnimItem`]) is one named sequence: its K3 step list (which frame,
//! for how many game updates: what `anim_tick` reads) and its keyframe
//! tracks:
//!
//! | track kind | value | what |
//! |---|---|---|
//! | `x`, `y` | pixels | the position, an offset from the path's (or 0) |
//! | `path` | percent | progress along the path item the track names |
//! | `speed` | pixels an update | speed along the path the track names (when it has no `path` track) |
//! | `colour` | 0-15 | the sprite's INK (8-15 bright) |
//! | `visible` | 0 or 1 | shown or hidden |
//!
//! Keys ease to the next key ([`ease`]): hold (step), linear, ease in, out,
//! in and out, or a cubic Bezier with handles. Everything is plain `f64`
//! arithmetic in a fixed order, so the same document evaluates to the same
//! numbers on every run ([`bake`] is what the preview, the costs and the
//! export read).

use zx_gfx::anim::Step;

use crate::model::{AnimItem, Document, Ease, Item, Key, Kind, Track};
use crate::path::PathItem;

/// The sequence names the editor offers (K3's usual set).
pub const SEQUENCES: [&str; 5] = ["idle", "walk", "jump", "attack", "die"];

/// The track kinds the timeline shows, in its order.
pub const TRACK_KINDS: [&str; 6] = ["x", "y", "path", "speed", "colour", "visible"];

/// The curve of an ease from 0 to 1: `u` in 0..=1 (clamped) to 0..=1
/// (a cubic Bezier may overshoot with handles outside 0-100).
pub fn ease(e: Ease, u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    match e {
        Ease::Hold => {
            if u >= 1.0 {
                1.0
            } else {
                0.0
            }
        }
        Ease::Linear => u,
        Ease::In => u * u,
        Ease::Out => 1.0 - (1.0 - u) * (1.0 - u),
        Ease::InOut => {
            if u < 0.5 {
                2.0 * u * u
            } else {
                1.0 - 2.0 * (1.0 - u) * (1.0 - u)
            }
        }
        Ease::Cubic(x1, y1, x2, y2) => cubic(x1 as f64 / 100.0, y1 as f64 / 100.0, x2 as f64 / 100.0, y2 as f64 / 100.0, u),
    }
}

/// CSS's cubic-bezier(x1, y1, x2, y2) at `u`: the curve from (0, 0) to
/// (1, 1) solved for x = u by bisection (60 halvings: exact to the last
/// bits, and the same every run). x1 and x2 are clamped to 0..=1 so the
/// curve is a function of x.
pub fn cubic(x1: f64, y1: f64, x2: f64, y2: f64, u: f64) -> f64 {
    let (x1, x2) = (x1.clamp(0.0, 1.0), x2.clamp(0.0, 1.0));
    let b = |p1: f64, p2: f64, s: f64| {
        let r = 1.0 - s;
        3.0 * r * r * s * p1 + 3.0 * r * s * s * p2 + s * s * s
    };
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if b(x1, x2, mid) < u {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    b(y1, y2, 0.5 * (lo + hi))
}

/// A track's value at tick `t` (numbers; None for an empty track or a
/// value that is not a number). Before the first key: its value; after
/// the last: the last's; between: eased by the earlier key's ease.
pub fn value_at(track: &Track, t: f64) -> Option<f64> {
    let keys: Vec<(f64, f64, Ease)> = track.keys.iter().filter_map(|k| k.value.parse::<f64>().ok().map(|v| (k.t as f64, v, k.ease))).collect();
    let first = keys.first()?;
    if t <= first.0 {
        return Some(first.1);
    }
    for w in keys.windows(2) {
        let ((t0, v0, e), (t1, v1, _)) = (w[0], w[1]);
        if t < t1 {
            let u = (t - t0) / (t1 - t0);
            return Some(v0 + (v1 - v0) * ease(e, u));
        }
    }
    keys.last().map(|k| k.1)
}

/// The track of a kind (the first; `path` and `speed` tracks also name
/// their path).
pub fn track<'a>(a: &'a AnimItem, kind: &str) -> Option<&'a Track> {
    a.tracks.iter().find(|t| t.kind == kind)
}

/// Frames until the sequence repeats or ends: its steps' or, when longer,
/// up to its last key.
pub fn duration(a: &AnimItem) -> u32 {
    let keys = a.tracks.iter().flat_map(|t| t.keys.last()).map(|k| k.t + 1).max().unwrap_or(0);
    a.duration().max(keys).max(1)
}

/// The state of a sequence at one tick: what the engine would show.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub t: u32,
    /// The frame shown (None: hidden by a step or the visible track).
    pub image: Option<String>,
    pub x: f64,
    pub y: f64,
    /// Percent along the path, when the sequence follows one.
    pub progress: Option<f64>,
    pub colour: Option<u8>,
    pub visible: bool,
}

/// Where along a path `t` updates in: by its `path` track (percent), or
/// its `speed` track integrated tick by tick (pixels an update), or the
/// path's own speed. Returns (distance in pixels, percent).
fn path_distance(a: &AnimItem, p: &PathItem, t: u32, len: f64) -> (f64, f64) {
    if let Some(tr) = a.tracks.iter().find(|tr| tr.kind == "path" && tr.name == p.name)
        && let Some(v) = value_at(tr, t as f64)
    {
        let pc = v.clamp(0.0, 100.0);
        return (pc * len / 100.0, pc);
    }
    let speed = a.tracks.iter().find(|tr| tr.kind == "speed" && tr.name == p.name);
    let mut d = 0.0;
    for k in 0..t {
        let s = match speed {
            Some(tr) => value_at(tr, k as f64).unwrap_or(0.0),
            None => p.speed_at(d, len),
        };
        d = (d + s.max(0.0)).min(len);
    }
    (d, if len > 0.0 { 100.0 * d / len } else { 0.0 })
}

/// The path a sequence follows (its `path` or `speed` track's name).
pub fn followed_path(doc: &Document, a: &AnimItem) -> Option<PathItem> {
    let name = a.tracks.iter().find(|t| t.kind == "path" || t.kind == "speed")?.name.clone();
    path_item(doc, &name)
}

/// A path item of the document, read.
pub fn path_item(doc: &Document, name: &str) -> Option<PathItem> {
    doc.items.iter().find_map(|it| match it {
        Item::Stub(s) if s.kind == Kind::Path && s.name == name => PathItem::from_stub(s).ok(),
        _ => None,
    })
}

/// Evaluate a sequence at tick `t` (folded into its loop by the caller
/// when it wants a repeating preview).
pub fn evaluate(doc: &Document, a: &AnimItem, t: u32) -> State {
    let image = if a.steps.is_empty() { None } else { a.image_at(t) };
    let (mut x, mut y, mut progress) = (0.0, 0.0, None);
    if let Some(p) = followed_path(doc, a) {
        let curve = p.flatten();
        let len = curve.length();
        let (d, pc) = path_distance(a, &p, t, len);
        (x, y) = curve.at(d);
        progress = Some(pc);
    }
    let tf = t as f64;
    if let Some(v) = track(a, "x").and_then(|tr| value_at(tr, tf)) {
        x += v;
    }
    if let Some(v) = track(a, "y").and_then(|tr| value_at(tr, tf)) {
        y += v;
    }
    let colour = track(a, "colour").and_then(|tr| value_at(tr, tf)).map(|v| v.round().clamp(0.0, 15.0) as u8);
    let visible = track(a, "visible").and_then(|tr| value_at(tr, tf)).is_none_or(|v| v >= 0.5);
    let shown = visible && (a.steps.is_empty() || image.is_some());
    State { t, image: if shown { image } else { None }, x, y, progress, colour, visible: shown }
}

/// Updates the sequence lasts in the document: its [`duration`], or as
/// long as the path it follows takes at the path's own speed (a `path`
/// track without keys).
pub fn length(doc: &Document, a: &AnimItem) -> u32 {
    let mut n = duration(a);
    let by_path_speed = a.tracks.iter().any(|t| t.kind == "path" && t.keys.is_empty()) && !a.tracks.iter().any(|t| t.kind == "speed" && !t.keys.is_empty());
    if by_path_speed && let Some(p) = followed_path(doc, a) {
        n = n.max(p.samples().len() as u32);
    }
    n
}

/// Every tick of the sequence, 0 to its [`length`].
pub fn bake(doc: &Document, a: &AnimItem) -> Vec<State> {
    (0..length(doc, a)).map(|t| evaluate(doc, a, t)).collect()
}

/// Positions of a sequence's motion, one an update (for the path export).
pub fn motion(doc: &Document, a: &AnimItem) -> Vec<(f64, f64)> {
    bake(doc, a).iter().map(|s| (s.x, s.y)).collect()
}

// ------------------------------------------------------------ key edits

/// Put a key on track `name` (made with `kind` if missing): replaces the
/// key at the same tick, else goes in time order.
pub fn set_key(a: &mut AnimItem, name: &str, kind: &str, t: u32, value: &str, ease: Ease) {
    let i = match a.tracks.iter().position(|tr| tr.name == name) {
        Some(i) => i,
        None => {
            a.tracks.push(Track { name: name.to_string(), kind: kind.to_string(), keys: Vec::new() });
            a.tracks.len() - 1
        }
    };
    let keys = &mut a.tracks[i].keys;
    let key = Key { t, value: value.to_string(), ease };
    match keys.binary_search_by_key(&t, |k| k.t) {
        Ok(j) => keys[j] = key,
        Err(j) => keys.insert(j, key),
    }
}

/// Remove the key at tick `t` of track `name` (and the track when it is
/// left empty). False when there was none.
pub fn remove_key(a: &mut AnimItem, name: &str, t: u32) -> bool {
    let Some(i) = a.tracks.iter().position(|tr| tr.name == name) else { return false };
    let Some(j) = a.tracks[i].keys.iter().position(|k| k.t == t) else { return false };
    a.tracks[i].keys.remove(j);
    if a.tracks[i].keys.is_empty() {
        a.tracks.remove(i);
    }
    true
}

/// Move a key in time; refused (false) onto another key.
pub fn move_key(a: &mut AnimItem, name: &str, from: u32, to: u32) -> bool {
    let Some(tr) = a.tracks.iter_mut().find(|tr| tr.name == name) else { return false };
    if from == to || tr.keys.iter().any(|k| k.t == to) {
        return false;
    }
    let Some(j) = tr.keys.iter().position(|k| k.t == from) else { return false };
    let mut k = tr.keys.remove(j);
    k.t = to;
    let at = tr.keys.partition_point(|x| x.t < to);
    tr.keys.insert(at, k);
    true
}

/// A new named sequence from a template, on the frames given (it cycles
/// through them): idle (two frames, slow), walk (four, a bob), jump (an
/// arc on `y`, eased), attack (a quick strike, held), die (a blink, then
/// hidden).
pub fn template(kind: &str, name: &str, frames: &[String]) -> AnimItem {
    let f = |i: usize| frames.get(i % frames.len().max(1)).cloned().unwrap_or_default();
    let mut a = AnimItem::new(name, Vec::new());
    match kind {
        "walk" => {
            a.steps = (0..4).map(|i| Step::Show(f(i), 4)).chain([Step::Goto(0)]).collect();
            set_key(&mut a, "bob", "y", 0, "0", Ease::Out);
            set_key(&mut a, "bob", "y", 4, "-1", Ease::In);
            set_key(&mut a, "bob", "y", 8, "0", Ease::Out);
            set_key(&mut a, "bob", "y", 12, "-1", Ease::In);
            set_key(&mut a, "bob", "y", 15, "0", Ease::Linear);
        }
        "jump" => {
            a.steps = vec![Step::Show(f(0), 4), Step::Show(f(1), 24), Step::Show(f(0), 4), Step::Stop];
            set_key(&mut a, "arc", "y", 0, "0", Ease::Out);
            set_key(&mut a, "arc", "y", 16, "-24", Ease::In);
            set_key(&mut a, "arc", "y", 31, "0", Ease::Hold);
        }
        "attack" => {
            a.steps = vec![Step::Show(f(0), 3), Step::Show(f(1), 3), Step::Show(f(2), 6), Step::Stop];
            set_key(&mut a, "lunge", "x", 0, "0", Ease::Cubic(20, 0, 30, 100));
            set_key(&mut a, "lunge", "x", 6, "4", Ease::InOut);
            set_key(&mut a, "lunge", "x", 11, "0", Ease::Hold);
        }
        "die" => {
            a.steps = vec![Step::Show(f(0), 16), Step::Hide];
            for (k, t) in [0u32, 2, 4, 6, 8, 10, 12, 14].iter().enumerate() {
                set_key(&mut a, "blink", "visible", *t, if k % 2 == 0 { "1" } else { "0" }, Ease::Hold);
            }
        }
        _ => {
            a.steps = vec![Step::Show(f(0), 12), Step::Show(f(1), 12), Step::Goto(0)];
        }
    }
    a
}

/// The colour (`colour`) and visibility (`visible`) tracks as data the
/// game can apply (the Kit's animation lists carry frames only): pairs
/// `db tick, value`, ending `db $FF`. Bytes: 2 a key + 1.
pub fn track_table(a: &AnimItem, kind: &str, label: &str) -> Option<(String, usize)> {
    let tr = track(a, kind)?;
    let mut s = format!("; {} track of {} ({} keys): db tick, value ... $FF\n{label}:\n", kind, a.name, tr.keys.len());
    for k in &tr.keys {
        let v = k.value.parse::<f64>().unwrap_or(0.0).round().clamp(0.0, 255.0) as u8;
        s.push_str(&format!("        db {},{}\n", k.t.min(254), v));
    }
    s.push_str("        db $FF\n");
    Some((s, 2 * tr.keys.len() + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eases_end_where_they_should() {
        for e in Ease::ALL.into_iter().chain([Ease::Cubic(42, 0, 58, 100)]) {
            assert_eq!(ease(e, 1.0), 1.0, "{e:?}");
            assert_eq!(ease(e, 0.0), 0.0, "{e:?}");
        }
    }

    #[test]
    fn keys_go_in_order_and_move() {
        let mut a = AnimItem::new("a", Vec::new());
        set_key(&mut a, "x", "x", 10, "5", Ease::Linear);
        set_key(&mut a, "x", "x", 0, "0", Ease::Linear);
        set_key(&mut a, "x", "x", 10, "6", Ease::Linear);
        assert_eq!(a.tracks[0].keys.iter().map(|k| k.t).collect::<Vec<_>>(), [0, 10]);
        assert_eq!(value_at(&a.tracks[0], 5.0), Some(3.0));
        assert!(!move_key(&mut a, "x", 0, 10));
        assert!(move_key(&mut a, "x", 10, 20));
        assert_eq!(value_at(&a.tracks[0], 10.0), Some(3.0));
        assert!(remove_key(&mut a, "x", 0));
        assert!(remove_key(&mut a, "x", 20));
        assert!(a.tracks.is_empty());
    }
}

// ------------------------------------------------- export and costs (U5.3e)

/// What a sequence exports: its frames and step list (K3's animation
/// format, as the build writes them), its motion as a path table (and the
/// formation's wave), its colour and visibility tables. `asm` is all of
/// it; the byte counts are what the assembler lays out.
#[derive(Clone, Debug, PartialEq)]
pub struct SeqExport {
    pub asm: String,
    pub frames: Vec<String>,
    pub frame_bytes: usize,
    pub step_bytes: usize,
    pub path_bytes: usize,
    pub wave_bytes: usize,
    pub track_bytes: usize,
    /// The motion's fit (a followed path, or the x/y tracks as a path).
    pub fit: Option<crate::path::Fit>,
}

impl SeqExport {
    pub fn total(&self) -> usize {
        self.frame_bytes + self.step_bytes + self.path_bytes + self.wave_bytes + self.track_bytes
    }
}

/// The images a sequence's steps show, in first-shown order.
pub fn frames_of(a: &AnimItem) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in &a.steps {
        if let Step::Show(n, _) = s
            && !out.contains(n)
        {
            out.push(n.clone());
        }
    }
    out
}

/// Export one sequence with label prefix `prefix` (as the build's `gfx_`).
pub fn sequence_export(doc: &Document, a: &AnimItem, prefix: &str) -> SeqExport {
    let frames = frames_of(a);
    let mut sub = Document::default();
    for f in &frames {
        if let Some(i) = doc.image(f) {
            let mut i = i.clone();
            i.mirror_of = None;
            sub.items.push(Item::Image(i));
        }
    }
    let steps = AnimItem { tracks: Vec::new(), ..a.clone() };
    sub.items.push(Item::Anim(steps));
    let (mut asm, _) = crate::export::to_asm(&sub, prefix);
    let frame_bytes: usize = frames.iter().filter_map(|f| doc.image(f)).map(|i| zx_gfx::anim::frame_bytes(&i.flattened(), i.shifts)).sum();
    let step_bytes = 3 * a.steps.len();
    let (mut path_bytes, mut wave_bytes, mut fit) = (0, 0, None);
    let follows = followed_path(doc, a);
    let moves = a.tracks.iter().any(|t| (t.kind == "x" || t.kind == "y") && t.keys.len() > 1);
    if let Some(p) = follows.as_ref().filter(|_| !moves) {
        let mut p = p.clone();
        p.name = format!("{prefix}{}", crate::path::label(&p.name));
        let e = crate::path::export(&p);
        asm.push_str(&e.asm);
        path_bytes = e.path_bytes;
        wave_bytes = e.wave_bytes;
        fit = Some(e.fit);
    } else if follows.is_some() || moves {
        // Keyframed motion: the positions, as a path from where it starts.
        let m = motion(doc, a);
        let f = crate::path::fit(&m, 0.2, crate::path::End::Stop);
        let lab = format!("{prefix}{}_motion", crate::path::label(&a.name));
        asm.push_str(&format!("; motion of {}: {} steps, {} bytes, {} updates; drawn within {:.2} px\n{lab}:\n", a.name, f.steps.len(), f.bytes(), f.frames, f.max_err));
        for s in &f.steps {
            let b = s.bytes();
            asm.push_str(&format!("        db {},{},{},{}\n", b[0], s.a, s.b, b[3]));
        }
        path_bytes = f.bytes();
        fit = Some(f);
    }
    let mut track_bytes = 0;
    for (kind, suffix) in [("colour", "colour"), ("visible", "visible")] {
        if let Some((t, n)) = track_table(a, kind, &format!("{prefix}{}_{suffix}", a.name)) {
            asm.push_str(&t);
            track_bytes += n;
        }
    }
    SeqExport { asm, frames, frame_bytes, step_bytes, path_bytes, wave_bytes, track_bytes, fit }
}

/// T-states one update of a sequence costs, from the Kit's figures.
#[derive(Clone, Debug, PartialEq)]
pub struct SeqCost {
    /// Drawing its largest frame (the spr2_blit contract), each update.
    pub draw: u32,
    /// anim_tick's share for one slot.
    pub anim: u32,
    /// act_update's share for one actor (when it moves on a path).
    pub actor: u32,
    /// Actors in flight at once (a formation's, else 1).
    pub actors: u32,
    pub total: u32,
    /// The target's frame (T-states) and the updates a second.
    pub frame_t: u32,
    pub fps: u8,
    /// Where the numbers come from.
    pub sources: Vec<String>,
}

impl SeqCost {
    /// Share of one frame, percent.
    pub fn pct(&self) -> f32 {
        100.0 * self.total as f32 / self.frame_t.max(1) as f32
    }
}

/// anim_tick for four slots, one changing frame: 870-1,060 T
/// (games/kit/README.md): a slot's share.
pub const ANIM_TICK_SLOT: u32 = 265;
/// act_update in Swarm: about 1,900 T a frame for 3 actors
/// (games/kit/README.md): an actor's share.
pub const ACT_UPDATE_ACTOR: u32 = 634;

/// The cost of one update of the sequence on `target`, `in_flight`
/// actors of it at once (a formation's ACT_MAX, say).
pub fn sequence_cost(doc: &Document, a: &AnimItem, style: &crate::StyleSheet, target: crate::Target, in_flight: u32) -> SeqCost {
    let kit = crate::cost::KitCosts::builtin();
    let mut sources = Vec::new();
    let mut draw = 0;
    for f in frames_of(a) {
        if let Some(i) = doc.image(&f)
            && let Some(d) = crate::cost::image_draw(i, style, kit)
        {
            if d.hi > draw {
                draw = d.hi;
                sources.retain(|s: &String| !s.starts_with("draw"));
                sources.push(format!("draw: {} for {} ({})", d.hi, f, d.source));
            }
        }
    }
    let anim = if a.steps.len() > 1 { ANIM_TICK_SLOT } else { 0 };
    if anim > 0 {
        sources.push(format!("anim_tick: {ANIM_TICK_SLOT} a slot (games/kit/README.md: 870-1,060 T for 4 slots)"));
    }
    let moves = followed_path(doc, a).is_some() || a.tracks.iter().any(|t| (t.kind == "x" || t.kind == "y") && t.keys.len() > 1);
    let actor = if moves { ACT_UPDATE_ACTOR } else { 0 };
    if moves {
        sources.push(format!("act_update: {ACT_UPDATE_ACTOR} an actor (games/kit/README.md: about 1,900 T for 3 actors in Swarm; act2_move's contract 376)"));
    }
    let actors = in_flight.max(1);
    let total = actors * (draw + anim + actor);
    SeqCost { draw, anim, actor, actors, total, frame_t: target.frame_t(), fps: a.fps, sources }
}

// ------------------------------------------------- consistency critique

/// A finding of [`critique`]: the frame it is about and what is wrong.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub frame: String,
    pub text: String,
}

/// The ink's box of an image relative to its hotspot: (x0, y0, x1, y1)
/// exclusive, and the ink pixel count.
pub fn ink_box(img: &crate::model::ImageItem) -> Option<((i32, i32, i32, i32), usize)> {
    let s = img.flattened();
    let (mut x0, mut y0, mut x1, mut y1, mut n) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN, 0);
    for y in 0..s.height {
        for x in 0..s.width {
            if s.opaque(x, y) {
                let (x, y) = (x as i32, y as i32);
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
                n += 1;
            }
        }
    }
    let (hx, hy) = (img.geom.hot_x as i32, img.geom.hot_y as i32);
    (n > 0).then_some(((x0 - hx, y0 - hy, x1 - hx, y1 - hy), n))
}

/// Silhouette and size changes between neighbouring frames of a sequence
/// (more than a third of the pixels, or the outline's box by more than 4
/// pixels), and hit boxes more than 2 pixels off the frame's pixels.
pub fn critique(doc: &Document, a: &AnimItem) -> Vec<Finding> {
    let mut out = Vec::new();
    let frames = a.spans().into_iter().map(|(_, n, _, _)| n).collect::<Vec<_>>();
    let mut seen = Vec::new();
    for f in &frames {
        if seen.contains(f) {
            continue;
        }
        seen.push(f.clone());
        let Some(img) = doc.image(f) else { continue };
        let Some(((x0, y0, x1, y1), _)) = ink_box(img) else {
            out.push(Finding { frame: f.clone(), text: format!("{f} is empty") });
            continue;
        };
        let g = img.geom;
        let (bx0, by0) = (g.box_x as i32, g.box_y as i32);
        let (bx1, by1) = (bx0 + g.box_w as i32, by0 + g.box_h as i32);
        let off = (bx0 - x0).abs().max((by0 - y0).abs()).max((bx1 - x1).abs()).max((by1 - y1).abs());
        if off > 2 {
            out.push(Finding { frame: f.clone(), text: format!("{f}: the hit box ({} x {} at {}, {}) is {off} px off its pixels ({} x {} at {}, {})", g.box_w, g.box_h, bx0, by0, x1 - x0, y1 - y0, x0, y0) });
        }
    }
    let n = frames.len();
    let wraps = a.loop_range().is_some();
    for i in 0..n {
        let j = i + 1;
        if j >= n && !wraps {
            break;
        }
        let (fa, fb) = (&frames[i], &frames[j % n]);
        if fa == fb {
            continue;
        }
        let (Some(ia), Some(ib)) = (doc.image(fa), doc.image(fb)) else { continue };
        let (Some((ba, na)), Some((bb, nb))) = (ink_box(ia), ink_box(ib)) else { continue };
        let ratio = na.max(nb) as f64 / na.min(nb).max(1) as f64;
        if ratio > 1.5 {
            out.push(Finding { frame: fb.clone(), text: format!("{fa} to {fb}: the size jumps ({na} to {nb} pixels)") });
        }
        let moved = (ba.0 - bb.0).abs().max((ba.1 - bb.1).abs()).max((ba.2 - bb.2).abs()).max((ba.3 - bb.3).abs());
        if moved > 4 {
            out.push(Finding { frame: fb.clone(), text: format!("{fa} to {fb}: the silhouette moves {moved} px against the hotspot") });
        }
    }
    out
}

// ------------------------------------------------------- in-betweens

/// Pixels moving from one key to the other: what both have stays; each
/// pixel only one key has moves toward the nearest pixel only the other
/// has (or, with none, the nearest it has), `u` of the way. Thin lines
/// move rather than fade (a distance-field blend loses them). Fixed
/// order: deterministic.
fn flow(a: &[(i32, i32)], b: &[(i32, i32)], u: f64) -> std::collections::BTreeSet<(i32, i32)> {
    use std::collections::BTreeSet;
    let (sa, sb): (BTreeSet<_>, BTreeSet<_>) = (a.iter().copied().collect(), b.iter().copied().collect());
    let mut out: BTreeSet<(i32, i32)> = sa.intersection(&sb).copied().collect();
    let only_a: Vec<_> = sa.difference(&sb).copied().collect();
    let only_b: Vec<_> = sb.difference(&sa).copied().collect();
    let nearest = |p: (i32, i32), pool: &[(i32, i32)], all: &BTreeSet<(i32, i32)>| -> Option<(i32, i32)> {
        let d = |q: &(i32, i32)| (q.0 - p.0).pow(2) + (q.1 - p.1).pow(2);
        pool.iter().min_by_key(|q| d(q)).or_else(|| all.iter().min_by_key(|q| d(q))).copied()
    };
    let at = |p: (i32, i32), q: (i32, i32)| ((p.0 as f64 + (q.0 - p.0) as f64 * u).round() as i32, (p.1 as f64 + (q.1 - p.1) as f64 * u).round() as i32);
    for &p in &only_a {
        if let Some(q) = nearest(p, &only_b, &sb) {
            out.insert(at(p, q));
        } else if u < 0.5 {
            out.insert(p);
        }
    }
    for &q in &only_b {
        if let Some(p) = nearest(q, &only_a, &sa) {
            out.insert(at(p, q));
        } else if u >= 0.5 {
            out.insert(q);
        }
    }
    out
}

/// In-betweens of two key frames (the AI's make_inbetweens on pictures):
/// the silhouette and the ink each moved pixel by pixel toward the other
/// key (`flow`), lined up by the hotspots; hotspot and hit box eased
/// between. The frames must be the same size. Deterministic.
pub fn inbetween_images(a: &crate::model::ImageItem, b: &crate::model::ImageItem, count: usize, prefix: &str) -> Result<Vec<crate::model::ImageItem>, String> {
    let (w, h) = (a.width(), a.height());
    if (w, h) != (b.width(), b.height()) {
        return Err(format!("{} is {w}x{h} and {} is {}x{}: in-betweens need frames of one size", a.name, b.name, b.width(), b.height()));
    }
    let (sa, sb) = (a.flattened(), b.flattened());
    // b lined up on a's hotspot.
    let (ox, oy) = (b.geom.hot_x as i32 - a.geom.hot_x as i32, b.geom.hot_y as i32 - a.geom.hot_y as i32);
    let get = |s: &zx_gfx::Sprite, x: i32, y: i32, ink: bool| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && s.opaque(x as usize, y as usize) && (!ink || s.pixel(x as usize, y as usize));
    let pts = |s: &zx_gfx::Sprite, dx: i32, dy: i32, ink: bool| -> Vec<(i32, i32)> {
        (0..h as i32).flat_map(|y| (0..w as i32).map(move |x| (x, y))).filter(|&(x, y)| get(s, x + dx, y + dy, ink)).collect()
    };
    let (oa, ob, ia, ib) = (pts(&sa, 0, 0, false), pts(&sb, ox, oy, false), pts(&sa, 0, 0, true), pts(&sb, ox, oy, true));
    let mut out = Vec::new();
    for k in 1..=count {
        let u = k as f64 / (count + 1) as f64;
        let mut s = zx_gfx::Sprite::new(w, h);
        s.mask = Some(vec![0; s.stride() * h]);
        let inside = |p: &(i32, i32)| p.0 >= 0 && p.1 >= 0 && (p.0 as usize) < w && (p.1 as usize) < h;
        for p in flow(&oa, &ob, u).iter().filter(|p| inside(p)) {
            s.set_opaque(p.0 as usize, p.1 as usize, true);
            s.set_pixel(p.0 as usize, p.1 as usize, false);
        }
        for p in flow(&ia, &ib, u).iter().filter(|p| inside(p)) {
            s.set_opaque(p.0 as usize, p.1 as usize, true);
            s.set_pixel(p.0 as usize, p.1 as usize, true);
        }
        let mut img = crate::model::ImageItem::from_sprite(&format!("{prefix}_{k}"), s, false);
        let lerp = |p: f64, q: f64| (p + (q - p) * u).round();
        let (ga, gb) = (a.geom, b.geom);
        img.geom = zx_gfx::anim::Geom {
            hot_x: ga.hot_x,
            hot_y: ga.hot_y,
            box_x: lerp(ga.box_x as f64, gb.box_x as f64) as i8,
            box_y: lerp(ga.box_y as f64, gb.box_y as f64) as i8,
            box_w: lerp(ga.box_w as f64, gb.box_w as f64) as u8,
            box_h: lerp(ga.box_h as f64, gb.box_h as f64) as u8,
        };
        img.shifts = a.shifts;
        out.push(img);
    }
    Ok(out)
}
