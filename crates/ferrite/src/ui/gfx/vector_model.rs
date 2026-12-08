//! U5.6: the vector studio's 3D wireframe models, without UI. A model is
//! the Game Kit's text format (`models/*.toml`, `zx_gfx::model`), opened
//! in the graphics studio as one `vector NAME model` item whose `~` lines
//! are the file's lines, kept verbatim: saving an unchanged model writes
//! the file byte for byte, and an edit rewrites only the statements it
//! changed (moving a vertex changes the one `[x, y, z]` in place, so the
//! diff is one line).
//!
//! * [`read_file`] / [`write_file`]: a model file as a document and back
//!   (the session's open, save and reload call them first).
//! * [`Model`]: the parsed source and its build (`make_model`): the Kit's
//!   object, the face loops (the hull's when `hull = true`), the report.
//! * Edits ([`move_vertex`], [`add_vertex`], [`delete_vertex`],
//!   [`connect`], [`delete_edge`], [`add_face`], [`delete_face`],
//!   [`to_explicit`]) on the source; [`write`] puts them into the text.
//! * [`Orbit`]: the editor's view, the same projection as `w3_`
//!   (`zx_gfx::wire`): the camera at the origin, the model `dist` world
//!   units ahead turned by `wire::matrix(yaw, pitch, roll)`, x * 128 / z
//!   from the view's centre (128, 96). [`Orbit::visible`] is the Z80's
//!   own face test, fixed point and all.

use std::path::Path;

use zx_assets::model::{Document, Item, Kind, StubItem};
use zx_gfx::model::{self, make_model, parse_model, Face, ModelReport, ModelSource, Object};
use zx_gfx::wire::{self, Inst, Wire};

/// The `vector` item's argument for a 3D model, and for a 2D picture.
pub const MODEL: &str = "model";
pub const PICTURE: &str = "picture";

/// A path the vector studio opens as a model: `.toml` with `vertices`
/// (Kit model files; manifests have none).
pub fn is_model_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("toml")) && std::fs::read_to_string(path).is_ok_and(|t| is_model_text(&t))
}

fn is_model_text(t: &str) -> bool {
    t.lines().any(|l| l.trim_start().starts_with("vertices"))
}

/// A model file's text as a document (one `vector NAME model` item, its
/// lines verbatim); None when the path is not a model file (the asset
/// format's own parser reads it).
pub fn read_file(path: &Path, text: &str) -> Option<Result<Document, String>> {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("toml")) {
        return None;
    }
    if !is_model_text(text) {
        return Some(Err("not a model file (no vertices)".into()));
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("model");
    let name: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    let mut doc = Document::default();
    doc.items.push(Item::Stub(StubItem { kind: Kind::Vector, name, args: MODEL.into(), lines: text.split('\n').map(str::to_string).collect() }));
    if let Err(e) = Model::from_lines(&lines_of(&doc).unwrap_or_default()) {
        return Some(Err(e));
    }
    Some(Ok(doc))
}

/// The text to write for a model file's document (None: not a model
/// file; the asset format writes it).
pub fn write_file(path: &Path, doc: &Document) -> Option<String> {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("toml")) {
        return None;
    }
    lines_of(doc).map(|l| l.join("\n"))
}

/// The first model item's lines.
fn lines_of(doc: &Document) -> Option<Vec<String>> {
    doc.items.iter().find_map(|i| match i {
        Item::Stub(s) if s.kind == Kind::Vector && s.args.split_whitespace().next() == Some(MODEL) => Some(s.lines.clone()),
        _ => None,
    })
}

/// A model: its text, the source parsed from it, and its build.
#[derive(Clone, Debug)]
pub struct Model {
    pub lines: Vec<String>,
    pub src: ModelSource,
    pub built: Result<Built, String>,
}

/// make_model's object, the faces as loops (in the object's order), the
/// report.
#[derive(Clone, Debug)]
pub struct Built {
    pub obj: Object,
    pub loops: Vec<Vec<usize>>,
    pub report: ModelReport,
}

impl Model {
    pub fn from_lines(lines: &[String]) -> Result<Model, String> {
        let src = parse_model(&lines.join("\n"))?;
        Ok(Model { lines: lines.to_vec(), built: build(&src), src })
    }

    /// The model with `src` as its new source: the text rewritten where it
    /// changed.
    pub fn with_src(&self, src: ModelSource) -> Model {
        let lines = write(&self.lines, &self.src, &src);
        Model { lines, built: build(&src), src }
    }

    /// The item for the document.
    pub fn to_stub(&self, name: &str) -> StubItem {
        StubItem { kind: Kind::Vector, name: name.into(), args: MODEL.into(), lines: self.lines.clone() }
    }
}

/// make_model and the face loops.
pub fn build(src: &ModelSource) -> Result<Built, String> {
    let (obj, report) = make_model(src)?;
    let loops = if src.hull { model::hull(&obj.verts) } else { src.faces.clone() };
    Ok(Built { obj, loops, report })
}

/// The model's vertices as make_model quantises them (model units).
pub fn quantised(src: &ModelSource) -> Vec<[i32; 3]> {
    let maxc = src.vertices.iter().flat_map(|v| v.iter()).fold(0f64, |m, c| m.max(c.abs()));
    let scale = match (src.scale, src.fit) {
        (Some(s), _) => s,
        (None, Some(f)) if maxc > 0.0 => f / maxc,
        _ => 1.0,
    };
    src.vertices.iter().map(|v| v.map(|c| (c * scale).round() as i32)).collect()
}

/// Model units per source unit (`scale`, or `fit`'s).
pub fn source_scale(src: &ModelSource) -> f64 {
    let maxc = src.vertices.iter().flat_map(|v| v.iter()).fold(0f64, |m, c| m.max(c.abs()));
    match (src.scale, src.fit) {
        (Some(s), _) => s,
        (None, Some(f)) if maxc > 0.0 => f / maxc,
        _ => 1.0,
    }
}

// ---------------------------------------------------------------------
// The text: statements and where their lists' entries are.

/// A statement of the file: its key, its lines (first..=last) and each
/// inner `[...]` of its value as (line, start, end) byte columns.
#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub key: String,
    pub first: usize,
    pub last: usize,
    pub toks: Vec<(usize, usize, usize)>,
}

/// The statements of a model file (comments skipped, values may span
/// lines while brackets are open).
pub fn statements(lines: &[String]) -> Vec<Stmt> {
    let mut out = Vec::new();
    let mut cur: Option<Stmt> = None;
    let mut depth = 0i32;
    let mut open_at: Option<(usize, usize)> = None;
    for (n, line) in lines.iter().enumerate() {
        let mut in_str = false;
        let code_end = line.char_indices().find(|&(_, c)| {
            if c == '"' {
                in_str = !in_str;
            }
            c == '#' && !in_str
        });
        let code = &line[..code_end.map_or(line.len(), |(i, _)| i)];
        if cur.is_none() {
            if code.trim().is_empty() {
                continue;
            }
            let key = code.split('=').next().unwrap_or("").trim().to_string();
            cur = Some(Stmt { key, first: n, last: n, toks: Vec::new() });
            depth = 0;
        }
        let st = cur.as_mut().unwrap();
        st.last = n;
        for (i, c) in code.char_indices() {
            match c {
                '[' => {
                    depth += 1;
                    if depth == 2 {
                        open_at = Some((n, i));
                    }
                }
                ']' => {
                    if depth == 2
                        && let Some((l, s)) = open_at.take()
                        && l == n
                    {
                        st.toks.push((n, s, i + 1));
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        if depth <= 0 {
            out.push(cur.take().unwrap());
        }
    }
    if let Some(st) = cur {
        out.push(st);
    }
    out
}

/// A number as the files write them: integers without a point.
pub fn num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e9 {
        format!("{}", v as i64)
    } else {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn tok(v: &[f64]) -> String {
    format!("[{}]", v.iter().map(|x| num(*x)).collect::<Vec<_>>().join(", "))
}

/// Each key's value as its entries' text (lists) or one text.
fn values(m: &ModelSource) -> Vec<(&'static str, Option<Vec<String>>, bool)> {
    let list = |v: Vec<String>| Some(v);
    vec![
        ("name", (!m.name.is_empty()).then(|| vec![format!("\"{}\"", m.name)]), false),
        ("shift", m.shift.map(|s| vec![s.to_string()]), false),
        ("scale", m.scale.map(|s| vec![num(s)]), false),
        ("fit", m.fit.map(|s| vec![num(s)]), false),
        ("all_edges", m.all_edges.then(|| vec!["true".into()]), false),
        ("hull", m.hull.then(|| vec!["true".into()]), false),
        ("vertices", list(m.vertices.iter().map(|v| tok(v)).collect()), true),
        ("faces", (!m.faces.is_empty() && !m.hull).then(|| m.faces.iter().map(|f| tok(&f.iter().map(|x| *x as f64).collect::<Vec<_>>())).collect()), true),
        ("lines", (!m.lines.is_empty()).then(|| m.lines.iter().map(|l| tok(&[l[0] as f64, l[1] as f64])).collect()), true),
        ("marks", (!m.marks.is_empty()).then(|| m.marks.iter().map(|l| tok(&[l[0] as f64, l[1] as f64])).collect()), true),
    ]
}

/// A statement's lines: short lists on one line, longer ones packed in
/// rows of at most 72 characters.
fn format_stmt(key: &str, v: &[String], is_list: bool) -> Vec<String> {
    if !is_list {
        return vec![format!("{key} = {}", v[0])];
    }
    let one = format!("{key} = [{}]", v.join(", "));
    if one.len() <= 72 {
        return vec![one];
    }
    let mut out = vec![format!("{key} = [")];
    let mut row = String::from(" ");
    for t in v {
        if row.len() + t.len() + 2 > 72 && row.len() > 1 {
            out.push(row);
            row = String::from(" ");
        }
        row.push(' ');
        row.push_str(t);
        row.push(',');
    }
    if row.len() > 1 {
        out.push(row);
    }
    out.push("]".into());
    out
}

/// The text with `new` in place of `old`: unchanged statements stay as
/// they are; a list of the same length has only its changed entries
/// replaced, in place; other changes rewrite that statement; new keys go
/// at the end; keys now absent are removed.
pub fn write(lines: &[String], old: &ModelSource, new: &ModelSource) -> Vec<String> {
    let stmts = statements(lines);
    let (ov, nv) = (values(old), values(new));
    let mut out: Vec<String> = lines.to_vec();
    // Edits by statement, from the last line up so the numbers hold.
    let mut edits: Vec<(usize, usize, Vec<String>)> = Vec::new();
    let mut appends: Vec<String> = Vec::new();
    let mut inplace: Vec<(usize, usize, usize, String)> = Vec::new();
    for ((key, o, is_list), (_, n, _)) in ov.iter().zip(nv.iter()) {
        if o == n {
            continue;
        }
        let st = stmts.iter().find(|s| s.key == *key);
        match (st, n) {
            (Some(st), Some(n)) => {
                let o = o.clone().unwrap_or_default();
                if *is_list && o.len() == n.len() && st.toks.len() == n.len() {
                    for (k, (a, b)) in o.iter().zip(n).enumerate() {
                        if a != b {
                            let (l, s, e) = st.toks[k];
                            inplace.push((l, s, e, b.clone()));
                        }
                    }
                } else {
                    edits.push((st.first, st.last, format_stmt(key, n, *is_list)));
                }
            }
            (Some(st), None) => edits.push((st.first, st.last, Vec::new())),
            (None, Some(n)) => appends.extend(format_stmt(key, n, *is_list)),
            (None, None) => {}
        }
    }
    inplace.sort_by_key(|x| std::cmp::Reverse((x.0, x.1)));
    for (l, s, e, t) in inplace {
        out[l].replace_range(s..e, &t);
    }
    edits.sort_by_key(|x| std::cmp::Reverse(x.0));
    for (first, last, new_lines) in edits {
        // Comment lines inside a rewritten statement are kept above it.
        let kept: Vec<String> = out[first..=last].iter().filter(|l| l.trim_start().starts_with('#')).cloned().collect();
        out.splice(first..=last, kept.into_iter().chain(new_lines));
    }
    if !appends.is_empty() {
        // Before the final newline (an empty last line).
        let at = if out.last().is_some_and(|l| l.is_empty()) { out.len() - 1 } else { out.len() };
        out.splice(at..at, appends);
    }
    out
}

// ---------------------------------------------------------------------
// Edits on the source.

/// The edges of the model as (v0, v1) pairs with where they come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeKind {
    /// Between faces (from the loops).
    Face,
    /// `lines`: always drawn.
    Line(usize),
    /// `marks`: drawn with their face.
    Mark(usize),
}

pub fn same_edge(a: [usize; 2], b: [usize; 2]) -> bool {
    (a[0] == b[0] && a[1] == b[1]) || (a[0] == b[1] && a[1] == b[0])
}

/// What an edge of the object (by index) is in the source.
pub fn edge_kind(src: &ModelSource, e: [u8; 4]) -> EdgeKind {
    let ab = [e[0] as usize, e[1] as usize];
    if e[2] == 0xFF && e[3] == 0xFF
        && let Some(i) = src.lines.iter().position(|l| same_edge(*l, ab))
    {
        return EdgeKind::Line(i);
    }
    if e[2] != 0xFF && e[2] == e[3]
        && let Some(i) = src.marks.iter().position(|l| same_edge(*l, ab))
    {
        return EdgeKind::Mark(i);
    }
    EdgeKind::Face
}

pub fn move_vertex(src: &ModelSource, i: usize, to: [f64; 3]) -> ModelSource {
    let mut m = src.clone();
    if let Some(v) = m.vertices.get_mut(i) {
        *v = to;
    }
    m
}

pub fn add_vertex(src: &ModelSource, at: [f64; 3]) -> (ModelSource, usize) {
    let mut m = src.clone();
    m.vertices.push(at);
    let n = m.vertices.len() - 1;
    (m, n)
}

/// Remove a vertex: faces lose it (and go when fewer than 3 remain),
/// lines and marks using it go, later indices move down.
pub fn delete_vertex(src: &ModelSource, i: usize) -> ModelSource {
    let mut m = src.clone();
    if i >= m.vertices.len() {
        return m;
    }
    m.vertices.remove(i);
    let fix = |v: usize| if v > i { v - 1 } else { v };
    m.faces = m.faces.iter().map(|f| f.iter().filter(|&&v| v != i).map(|&v| fix(v)).collect::<Vec<_>>()).filter(|f| f.len() >= 3).collect();
    m.lines = m.lines.iter().filter(|l| l[0] != i && l[1] != i).map(|l| [fix(l[0]), fix(l[1])]).collect();
    m.marks = m.marks.iter().filter(|l| l[0] != i && l[1] != i).map(|l| [fix(l[0]), fix(l[1])]).collect();
    m
}

/// Join two vertices: a mark when both lie on one face's plane (drawn
/// with that face), else a line (always drawn). Err when they are
/// joined already.
pub fn connect(src: &ModelSource, a: usize, b: usize) -> Result<ModelSource, String> {
    if a == b || a >= src.vertices.len() || b >= src.vertices.len() {
        return Err("pick two different vertices".into());
    }
    let built = build(src)?;
    if built.obj.edges.iter().any(|e| same_edge([e[0] as usize, e[1] as usize], [a, b])) {
        return Err(format!("v{a} and v{b} are joined already"));
    }
    let mut m = src.clone();
    let v = &built.obj.verts;
    let on = |f: &Face, k: usize| {
        let d: i32 = (0..3).map(|c| f.n[c] as i32 * v[k][c] as i32).sum();
        (d - f.d as i32).abs() <= 127
    };
    if built.obj.faces.iter().any(|f| on(f, a) && on(f, b)) {
        m.marks.push([a, b]);
    } else {
        m.lines.push([a, b]);
    }
    Ok(m)
}

/// Remove an edge: a line or mark goes; an edge between faces takes the
/// faces sharing it (explicit faces only: a hull's edges follow its
/// vertices).
pub fn delete_edge(src: &ModelSource, a: usize, b: usize) -> Result<ModelSource, String> {
    let mut m = src.clone();
    let (nl, nm) = (m.lines.len(), m.marks.len());
    m.lines.retain(|l| !same_edge(*l, [a, b]));
    m.marks.retain(|l| !same_edge(*l, [a, b]));
    if m.lines.len() != nl || m.marks.len() != nm {
        return Ok(m);
    }
    if src.hull {
        return Err(format!("v{a}-v{b} is an edge of the hull: convert to explicit faces first, or move or delete a vertex"));
    }
    let uses = |f: &Vec<usize>| (0..f.len()).any(|k| same_edge([f[k], f[(k + 1) % f.len()]], [a, b]));
    let before = m.faces.len();
    m.faces.retain(|f| !uses(f));
    if m.faces.len() == before {
        return Err(format!("no edge v{a}-v{b}"));
    }
    Ok(m)
}

/// A face from a loop of vertices (explicit faces only).
pub fn add_face(src: &ModelSource, lp: &[usize]) -> Result<ModelSource, String> {
    if src.hull {
        return Err("the faces are the hull's: convert to explicit faces first".into());
    }
    if lp.len() < 3 {
        return Err("a face needs three or more vertices, picked in order round it".into());
    }
    let mut m = src.clone();
    m.faces.push(lp.to_vec());
    Ok(m)
}

pub fn delete_face(src: &ModelSource, f: usize) -> Result<ModelSource, String> {
    if src.hull {
        return Err("the faces are the hull's: convert to explicit faces first".into());
    }
    let mut m = src.clone();
    if f >= m.faces.len() {
        return Err(format!("no face {f}"));
    }
    m.faces.remove(f);
    Ok(m)
}

/// `hull = true` turned into the hull's faces written out (the same
/// object).
pub fn to_explicit(src: &ModelSource) -> Result<ModelSource, String> {
    let b = build(src)?;
    let mut m = src.clone();
    m.hull = false;
    m.faces = b.loops;
    Ok(m)
}

// ---------------------------------------------------------------------
// The view: w3_'s projection.

/// The editor's view of a model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub yaw: u8,
    pub pitch: u8,
    pub roll: u8,
    /// World units ahead of the camera.
    pub dist: i16,
}

impl Default for Orbit {
    fn default() -> Orbit {
        Orbit { yaw: 40, pitch: 20, roll: 0, dist: 1200 }
    }
}

/// The Kit's default view (the whole screen) and its centre.
pub const VIEW: [u8; 4] = [0, 0, 255, 191];
pub const CX: f32 = 128.0;
pub const CY: f32 = 96.0;

impl Orbit {
    pub fn inst(&self) -> Inst {
        let mut i = Inst::at([0, 0, self.dist]);
        i.axes = wire::matrix(self.yaw, self.pitch, self.roll);
        i
    }

    /// A distance at which the object fills about half the view's height
    /// (its nearest point well beyond the near plane).
    pub fn fit(obj: &Object) -> i16 {
        let r = obj.world_radius() as f32;
        (r * 2.2).max(r + 300.0).clamp(300.0, 16000.0) as i16
    }

    /// A model point (model units) in camera space (world units, float).
    pub fn camera(&self, obj: &Object, v: [f32; 3]) -> [f32; 3] {
        let ax = self.inst().axes;
        let s = (1u32 << obj.shift) as f32;
        let mut c = [0.0, 0.0, self.dist as f32];
        for (a, axis) in ax.iter().enumerate() {
            for k in 0..3 {
                c[k] += axis[k] as f32 / 16384.0 * v[a] * s;
            }
        }
        c
    }

    /// Its place on the 256 x 192 screen (None behind the near plane).
    pub fn screen(&self, obj: &Object, v: [f32; 3]) -> Option<(f32, f32)> {
        let c = self.camera(obj, v);
        (c[2] >= wire::NEAR as f32).then(|| (CX + c[0] * 128.0 / c[2], CY - c[1] * 128.0 / c[2]))
    }

    /// A move on the screen (pixels) as a move in model units at a
    /// vertex's depth: the inverse rotation of (dx, -dy) * z / 128.
    pub fn unproject_delta(&self, obj: &Object, at: [f32; 3], dx: f32, dy: f32) -> [f32; 3] {
        let z = self.camera(obj, at)[2].max(wire::NEAR as f32);
        let w = [dx * z / 128.0, -dy * z / 128.0, 0.0];
        let ax = self.inst().axes;
        let s = (1u32 << obj.shift) as f32;
        [0, 1, 2].map(|a| (0..3).map(|k| ax[a][k] as f32 / 16384.0 * w[k]).sum::<f32>() / s)
    }

    /// The faces w3_draw sees from here: its own fixed-point test (the
    /// camera in object space in bytes, n . cam > d scaled).
    pub fn visible(&self, obj: &Object) -> Vec<bool> {
        let mut w = Wire::new(VIEW);
        w.camera(&Inst::at([0, 0, 0]));
        fixed_visibility(&w, obj, &self.inst())
    }

    /// The faces seen in exact arithmetic (the ideal the Z80 rounds).
    pub fn visible_exact(&self, obj: &Object) -> Vec<bool> {
        let inst = self.inst();
        let ax = inst.axes.map(|a| a.map(|c| c as f64 / 16384.0));
        // The camera (origin) in object space: R^T (0 - pos), in model units.
        let p = inst.pos.map(|c| c as f64);
        let s = (1u32 << obj.shift) as f64;
        let cam = [0, 1, 2].map(|a| -(0..3).map(|k| ax[a][k] * p[k]).sum::<f64>() / s);
        obj.faces.iter().map(|f| (0..3).map(|k| f.n[k] as f64 * cam[k]).sum::<f64>() > f.d as f64).collect()
    }
}

fn kern(c: &[[i8; 3]; 3], v: [i8; 3]) -> [i16; 3] {
    let mut s = [0i16; 3];
    for i in 0..3 {
        for j in 0..3 {
            s[i] = s[i].wrapping_add(c[i][j] as i16 * v[j] as i16);
        }
    }
    s
}

/// w3_draw's face flags for an instance (zx_gfx::wire's arithmetic).
pub fn fixed_visibility(w: &Wire, obj: &Object, inst: &Inst) -> Vec<bool> {
    if obj.flags & model::ALL_EDGES != 0 {
        return vec![true; obj.faces.len()];
    }
    let Some(t16) = w.to_camera(inst.pos) else { return vec![false; obj.faces.len()] };
    let a7 = inst.axes.map(|ax| ax.map(wire::r7));
    let mut m = [[0i8; 3]; 3];
    for j in 0..3 {
        let s = kern(&w.c7, a7[j]);
        for i in 0..3 {
            m[i][j] = wire::r7(s[i]);
        }
    }
    let big = t16.iter().fold(0u16, |o, c| o | c.unsigned_abs());
    let a = (0..16).find(|a| big >> a <= 127).unwrap_or(15);
    let tp = t16.map(|c| (c >> a) as i8);
    let mt = [0, 1, 2].map(|j| [0, 1, 2].map(|i| m[i][j]));
    let cam = kern(&mt, tp).map(|c| c.wrapping_neg());
    let big = cam.iter().fold(0u16, |o, c| o | c.unsigned_abs());
    let b = (0..16).find(|b| big >> b <= 127).unwrap_or(15);
    let cc = cam.map(|c| (c >> b) as i8);
    let e = 7 + obj.shift as i32 - a - b;
    obj.faces
        .iter()
        .map(|f| {
            let lhs = kern(&[cc, [0; 3], [0; 3]], f.n)[0];
            if e >= 0 { (lhs.wrapping_sub(1) >> e) >= f.d } else { lhs > (f.d >> -e) }
        })
        .collect()
}

/// The point (screen) to segment distance.
pub fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 <= 1e-6 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) };
    let (x, y) = (a.0 + t * dx - p.0, a.1 + t * dy - p.1);
    (x * x + y * y).sqrt()
}

/// Is a point inside a polygon (screen)?
pub fn inside(p: (f32, f32), poly: &[(f32, f32)]) -> bool {
    let mut c = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            c = !c;
        }
    }
    c
}

/// An `.obj` turned into a model file's text (Import OBJ).
pub fn obj_to_text(obj_text: &str, name: &str, fit: f64) -> Result<String, String> {
    let src = model::parse_obj(obj_text, name, fit)?;
    // Bake the fit into whole model units so the file is plain.
    let scale = source_scale(&src);
    let mut m = src.clone();
    m.vertices = src.vertices.iter().map(|v| v.map(|c| (c * scale).round())).collect();
    m.fit = None;
    m.scale = None;
    m.shift = Some(2);
    make_model(&m)?;
    let mut lines = vec![format!("# {name}: imported from Wavefront OBJ (fitted to +-{} model units).", num(fit))];
    for (k, v, l) in values(&m) {
        if let Some(v) = v {
            lines.extend(format_stmt(k, &v, l));
        }
    }
    lines.push(String::new());
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(t: &str) -> Vec<String> {
        t.split('\n').map(str::to_string).collect()
    }

    fn game_models() -> Vec<std::path::PathBuf> {
        let g = ferrite_games::games_dir();
        let mut v = Vec::new();
        for d in ["vector/models", "saltglass/models"] {
            for e in std::fs::read_dir(g.join(d)).unwrap().flatten() {
                v.push(e.path());
            }
        }
        v.sort();
        v
    }

    #[test]
    fn every_game_model_round_trips_byte_for_byte() {
        for p in game_models() {
            let text = std::fs::read_to_string(&p).unwrap();
            let doc = read_file(&p, &text).unwrap().unwrap();
            assert_eq!(write_file(&p, &doc).unwrap(), text, "{}", p.display());
            // Through the asset format's in-memory item as well.
            let m = Model::from_lines(&lines(&text)).unwrap();
            assert_eq!(m.with_src(m.src.clone()).lines.join("\n"), text);
            assert!(m.built.is_ok(), "{}", p.display());
        }
        assert!(read_file(Path::new("a.zxa"), "").is_none());
    }

    #[test]
    fn an_edit_changes_only_its_lines() {
        let p = ferrite_games::games_dir().join("vector/models/heron.toml");
        let text = std::fs::read_to_string(&p).unwrap();
        let m = Model::from_lines(&lines(&text)).unwrap();
        // Move vertex 4: one line differs, by that vertex only.
        let m2 = m.with_src(move_vertex(&m.src, 4, [46.0, 1.0, 40.0]));
        let diff: Vec<usize> = (0..m.lines.len()).filter(|&i| m.lines[i] != m2.lines[i]).collect();
        assert_eq!(diff.len(), 1);
        assert!(m2.lines[diff[0]].contains("[46, 1, 40]"), "{}", m2.lines[diff[0]]);
        assert_eq!(m2.lines.len(), m.lines.len());
        assert_eq!(parse_model(&m2.lines.join("\n")).unwrap().vertices[4], [46.0, 1.0, 40.0]);
        // A new vertex rewrites the vertices statement only; comments stay.
        let (s3, n) = add_vertex(&m.src, [0.0, 40.0, -80.0]);
        let m3 = m.with_src(s3);
        assert_eq!(n, 28);
        assert!(m3.lines[0].starts_with("# Heron"));
        let back = parse_model(&m3.lines.join("\n")).unwrap();
        assert_eq!(back.vertices.len(), 29);
        assert_eq!(back.faces, m.src.faces);
        assert_eq!(back.marks, m.src.marks);
        // Deleting it again gives the same source.
        let m4 = m3.with_src(delete_vertex(&m3.src, 28));
        assert_eq!(parse_model(&m4.lines.join("\n")).unwrap(), m.src);
    }

    #[test]
    fn edits_keep_the_model_consistent() {
        let p = ferrite_games::games_dir().join("vector/models/kestrel.toml");
        let m = Model::from_lines(&lines(&std::fs::read_to_string(&p).unwrap())).unwrap();
        let b = m.built.as_ref().unwrap();
        assert!(m.src.hull);
        // Hull edges cannot be deleted; faces cannot be added.
        let e = b.obj.edges[0];
        assert!(delete_edge(&m.src, e[0] as usize, e[1] as usize).unwrap_err().contains("hull"));
        // Converting to explicit faces gives the same object.
        let ex = to_explicit(&m.src).unwrap();
        let bx = build(&ex).unwrap();
        assert_eq!(bx.obj.faces, b.obj.faces);
        assert_eq!(bx.obj.edges.len(), b.obj.edges.len());
        let mx = m.with_src(ex.clone());
        let back = parse_model(&mx.lines.join("\n")).unwrap();
        assert!(!back.hull && back.faces == ex.faces);
        // Now an edge can go (its two faces with it) and a face be added.
        let e = bx.obj.edges[0];
        let d = delete_edge(&ex, e[0] as usize, e[1] as usize).unwrap();
        assert_eq!(d.faces.len(), ex.faces.len() - 2);
        let f = add_face(&d, &ex.faces[0]).unwrap();
        assert_eq!(f.faces.len(), ex.faces.len() - 1);
        assert_eq!(delete_face(&f, f.faces.len() - 1).unwrap(), d);
        // Connect: the nose to a tail vertex is a line (no common face
        // plane), joined twice is refused.
        let (s, n) = add_vertex(&m.src, [0.0, 0.0, 0.0]);
        let c = connect(&s, 0, n).unwrap();
        assert_eq!(c.lines, vec![[0, n]]);
        assert!(connect(&c, n, 0).unwrap_err().contains("joined already"));
        // Deleting a vertex renumbers lines.
        let d = delete_vertex(&c, 1);
        assert_eq!(d.lines, vec![[0, n - 1]]);
    }

    #[test]
    fn the_view_matches_the_reference_renderer() {
        let p = ferrite_games::games_dir().join("vector/models/lantern.toml");
        let m = Model::from_lines(&lines(&std::fs::read_to_string(&p).unwrap())).unwrap();
        let obj = &m.built.as_ref().unwrap().obj;
        for (yaw, pitch) in [(0u8, 0u8), (40, 20), (100, 200), (170, 60)] {
            let o = Orbit { yaw, pitch, roll: 0, dist: Orbit::fit(obj) };
            // The fixed-point face flags give the reference's count of faces.
            let mut w = Wire::new(VIEW);
            w.camera(&Inst::at([0, 0, 0]));
            let mut buf = vec![0u8; 6144];
            let d = w.draw(obj, &o.inst(), &mut buf);
            assert_eq!(o.visible(obj).iter().filter(|v| **v).count(), d.faces as usize);
            // The ends of every drawn edge project within two pixels of a
            // lit pixel of the reference's frame.
            let vis = o.visible(obj);
            for e in &obj.edges {
                let seen = |f: u8| f != 0xFF && vis[f as usize];
                if !(seen(e[2]) || seen(e[3])) {
                    continue;
                }
                for v in [e[0], e[1]] {
                    let (x, y) = o.screen(obj, obj.verts[v as usize].map(|c| c as f32)).unwrap();
                    let lit = (-2..=2).any(|dx: i32| (-2..=2).any(|dy: i32| zx_gfx::raster::get(&buf, (x as i32 + dx).clamp(0, 255) as u8, (y as i32 + dy).clamp(0, 191) as u8)));
                    assert!(lit, "v{v} at {x},{y}");
                }
            }
            // A drag on the screen moves a vertex that way.
            let v0 = obj.verts[0].map(|c| c as f32);
            let dv = o.unproject_delta(obj, v0, 10.0, 0.0);
            let moved = [v0[0] + dv[0], v0[1] + dv[1], v0[2] + dv[2]];
            let (a, b) = (o.screen(obj, v0).unwrap(), o.screen(obj, moved).unwrap());
            assert!((b.0 - a.0 - 10.0).abs() < 2.5 && (b.1 - a.1).abs() < 2.5, "{a:?} {b:?}");
        }
    }

    #[test]
    fn obj_import_writes_a_model_file() {
        let obj = "v 0 0 1\nv 1 0 -1\nv -1 0 -1\nv 0 1 -1\nf 1 2 4\nf 1 4 3\nf 2 3 4\nf 1 3 2\n";
        let t = obj_to_text(obj, "tetra", 60.0).unwrap();
        let m = parse_model(&t).unwrap();
        assert_eq!(m.vertices[0], [0.0, 0.0, -60.0]);
        assert_eq!(m.faces.len(), 4);
        assert!(make_model(&m).is_ok());
    }
}
