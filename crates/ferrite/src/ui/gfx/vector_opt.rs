//! U5.6: the optimiser for the Kit's vector unit (w3_). Each step is a
//! choice (the editor shows them as checkboxes); the result is a new
//! model source (saved like any edit, one undo step) and a before/after
//! report: vertices, faces, edges, bytes, the estimate, pen moves, and
//! the T-states per update measured on the emulated Spectrum
//! (vector_engine).
//!
//! * **Merge near vertices**: vertices within `tolerance` model units
//!   (after make_model's rounding) become one; faces, lines and marks
//!   follow; degenerate faces and edges go.
//! * **Drop duplicate and always-hidden edges**: repeated lines and
//!   marks, marks that repeat an edge of their own face, edges of one
//!   point; with "seen from above only" (ground objects: the camera never
//!   below the model's base, turns about y only) the faces that point
//!   straight down from the base can never be seen: they go (the hull is
//!   written out as faces), and so do their marks; the edges they shared
//!   are drawn with the face beside.
//! * **Order edges for fewer pen moves**: the object's edge list chained
//!   so each edge starts where the last ended (a post-pass on the built
//!   object: the text format has no edge order).
//! * **Check fixed-point precision** (report only): the rounding of the
//!   vertices, the faces the Z80's byte arithmetic culls differently
//!   from exact arithmetic, and the distance from which joined vertices
//!   fall on one pixel (vertices collapse) and from which the object is
//!   a dot.
//! * **Make a lower level of detail**: details (lines, marks) dropped,
//!   then the vertices that change the hull least removed until about
//!   half the edges remain: a new `hull = true` model to save beside it.

use zx_gfx::model::{self, ModelSource, Object};
use zx_gfx::wire::NEAR;

use super::vector_model::{self as vm, Orbit};

/// The optimiser's choices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Steps {
    pub merge: bool,
    pub tolerance: f64,
    pub dedupe: bool,
    pub from_above: bool,
    pub order: bool,
    pub precision: bool,
    pub lod: bool,
}

impl Default for Steps {
    fn default() -> Steps {
        Steps { merge: true, tolerance: 1.5, dedupe: true, from_above: false, order: false, precision: true, lod: true }
    }
}

/// Figures of a model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Figures {
    pub verts: usize,
    pub faces: usize,
    pub edges: usize,
    pub bytes: usize,
    pub estimate: u32,
    pub pen_moves: usize,
}

pub fn figures(obj: &Object, estimate: u32) -> Figures {
    Figures { verts: obj.verts.len(), faces: obj.faces.len(), edges: obj.edges.len(), bytes: obj.to_bytes().len(), estimate, pen_moves: pen_moves(&obj.edges) }
}

/// What a run of the optimiser did.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub before: Figures,
    pub after: Figures,
    /// One line per step that did something (or found something).
    pub notes: Vec<String>,
    /// Precision warnings.
    pub warnings: Vec<String>,
    /// The optimised source (to apply) and object (edge order included).
    pub src: ModelSource,
    pub obj: Object,
    /// The lower level of detail, and from what distance to use it.
    pub lod: Option<(ModelSource, Object, Option<u32>)>,
    /// From what distance (world units) joined vertices collapse.
    pub collapse_at: Option<u32>,
}

/// Times the pen lifts: edges that do not start where the last ended.
pub fn pen_moves(edges: &[[u8; 4]]) -> usize {
    let mut n = 0;
    let mut at: Option<u8> = None;
    for e in edges {
        if at != Some(e[0]) {
            n += 1;
        }
        at = Some(e[1]);
    }
    n
}

/// The edges chained greedily: each next edge starts at the last one's
/// end when one does (ends swapped as needed), else at a vertex with the
/// fewest edges left.
pub fn order_edges(edges: &[[u8; 4]]) -> Vec<[u8; 4]> {
    let mut left: Vec<[u8; 4]> = edges.to_vec();
    let mut out = Vec::with_capacity(left.len());
    let degree = |l: &[[u8; 4]], v: u8| l.iter().filter(|e| e[0] == v || e[1] == v).count();
    while !left.is_empty() {
        let at = out.last().map(|e: &[u8; 4]| e[1]);
        let next = at.and_then(|v| left.iter().position(|e| e[0] == v || e[1] == v));
        let i = match next {
            Some(i) => i,
            None => {
                // Start at an odd-degree end if there is one (a path's end).
                (0..left.len()).min_by_key(|&i| (degree(&left, left[i][0]) % 2 == 0, degree(&left, left[i][0]), i)).unwrap()
            }
        };
        let mut e = left.remove(i);
        if let Some(v) = at
            && e[1] == v
            && e[0] != v
        {
            e.swap(0, 1);
        } else if at.is_none() || at != Some(e[0]) {
            // A fresh start: begin at the end with fewer edges left.
            if degree(&left, e[1]) % 2 == 1 && degree(&left, e[0]) % 2 == 0 {
                e.swap(0, 1);
            }
        }
        out.push(e);
    }
    out
}

/// Merge vertices within `tol` model units (Chebyshev, after rounding).
pub fn merge_near(src: &ModelSource, tol: f64) -> (ModelSource, usize) {
    let q = vm::quantised(src);
    let n = q.len();
    let mut to: Vec<usize> = (0..n).collect();
    for i in 0..n {
        if to[i] != i {
            continue;
        }
        for j in i + 1..n {
            if to[j] == j && (0..3).all(|k| ((q[i][k] - q[j][k]).abs() as f64) <= tol) {
                to[j] = i;
            }
        }
    }
    let merged = (0..n).filter(|&j| to[j] != j).count();
    if merged == 0 {
        return (src.clone(), 0);
    }
    // New numbering of the kept vertices.
    let mut new_index = vec![0usize; n];
    let mut m = src.clone();
    m.vertices.clear();
    for i in 0..n {
        if to[i] == i {
            new_index[i] = m.vertices.len();
            m.vertices.push(src.vertices[i]);
        }
    }
    let map = |v: usize| new_index[to[v]];
    m.faces = src
        .faces
        .iter()
        .map(|f| {
            let mut l: Vec<usize> = Vec::new();
            for &v in f {
                let v = map(v);
                if l.last() != Some(&v) && !l.contains(&v) {
                    l.push(v);
                }
            }
            l
        })
        .filter(|f| f.len() >= 3)
        .collect();
    let edge_map = |ls: &[[usize; 2]]| -> Vec<[usize; 2]> { ls.iter().map(|l| [map(l[0]), map(l[1])]).filter(|l| l[0] != l[1]).collect() };
    m.lines = edge_map(&src.lines);
    m.marks = edge_map(&src.marks);
    (m, merged)
}

/// Drop repeated lines and marks, marks repeating an edge of their own
/// face, and (with `from_above`) the faces pointing straight down from
/// the base with their marks. Returns the notes.
pub fn dedupe(src: &ModelSource, from_above: bool) -> Result<(ModelSource, Vec<String>), String> {
    let mut m = src.clone();
    let mut notes = Vec::new();
    let mut seen: Vec<[usize; 2]> = Vec::new();
    let n0 = m.lines.len();
    m.lines.retain(|l| {
        let dup = l[0] == l[1] || seen.iter().any(|s| vm::same_edge(*s, *l));
        seen.push(*l);
        !dup
    });
    if m.lines.len() < n0 {
        notes.push(format!("{} repeated line{} dropped", n0 - m.lines.len(), if n0 - m.lines.len() == 1 { "" } else { "s" }));
    }
    let built = vm::build(&m)?;
    let loop_edges: Vec<[usize; 2]> = built.loops.iter().flat_map(|f| (0..f.len()).map(move |k| [f[k], f[(k + 1) % f.len()]])).collect();
    let mut seen: Vec<[usize; 2]> = Vec::new();
    let n0 = m.marks.len();
    m.marks.retain(|l| {
        let dup = l[0] == l[1] || seen.iter().any(|s| vm::same_edge(*s, *l)) || loop_edges.iter().any(|e| vm::same_edge(*e, *l)) || m.lines.iter().any(|e| vm::same_edge(*e, *l));
        seen.push(*l);
        !dup
    });
    if m.marks.len() < n0 {
        notes.push(format!("{} mark{} repeating an edge dropped", n0 - m.marks.len(), if n0 - m.marks.len() == 1 { "" } else { "s" }));
    }
    for (i, l) in m.lines.iter().enumerate() {
        if loop_edges.iter().any(|e| vm::same_edge(*e, *l)) {
            notes.push(format!("line {i} (v{}-v{}) is also a face edge: kept, it shows through when both faces are hidden", l[0], l[1]));
        }
    }
    if from_above {
        let built = vm::build(&m)?;
        let q = vm::quantised(&m);
        let base = q.iter().map(|v| v[1]).min().unwrap_or(0);
        let down: Vec<usize> = built
            .obj
            .faces
            .iter()
            .enumerate()
            .filter(|(fi, f)| f.n[0] == 0 && f.n[2] == 0 && f.n[1] < 0 && built.loops[*fi].iter().all(|&v| q[v][1] <= base))
            .map(|(fi, _)| fi)
            .collect();
        if !down.is_empty() && down.len() < built.obj.faces.len() {
            let mut ex = if m.hull { vm::to_explicit(&m)? } else { m.clone() };
            // Marks on the dropped faces (both ends on the base) go too.
            let nm = ex.marks.len();
            ex.marks.retain(|l| !(q[l[0]][1] <= base && q[l[1]][1] <= base));
            for &fi in down.iter().rev() {
                ex.faces.remove(fi);
            }
            notes.push(format!(
                "seen from above only: {} face{} under the base never seen, dropped{}",
                down.len(),
                if down.len() == 1 { "" } else { "s" },
                if nm > ex.marks.len() { format!(" with {} mark{}", nm - ex.marks.len(), if nm - ex.marks.len() == 1 { "" } else { "s" }) } else { String::new() }
            ));
            m = ex;
        }
    }
    Ok((m, notes))
}

/// Joined vertices on one pixel: the nearest distance (world units, of
/// the doubling series from the fit) at which some drawn edge of the
/// object, in one of eight views, is shorter than a pixel.
pub fn collapse_distance(obj: &Object) -> Option<u32> {
    let far = 64 * obj.world_radius().max(1);
    let mut d = Orbit::fit(obj) as u32;
    while d <= far.min(16000) {
        for k in 0..8u8 {
            let o = Orbit { yaw: k * 32, pitch: 24, roll: 0, dist: d as i16 };
            let vis = o.visible(obj);
            for e in &obj.edges {
                let seen = |f: u8| f != 0xFF && vis[f as usize];
                if !(e[2] == 0xFF || seen(e[2]) || seen(e[3])) {
                    continue;
                }
                let p = |v: u8| o.screen(obj, obj.verts[v as usize].map(|c| c as f32));
                if let (Some(a), Some(b)) = (p(e[0]), p(e[1]))
                    && a.0.round() == b.0.round()
                    && a.1.round() == b.1.round()
                {
                    return Some(d);
                }
            }
        }
        d = d * 3 / 2;
    }
    None
}

/// Faces culled differently by the Z80's byte arithmetic than by exact
/// arithmetic, over 512 views at the fit distance: (face, views).
pub fn cull_errors(obj: &Object) -> Vec<(usize, usize)> {
    let mut bad = vec![0usize; obj.faces.len()];
    let dist = Orbit::fit(obj);
    for yaw in (0..=255u8).step_by(8) {
        for pitch in (0..=255u8).step_by(16) {
            let o = Orbit { yaw, pitch, roll: 0, dist };
            for (f, (a, b)) in o.visible(obj).iter().zip(o.visible_exact(obj)).enumerate() {
                if *a != b {
                    bad[f] += 1;
                }
            }
        }
    }
    bad.into_iter().enumerate().filter(|(_, n)| *n > 0).collect()
}

/// The lower level of detail: details dropped, then the vertices that
/// change the hull least removed until about half the edges remain.
pub fn lod(src: &ModelSource) -> Result<(ModelSource, Object), String> {
    let full = vm::build(src)?;
    let target = (full.obj.edges.len() / 2).max(6);
    let q = vm::quantised(src);
    // The vertices the faces use (details' own vertices go).
    let mut keep: Vec<usize> = (0..q.len()).filter(|&v| full.loops.iter().any(|f| f.contains(&v))).collect();
    if keep.len() < 4 {
        keep = (0..q.len()).collect();
    }
    let make = |keep: &[usize]| -> Option<(ModelSource, Object)> {
        let m = ModelSource { name: format!("{}_lod", src.name), vertices: keep.iter().map(|&v| q[v].map(|c| c as f64)).collect(), shift: src.shift, hull: true, all_edges: src.all_edges, ..Default::default() };
        model::make_model(&m).ok().map(|(o, _)| (m, o))
    };
    let volume = |o: &Object| -> f64 {
        // Twice the hull's volume, from the faces' planes (d / |n|) and
        // their areas: the sum of d * area / 3 over faces equals it.
        let loops = model::hull(&o.verts);
        loops
            .iter()
            .zip(&o.faces)
            .map(|(l, f)| {
                let p: Vec<[f64; 3]> = l.iter().map(|&v| o.verts[v].map(|c| c as f64)).collect();
                let mut a = [0.0; 3];
                for i in 0..p.len() {
                    let (u, w) = (p[i], p[(i + 1) % p.len()]);
                    a[0] += u[1] * w[2] - u[2] * w[1];
                    a[1] += u[2] * w[0] - u[0] * w[2];
                    a[2] += u[0] * w[1] - u[1] * w[0];
                }
                let area = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt() / 2.0;
                let n = f.n.map(|c| c as f64);
                let nl = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1.0);
                f.d as f64 / nl * area / 3.0
            })
            .sum()
    };
    let (mut best, mut obj) = make(&keep).ok_or("the model's vertices make no hull")?;
    while obj.edges.len() > target && keep.len() > 4 {
        let mut cand: Option<(f64, usize, ModelSource, Object)> = None;
        for i in 0..keep.len() {
            let mut k = keep.clone();
            k.remove(i);
            if let Some((m, o)) = make(&k) {
                let v = volume(&o);
                if cand.as_ref().is_none_or(|c| v > c.0) {
                    cand = Some((v, i, m, o));
                }
            }
        }
        let Some((_, i, m, o)) = cand else { break };
        keep.remove(i);
        best = m;
        obj = o;
    }
    Ok((best, obj))
}

/// Run the chosen steps on a model.
pub fn optimise(src: &ModelSource, steps: &Steps) -> Result<Report, String> {
    let b0 = vm::build(src)?;
    let mut rep = Report { before: figures(&b0.obj, b0.report.cost_estimate), ..Default::default() };
    let mut m = src.clone();
    if steps.merge {
        let (m2, n) = merge_near(&m, steps.tolerance);
        if n > 0 {
            vm::build(&m2).map_err(|e| format!("merging near vertices: {e}"))?;
            rep.notes.push(format!("{n} vertex{} within {} units merged", if n == 1 { "" } else { "es" }, vm::num(steps.tolerance)));
            m = m2;
        } else {
            rep.notes.push(format!("no vertices within {} units of each other", vm::num(steps.tolerance)));
        }
    }
    if steps.dedupe {
        let (m2, notes) = dedupe(&m, steps.from_above)?;
        if notes.is_empty() {
            rep.notes.push("no duplicate or always-hidden edges".into());
        }
        rep.notes.extend(notes);
        m = m2;
    }
    let b = vm::build(&m)?;
    let mut obj = b.obj.clone();
    if steps.order {
        let before = pen_moves(&obj.edges);
        obj.edges = order_edges(&obj.edges);
        rep.notes.push(format!("edges ordered: {before} pen moves to {} (w3_ draws each edge on its own, its vertices once: the order changes no pixel)", pen_moves(&obj.edges)));
    }
    if steps.precision {
        let q = vm::quantised(&m);
        let s = vm::source_scale(&m);
        let worst = m.vertices.iter().zip(&q).flat_map(|(v, q)| (0..3).map(move |k| (v[k] * s - q[k] as f64).abs())).fold(0.0f64, f64::max);
        if worst > 0.01 {
            rep.warnings.push(format!("vertices rounded to whole model units: up to {worst:.2} units off (x 2^{} = {:.1} world units)", obj.shift, worst * (1u32 << obj.shift) as f64));
        }
        let errs = cull_errors(&obj);
        if !errs.is_empty() {
            let most = errs.iter().map(|e| e.1).max().unwrap_or(0);
            rep.warnings.push(format!(
                "face{} {}: the Z80's byte arithmetic culls {} differently from exact arithmetic in up to {most} of 512 views (edge-on, where an edge flickers for a frame)",
                if errs.len() == 1 { "" } else { "s" },
                errs.iter().map(|e| e.0.to_string()).collect::<Vec<_>>().join(", "),
                if errs.len() == 1 { "it" } else { "them" }
            ));
        }
        rep.collapse_at = collapse_distance(&obj);
        if let Some(d) = rep.collapse_at {
            rep.warnings.push(format!("vertices collapse at distance: from {} world units joined vertices fall on one pixel; use a lower level of detail from there", fmt_n(d)));
        }
        let dot = 64 * obj.world_radius();
        rep.notes.push(format!("drawn as one dot beyond {} world units (64 x radius {}), behind the near plane under {NEAR}", fmt_n(dot), obj.world_radius()));
    }
    if steps.lod {
        match lod(&m) {
            Ok((l, o)) if o.edges.len() < obj.edges.len() => {
                rep.notes.push(format!("lower level of detail: {} vertices, {} faces, {} edges, {} bytes", o.verts.len(), o.faces.len(), o.edges.len(), o.to_bytes().len()));
                rep.lod = Some((l, o, rep.collapse_at));
            }
            Ok(_) => rep.notes.push("no smaller level of detail (already minimal)".into()),
            Err(e) => rep.notes.push(format!("no level of detail: {e}")),
        }
    }
    rep.after = figures(&obj, b.report.cost_estimate);
    rep.src = m;
    rep.obj = obj;
    Ok(rep)
}

pub fn fmt_n(v: u32) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use zx_gfx::model::parse_model;
    use zx_gfx::wire::{self, Inst, Wire};

    fn frame(obj: &Object, o: &Orbit) -> Vec<u8> {
        let mut w = Wire::new(vm::VIEW);
        w.camera(&Inst::at([0, 0, 0]));
        wire::render(&mut w, &[(obj, o.inst())]).0
    }

    /// A cube with a repeated corner, a repeated line, a mark on its top
    /// twice and a mark along a top edge.
    const MESSY: &str = "name = \"messy\"\nshift = 2\nvertices = [[-30,-30,-30],[30,-30,-30],[30,30,-30],[-30,30,-30],[-30,-30,30],[30,-30,30],[30,30,30],[-30,30,30],[30,30,30],[-10,30,0],[10,30,0]]\n\
        faces = [[0,1,2,3],[4,5,8,7],[3,2,6,7],[0,1,5,4],[0,3,7,4],[1,2,6,5]]\nmarks = [[9,10],[10,9],[2,3]]\nlines = [[0,6],[6,0]]";

    #[test]
    fn the_same_picture_with_fewer_edges() {
        let src = parse_model(MESSY).unwrap();
        let b = vm::build(&src).unwrap();
        let rep = optimise(&src, &Steps { tolerance: 0.0, order: true, ..Steps::default() }).unwrap();
        assert!(rep.after.edges < rep.before.edges, "{:?} -> {:?}", rep.before, rep.after);
        assert_eq!(rep.after.verts, rep.before.verts - 1);
        assert!(rep.after.pen_moves <= rep.before.pen_moves);
        for yaw in (0..=255u8).step_by(16) {
            for pitch in [0u8, 30, 90, 200] {
                let o = Orbit { yaw, pitch, roll: 0, dist: 900 };
                assert_eq!(frame(&b.obj, &o), frame(&rep.obj, &o), "yaw {yaw} pitch {pitch}");
            }
        }
        // Ordering: the same edges, chained.
        let mut a: Vec<_> = rep.obj.edges.iter().map(|e| (e[0].min(e[1]), e[0].max(e[1]), e[2], e[3])).collect();
        let mut c: Vec<_> = vm::build(&rep.src).unwrap().obj.edges.iter().map(|e| (e[0].min(e[1]), e[0].max(e[1]), e[2], e[3])).collect();
        a.sort();
        c.sort();
        assert_eq!(a, c);
    }

    #[test]
    fn faces_under_a_ground_object_go_when_seen_from_above() {
        let p = ferrite_games::games_dir().join("saltglass/models/crawler.toml");
        let src = parse_model(&std::fs::read_to_string(p).unwrap()).unwrap();
        let b = vm::build(&src).unwrap();
        let rep = optimise(&src, &Steps { from_above: true, lod: false, ..Steps::default() }).unwrap();
        assert_eq!(rep.after.faces, rep.before.faces - 1, "{:?}", rep.notes);
        assert!(!rep.src.hull);
        // Seen from above (the camera above the base, turning about y):
        // the same picture.
        let mut compared = 0;
        for yaw in (0..=255u8).step_by(8) {
            for pitch in [2u8, 4, 16, 40, 252] {
                // Pitch up (the nose rises): the camera looks down on it.
                let o = Orbit { yaw, pitch, roll: 0, dist: 700 };
                let mut w = Wire::new(vm::VIEW);
                w.camera(&Inst::at([0, 0, 0]));
                let inst = o.inst();
                // Only views from above the base count.
                let up = inst.axes[1];
                let cam_y = -(0..3).map(|k| up[k] as f64 * inst.pos[k] as f64).sum::<f64>() / 16384.0;
                if cam_y < 0.0 {
                    continue;
                }
                compared += 1;
                assert_eq!(frame(&b.obj, &o), frame(&rep.obj, &o), "yaw {yaw} pitch {pitch}");
            }
        }
        assert!(compared >= 60, "{compared} views from above");
    }

    #[test]
    fn precision_and_lod() {
        let p = ferrite_games::games_dir().join("vector/models/heron.toml");
        let src = parse_model(&std::fs::read_to_string(p).unwrap()).unwrap();
        let rep = optimise(&src, &Steps::default()).unwrap();
        let (l, o, _) = rep.lod.clone().unwrap();
        assert!(l.hull);
        assert!(o.edges.len() <= rep.after.edges / 2 + 2, "{} of {}", o.edges.len(), rep.after.edges);
        assert!(rep.collapse_at.is_some(), "heron's marks collapse at a distance");
        // A scaled model reports its rounding.
        let mut s2 = parse_model("vertices = [[0,0,1.33],[1.11,0,-1],[-1,0,-1],[0,1,-1]]\nhull = true\nscale = 30").unwrap();
        s2.name = "t".into();
        let r2 = optimise(&s2, &Steps::default()).unwrap();
        assert!(r2.warnings.iter().any(|w| w.contains("rounded")), "{:?}", r2.warnings);
    }

    fn above_views(dist: i16, turns: usize) -> Vec<Orbit> {
        let v = super::super::vector_engine::views_from_above(&Orbit { yaw: 0, pitch: 0, roll: 0, dist }, turns);
        assert!(v.iter().all(|o| super::super::vector_engine::cam_y(o) > 0.0));
        v
    }

    /// The optimiser on Saltglass's and Vector's models (read only):
    /// w3_draw measured on the emulated 48K before and after, and the
    /// lower level of detail. Saltglass's objects stand on the ground
    /// (seen from above); Vector's fly (no view constraint).
    #[test]
    fn game_models_report() {
        use super::super::vector_engine as engine;
        let g = ferrite_games::games_dir();
        let kit = engine::kit_dir(None);
        let mut out = String::from("model | before T | after T | saved | bytes | ordered T (pen moves) | LOD T | LOD bytes | edges (after, LOD) | collapse from\n");
        for (game, ground) in [("saltglass", true), ("vector", false)] {
            let mut files: Vec<_> = std::fs::read_dir(g.join(game).join("models")).unwrap().flatten().map(|e| e.path()).collect();
            files.sort();
            for f in files {
                let text = std::fs::read_to_string(&f).unwrap();
                let src = parse_model(&text).unwrap();
                let rep = optimise(&src, &Steps { from_above: ground, ..Steps::default() }).unwrap();
                let b = vm::build(&src).unwrap();
                let view = Orbit { yaw: 0, pitch: 20, roll: 0, dist: Orbit::fit(&b.obj) };
                let v = if ground { above_views(Orbit::fit(&b.obj), 16) } else { engine::views(&view, 16) };
                if ground {
                    // Seen from above, the optimised object draws the same frames.
                    for o in &v {
                        assert_eq!(frame(&b.obj, o), frame(&rep.obj, o), "{}: {o:?}", f.display());
                    }
                }
                let r0 = engine::run(&b.obj, &v, &kit).unwrap();
                let r1 = engine::run(&rep.obj, &v, &kit).unwrap();
                assert!(r0.equal() && r1.equal());
                assert!(r1.avg_draw() <= r0.avg_draw() + 50, "{}: {} -> {}", f.display(), r0.avg_draw(), r1.avg_draw());
                let mut ordered = rep.obj.clone();
                ordered.edges = order_edges(&ordered.edges);
                let ro = engine::run(&ordered, &v, &kit).unwrap();
                assert!(ro.equal() && ro.screen == r1.screen, "{}: the order changed the picture", f.display());
                let lod = rep.lod.as_ref().map(|(_, o, _)| (engine::run(o, &v, &kit).unwrap(), o.to_bytes().len(), o.edges.len()));
                let saved = r0.avg_draw() as i64 - r1.avg_draw() as i64;
                out += &format!(
                    "{game}/{} | {} | {} | {} ({:.1} %) | {} -> {} | {} ({} -> {}) | {} | {} | {}, {} | {}\n",
                    src.name,
                    r0.avg_draw(),
                    r1.avg_draw(),
                    saved,
                    100.0 * saved as f64 / r0.avg_draw() as f64,
                    rep.before.bytes,
                    rep.after.bytes,
                    ro.avg_draw(),
                    pen_moves(&rep.obj.edges),
                    pen_moves(&ordered.edges),
                    lod.as_ref().map_or("-".into(), |l| l.0.avg_draw().to_string()),
                    lod.as_ref().map_or("-".into(), |l| l.1.to_string()),
                    rep.after.edges,
                    lod.as_ref().map_or("-".into(), |l| l.2.to_string()),
                    rep.collapse_at.map_or("-".into(), |d| d.to_string()),
                );
            }
        }
        eprintln!("{out}");
        // Read only: the games' files are as they were.
        let after = std::fs::read_to_string(g.join("saltglass/models/crawler.toml")).unwrap();
        assert!(after.contains("hull = true"));
    }

    #[test]
    fn pen_moves_and_order() {
        let e = vec![[0, 1, 0, 0], [2, 3, 0, 0], [1, 2, 0, 0], [3, 0, 0, 0]];
        assert_eq!(pen_moves(&e), 4);
        let o = order_edges(&e);
        assert_eq!(pen_moves(&o), 1, "{o:?}");
    }
}
