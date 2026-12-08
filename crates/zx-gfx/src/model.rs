//! Wireframe models for the Game Kit's 3D module (games/kit/wire.asm):
//! the object format, a small text format (`models/*.toml`), Wavefront
//! OBJ import, and `make_model`, which derives face normals and
//! plane distances, the edge list with each edge's faces, the bounding
//! radius, checks the limits and convexity, and writes the object as
//! bytes or as assembler source.
//!
//! The object format (all integers; i8 coordinates are model units, one
//! unit = 2^shift world units):
//!
//! ```text
//! header  nverts, nfaces, nedges, shift, radius, flags      6 bytes
//! verts   nverts x (x, y, z) i8
//! faces   nfaces x (nx, ny, nz) i8, d i16                    the unit normal x 127,
//!                                                            d = n . (a vertex of the face)
//! edges   nedges x (v0, v1, f0, f1) u8                       f0 = $FF: always drawn;
//!                                                            f1 = $FF: one face
//! ```
//!
//! An edge is drawn if either of its faces faces the camera (n . cam > d,
//! the camera in model units). For a convex object that is exact hidden
//! line removal. `flags` bit 0 ([`ALL_EDGES`]): draw every edge.

use std::fmt::Write as _;

/// The Kit's limits per object.
pub const MAX_VERTS: usize = 32;
pub const MAX_FACES: usize = 24;
pub const MAX_EDGES: usize = 64;
/// Object flag: no back-face culling, every edge is drawn.
pub const ALL_EDGES: u8 = 1;
/// Object flags: a planet, drawn as a circle of the radius (W3_PLANETS).
pub const PLANET: u8 = 2;
/// The largest world radius (radius << shift) the pipeline takes.
pub const MAX_WORLD_RADIUS: u32 = 16256;

/// A face: its outward unit normal x 127 and d = n . p for a point p on
/// it (model units).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Face {
    pub n: [i8; 3],
    pub d: i16,
}

/// An object in the Kit's format.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Object {
    pub shift: u8,
    pub radius: u8,
    pub flags: u8,
    pub verts: Vec<[i8; 3]>,
    pub faces: Vec<Face>,
    /// v0, v1, f0, f1.
    pub edges: Vec<[u8; 4]>,
}

impl Object {
    /// The bytes wire.asm reads.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![self.verts.len() as u8, self.faces.len() as u8, self.edges.len() as u8, self.shift, self.radius, self.flags];
        for v in &self.verts {
            b.extend(v.iter().map(|c| *c as u8));
        }
        for f in &self.faces {
            b.extend(f.n.iter().map(|c| *c as u8));
            b.extend(f.d.to_le_bytes());
        }
        for e in &self.edges {
            b.extend(e);
        }
        b
    }

    pub fn from_bytes(b: &[u8]) -> Result<Object, String> {
        if b.len() < 6 {
            return Err("object: shorter than its header".into());
        }
        let (nv, nf, ne) = (b[0] as usize, b[1] as usize, b[2] as usize);
        let need = 6 + 3 * nv + 5 * nf + 4 * ne;
        if b.len() < need {
            return Err(format!("object: {} bytes, the header says {need}", b.len()));
        }
        let mut at = 6;
        let mut verts = Vec::new();
        for _ in 0..nv {
            verts.push([b[at] as i8, b[at + 1] as i8, b[at + 2] as i8]);
            at += 3;
        }
        let mut faces = Vec::new();
        for _ in 0..nf {
            faces.push(Face { n: [b[at] as i8, b[at + 1] as i8, b[at + 2] as i8], d: i16::from_le_bytes([b[at + 3], b[at + 4]]) });
            at += 5;
        }
        let mut edges = Vec::new();
        for _ in 0..ne {
            edges.push([b[at], b[at + 1], b[at + 2], b[at + 3]]);
            at += 4;
        }
        Ok(Object { shift: b[3], radius: b[4], flags: b[5], verts, faces, edges })
    }

    /// The world radius: radius << shift.
    pub fn world_radius(&self) -> u32 {
        (self.radius as u32) << self.shift
    }

    /// Assembler source: `label:` then commented `db`/`dw` lines.
    pub fn to_asm(&self, label: &str, comment: &str) -> String {
        let mut s = String::new();
        if !comment.is_empty() {
            for l in comment.lines() {
                let _ = writeln!(s, "; {l}");
            }
        }
        let _ = writeln!(s, "{label}:");
        let _ = writeln!(
            s,
            "        db {},{},{},{},{},{}   ; {} vertices, {} faces, {} edges, shift {}, radius {} ({} world), flags {}",
            self.verts.len(),
            self.faces.len(),
            self.edges.len(),
            self.shift,
            self.radius,
            self.flags,
            self.verts.len(),
            self.faces.len(),
            self.edges.len(),
            self.shift,
            self.radius,
            self.world_radius(),
            self.flags
        );
        for (i, v) in self.verts.iter().enumerate() {
            let _ = writeln!(s, "        db {},{},{}{:>w$}; v{i}", v[0], v[1], v[2], "", w = 14usize.saturating_sub(format!("{},{},{}", v[0], v[1], v[2]).len()));
        }
        for (i, f) in self.faces.iter().enumerate() {
            let _ = writeln!(s, "        db {},{},{} : dw {}{:>w$}; f{i}", f.n[0], f.n[1], f.n[2], f.d, "", w = 14usize.saturating_sub(format!("{},{},{} : dw {}", f.n[0], f.n[1], f.n[2], f.d).len().saturating_sub(5)));
        }
        for (i, e) in self.edges.iter().enumerate() {
            let face = |f: u8| if f == 0xFF { "-".to_string() } else { format!("f{f}") };
            let _ = writeln!(s, "        db {},{},${:02X},${:02X}      ; e{i}: v{}-v{}, {} {}", e[0], e[1], e[2], e[3], e[0], e[1], face(e[2]), face(e[3]));
        }
        s
    }
}

/// A model as written: float coordinates (model units after `scale`),
/// faces as vertex loops, extra always-drawn lines.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ModelSource {
    pub name: String,
    pub vertices: Vec<[f64; 3]>,
    pub faces: Vec<Vec<usize>>,
    pub lines: Vec<[usize; 2]>,
    /// Lines on a face (details: hatches, engines, windows), drawn when
    /// that face is seen.
    pub marks: Vec<[usize; 2]>,
    /// World units per model unit = 2^shift.
    pub shift: Option<u8>,
    /// Multiply the coordinates by this; `None` with `fit`: scale so the
    /// largest coordinate becomes `fit`.
    pub scale: Option<f64>,
    pub fit: Option<f64>,
    /// Draw every edge (no back-face culling).
    pub all_edges: bool,
    /// The faces are the convex hull of the vertices (`faces` ignored).
    pub hull: bool,
}

/// What `make_model` reports besides the object.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ModelReport {
    pub convex: bool,
    /// Vertices beyond a face's plane (convexity), worst distance.
    pub worst_outside: f64,
    pub warnings: Vec<String>,
    /// Rough Z80 cost of drawing it (T-states): setup, per vertex, per
    /// face and per edge from tests/wire.rs's measurements, pixels not
    /// included.
    pub cost_estimate: u32,
}

/// Measured costs (tests/wire.rs `draw_profile`, Vector's ships in view,
/// K2.5): per instance, per face, per vertex used, per edge drawn (about
/// half of them; the loop over the hidden ones included), pixels not
/// included (74-110 T each).
pub const COST_SETUP: u32 = 18_000;
pub const COST_FACE: u32 = 900;
pub const COST_VERTEX: u32 = 3_650;
pub const COST_EDGE: u32 = 1_200;

/// Build the Kit's object from a model: normals (Newell's method, turned
/// away from the centroid), plane distances, edges with their faces,
/// the bounding radius, limits and convexity.
pub fn make_model(src: &ModelSource) -> Result<(Object, ModelReport), String> {
    let name = if src.name.is_empty() { "model" } else { &src.name };
    let mut rep = ModelReport { convex: true, ..Default::default() };
    if src.vertices.is_empty() {
        return Err(format!("{name}: no vertices"));
    }
    if src.vertices.len() > MAX_VERTS {
        return Err(format!("{name}: {} vertices (at most {MAX_VERTS})", src.vertices.len()));
    }
    if !src.hull && src.faces.len() > MAX_FACES {
        return Err(format!("{name}: {} faces (at most {MAX_FACES})", src.faces.len()));
    }
    let maxc = src.vertices.iter().flat_map(|v| v.iter()).fold(0f64, |m, c| m.max(c.abs()));
    let scale = match (src.scale, src.fit) {
        (Some(s), _) => s,
        (None, Some(f)) if maxc > 0.0 => f / maxc,
        _ => 1.0,
    };
    let mut verts = Vec::new();
    for (i, v) in src.vertices.iter().enumerate() {
        let mut q = [0i8; 3];
        for k in 0..3 {
            let c = (v[k] * scale).round();
            if !(-127.0..=127.0).contains(&c) {
                return Err(format!("{name}: vertex {i} coordinate {c} is beyond -127..127 (scale it down)"));
            }
            q[k] = c as i8;
        }
        verts.push(q);
    }
    let nv = verts.len();
    let hulled;
    let src_faces = if src.hull {
        hulled = hull(&verts);
        if hulled.is_empty() {
            return Err(format!("{name}: the vertices are flat (no hull)"));
        }
        &hulled
    } else {
        &src.faces
    };
    if src_faces.len() > MAX_FACES {
        return Err(format!("{name}: {} faces (at most {MAX_FACES})", src_faces.len()));
    }
    for (fi, f) in src_faces.iter().enumerate() {
        if f.len() < 3 {
            return Err(format!("{name}: face {fi} has {} vertices", f.len()));
        }
        if let Some(&v) = f.iter().find(|&&v| v >= nv) {
            return Err(format!("{name}: face {fi} uses vertex {v} (there are {nv})"));
        }
    }
    let fv = |v: [i8; 3]| [v[0] as f64, v[1] as f64, v[2] as f64];
    let centroid = {
        let mut c = [0f64; 3];
        for v in &verts {
            for k in 0..3 {
                c[k] += v[k] as f64 / nv as f64;
            }
        }
        c
    };
    let mut faces = Vec::new();
    let mut planes = Vec::new();
    for (fi, f) in src_faces.iter().enumerate() {
        let mut n = [0f64; 3];
        for i in 0..f.len() {
            let (a, b) = (fv(verts[f[i]]), fv(verts[f[(i + 1) % f.len()]]));
            n[0] += (a[1] - b[1]) * (a[2] + b[2]);
            n[1] += (a[2] - b[2]) * (a[0] + b[0]);
            n[2] += (a[0] - b[0]) * (a[1] + b[1]);
        }
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len < 1e-9 {
            return Err(format!("{name}: face {fi} has no area"));
        }
        for c in &mut n {
            *c /= len;
        }
        let p = fv(verts[f[0]]);
        let off = (0..3).map(|k| n[k] * (p[k] - centroid[k])).sum::<f64>();
        if off < 0.0 {
            for c in &mut n {
                *c = -*c;
            }
        }
        let ni = [0, 1, 2].map(|k| (n[k] * 127.0).round().clamp(-127.0, 127.0) as i8);
        let d: i32 = (0..3).map(|k| ni[k] as i32 * verts[f[0]][k] as i32).sum();
        // Convexity: every vertex on the inner side of the plane.
        for (vi, v) in verts.iter().enumerate() {
            let dist = (0..3).map(|k| n[k] * (v[k] as f64 - p[k])).sum::<f64>();
            if dist > 0.75 {
                rep.convex = false;
                rep.worst_outside = rep.worst_outside.max(dist);
                if rep.warnings.len() < 4 {
                    rep.warnings.push(format!("not convex: vertex {vi} is {dist:.1} units outside face {fi}'s plane"));
                }
            }
        }
        // Flatness: the loop's vertices on its plane.
        for &vi in f {
            let dist = (0..3).map(|k| n[k] * (verts[vi][k] as f64 - p[k])).sum::<f64>().abs();
            if dist > 1.0 && rep.warnings.len() < 8 {
                rep.warnings.push(format!("face {fi} is not flat: vertex {vi} is {dist:.1} units off its plane"));
            }
        }
        faces.push(Face { n: ni, d: d as i16 });
        planes.push((n, p));
    }
    // Edges: each pair of neighbours in a loop, with the faces sharing it.
    let mut edges: Vec<([u8; 2], Vec<u8>)> = Vec::new();
    for (fi, f) in src_faces.iter().enumerate() {
        for i in 0..f.len() {
            let (a, b) = (f[i] as u8, f[(i + 1) % f.len()] as u8);
            if a == b {
                continue;
            }
            match edges.iter_mut().find(|(e, _)| (e[0] == a && e[1] == b) || (e[0] == b && e[1] == a)) {
                Some((_, fs)) => fs.push(fi as u8),
                None => edges.push(([a, b], vec![fi as u8])),
            }
        }
    }
    let mut out_edges = Vec::new();
    for (e, fs) in &edges {
        if fs.len() > 2 {
            return Err(format!("{name}: edge v{}-v{} is shared by {} faces", e[0], e[1], fs.len()));
        }
        out_edges.push([e[0], e[1], fs[0], *fs.get(1).unwrap_or(&0xFF)]);
    }
    for (li, l) in src.lines.iter().enumerate() {
        if l[0] >= nv || l[1] >= nv {
            return Err(format!("{name}: line {li} uses a vertex beyond {nv}"));
        }
        out_edges.push([l[0] as u8, l[1] as u8, 0xFF, 0xFF]);
    }
    for (mi, l) in src.marks.iter().enumerate() {
        if l[0] >= nv || l[1] >= nv {
            return Err(format!("{name}: mark {mi} uses a vertex beyond {nv}"));
        }
        // The face whose plane both ends lie on (within a unit).
        let off = |(n, p): &([f64; 3], [f64; 3]), v: usize| (0..3).map(|k| n[k] * (verts[v][k] as f64 - p[k])).sum::<f64>().abs();
        let fi = planes.iter().enumerate().map(|(fi, pl)| (fi, off(pl, l[0]).max(off(pl, l[1])))).min_by(|a, b| a.1.total_cmp(&b.1));
        match fi {
            Some((fi, d)) if d <= 1.0 => out_edges.push([l[0] as u8, l[1] as u8, fi as u8, fi as u8]),
            _ => return Err(format!("{name}: mark {mi} (v{}-v{}) lies on no face", l[0], l[1])),
        }
    }
    if out_edges.len() > MAX_EDGES {
        return Err(format!("{name}: {} edges (at most {MAX_EDGES})", out_edges.len()));
    }
    if src_faces.is_empty() && rep.convex {
        rep.warnings.push("no faces: every line is always drawn".into());
    }
    let r = verts.iter().map(|v| ((v[0] as f64).powi(2) + (v[1] as f64).powi(2) + (v[2] as f64).powi(2)).sqrt()).fold(0.0, f64::max).ceil() as u32;
    let shift = src.shift.unwrap_or(2);
    if shift > 7 {
        return Err(format!("{name}: shift {shift} (0-7)"));
    }
    if r > 255 || (r << shift) > MAX_WORLD_RADIUS {
        return Err(format!("{name}: radius {r} << shift {shift} = {} is beyond {MAX_WORLD_RADIUS} world units", r << shift));
    }
    let used: std::collections::BTreeSet<u8> = out_edges.iter().flat_map(|e| [e[0], e[1]]).collect();
    if used.len() < nv {
        rep.warnings.push(format!("{} vertices no edge uses", nv - used.len()));
    }
    let obj = Object { shift, radius: r as u8, flags: if src.all_edges { ALL_EDGES } else { 0 }, verts, faces, edges: out_edges };
    // About half the faces face the camera, so most vertices and about
    // half the edges are drawn.
    rep.cost_estimate = COST_SETUP + COST_FACE * obj.faces.len() as u32 + COST_VERTEX * used.len() as u32 + COST_EDGE * obj.edges.len().div_ceil(2) as u32;
    Ok((obj, rep))
}

/// The faces of the convex hull of `v` (exact integer arithmetic): each
/// plane through three vertices with every vertex on one side, as the
/// loop of the vertices on it (ordered around their middle). Empty when
/// the vertices are flat.
pub fn hull(v: &[[i8; 3]]) -> Vec<Vec<usize>> {
    let p: Vec<[i64; 3]> = v.iter().map(|q| q.map(|c| c as i64)).collect();
    let sub = |a: [i64; 3], b: [i64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [i64; 3], b: [i64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [i64; 3], b: [i64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut seen: Vec<Vec<usize>> = Vec::new();
    let mut faces = Vec::new();
    let n = p.len();
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let nn = cross(sub(p[j], p[i]), sub(p[k], p[i]));
                if nn == [0, 0, 0] {
                    continue;
                }
                let d = dot(nn, p[i]);
                let side: Vec<i64> = p.iter().map(|q| dot(nn, *q) - d).collect();
                if side.iter().any(|s| *s > 0) && side.iter().any(|s| *s < 0) {
                    continue;
                }
                let on: Vec<usize> = (0..n).filter(|q| side[*q] == 0).collect();
                if seen.contains(&on) {
                    continue;
                }
                seen.push(on.clone());
                // Order the loop by angle in the plane around the middle.
                let c = on.iter().fold([0f64; 3], |a, q| [a[0] + p[*q][0] as f64, a[1] + p[*q][1] as f64, a[2] + p[*q][2] as f64]).map(|x| x / on.len() as f64);
                let nf = nn.map(|x| x as f64);
                let u = [p[on[0]][0] as f64 - c[0], p[on[0]][1] as f64 - c[1], p[on[0]][2] as f64 - c[2]];
                let w = [nf[1] * u[2] - nf[2] * u[1], nf[2] * u[0] - nf[0] * u[2], nf[0] * u[1] - nf[1] * u[0]];
                let mut ring: Vec<(f64, usize)> = on
                    .iter()
                    .map(|q| {
                        let r = [p[*q][0] as f64 - c[0], p[*q][1] as f64 - c[1], p[*q][2] as f64 - c[2]];
                        let (x, y) = (r[0] * u[0] + r[1] * u[1] + r[2] * u[2], r[0] * w[0] + r[1] * w[1] + r[2] * w[2]);
                        (y.atan2(x), *q)
                    })
                    .collect();
                ring.sort_by(|a, b| a.0.total_cmp(&b.0));
                faces.push(ring.into_iter().map(|r| r.1).collect());
            }
        }
    }
    faces
}

/// Parse the model text format: a TOML subset.
///
/// ```toml
/// name = "dart"
/// shift = 2                  # world units per model unit = 2^shift (default 2)
/// scale = 1.0                # optional: multiply the coordinates first
/// all_edges = false          # true: no back-face culling
/// vertices = [[0, 0, 60], [-30, 0, -20], [30, 0, -20], [0, 12, -20]]
/// faces = [[0, 1, 3], [0, 3, 2], [1, 2, 3], [0, 2, 1]]   # vertex loops
/// hull = true                # or: the faces are the vertices' convex hull
/// lines = [[0, 3]]           # optional: always-drawn lines
/// marks = [[4, 5]]           # optional: lines on a face, drawn with it
/// ```
pub fn parse_model(text: &str) -> Result<ModelSource, String> {
    let mut m = ModelSource::default();
    let mut src = String::new();
    for line in text.lines() {
        let mut in_str = false;
        let mut l = String::new();
        for ch in line.chars() {
            if ch == '"' {
                in_str = !in_str;
            }
            if ch == '#' && !in_str {
                break;
            }
            l.push(ch);
        }
        src.push_str(&l);
        src.push('\n');
    }
    // Statements: key = value, a value may span lines while brackets open.
    let mut stmts: Vec<(usize, String)> = Vec::new();
    let (mut cur, mut depth, mut start) = (String::new(), 0i32, 0);
    for (n, line) in src.lines().enumerate() {
        if cur.trim().is_empty() {
            start = n + 1;
        }
        for ch in line.chars() {
            match ch {
                '[' => depth += 1,
                ']' => depth -= 1,
                _ => {}
            }
        }
        cur.push_str(line);
        cur.push(' ');
        if depth <= 0 {
            if !cur.trim().is_empty() {
                stmts.push((start, cur.trim().to_string()));
            }
            cur.clear();
            depth = 0;
        }
    }
    if !cur.trim().is_empty() {
        return Err(format!("line {start}: unclosed '['"));
    }
    for (line, st) in stmts {
        let (k, v) = st.split_once('=').ok_or_else(|| format!("line {line}: expected key = value"))?;
        let (k, v) = (k.trim(), v.trim());
        let err = |e: String| format!("line {line}: {k}: {e}");
        match k {
            "name" => m.name = v.trim_matches('"').to_string(),
            "shift" => m.shift = Some(v.parse().map_err(|_| err(format!("'{v}' is not a number")))?),
            "scale" => m.scale = Some(v.parse().map_err(|_| err(format!("'{v}' is not a number")))?),
            "fit" => m.fit = Some(v.parse().map_err(|_| err(format!("'{v}' is not a number")))?),
            "all_edges" => m.all_edges = v == "true",
            "hull" => m.hull = v == "true",
            "vertices" => {
                for (i, t) in nested(v).map_err(err)?.into_iter().enumerate() {
                    if t.len() != 3 {
                        return Err(err(format!("vertex {i} has {} coordinates", t.len())));
                    }
                    m.vertices.push([t[0], t[1], t[2]]);
                }
            }
            "faces" => m.faces = nested(v).map_err(err)?.into_iter().map(|t| t.into_iter().map(|x| x as usize).collect()).collect(),
            "lines" | "marks" => {
                for t in nested(v).map_err(err)? {
                    if t.len() != 2 {
                        return Err(err(format!("a {} has two vertices", &k[..k.len() - 1])));
                    }
                    let l = [t[0] as usize, t[1] as usize];
                    if k == "lines" { m.lines.push(l) } else { m.marks.push(l) }
                }
            }
            _ => return Err(format!("line {line}: unknown key '{k}' (name, shift, scale, fit, all_edges, hull, vertices, faces, lines, marks)")),
        }
    }
    Ok(m)
}

/// `[[1, 2], [3, 4.5]]` as lists of numbers.
fn nested(v: &str) -> Result<Vec<Vec<f64>>, String> {
    let v = v.trim();
    let inner = v.strip_prefix('[').and_then(|s| s.strip_suffix(']')).ok_or("expected [[...], ...]")?;
    let mut out = Vec::new();
    let mut rest = inner.trim();
    while !rest.is_empty() {
        let s = rest.strip_prefix('[').ok_or_else(|| format!("expected '[' at '{}'", rest.chars().take(12).collect::<String>()))?;
        let end = s.find(']').ok_or("unclosed '['")?;
        let nums: Result<Vec<f64>, String> = s[..end].split(',').map(str::trim).filter(|x| !x.is_empty()).map(|x| x.parse::<f64>().map_err(|_| format!("'{x}' is not a number"))).collect();
        out.push(nums?);
        rest = s[end + 1..].trim_start().trim_start_matches(',').trim_start();
    }
    Ok(out)
}

/// Wavefront OBJ: `v x y z`, `f a b c ...` (1-based, `a/t/n` forms and
/// negative indices), `l a b ...`. Fitted to +-`fit` model units unless
/// the source sets a scale. OBJ's y is up and z towards the viewer; the
/// Kit's z points away, so z is negated (and the faces' normals are
/// turned outwards anyway).
pub fn parse_obj(text: &str, name: &str, fit: f64) -> Result<ModelSource, String> {
    let mut m = ModelSource { name: name.into(), fit: Some(fit), ..Default::default() };
    for (n, line) in text.lines().enumerate() {
        let mut w = line.split_whitespace();
        let idx = |t: &str, count: usize| -> Result<usize, String> {
            let i: i64 = t.split('/').next().unwrap_or("").parse().map_err(|_| format!("line {}: bad index '{t}'", n + 1))?;
            let r = if i < 0 { count as i64 + i } else { i - 1 };
            if r < 0 || r as usize >= count {
                return Err(format!("line {}: index {i} out of range", n + 1));
            }
            Ok(r as usize)
        };
        match w.next() {
            Some("v") => {
                let c: Result<Vec<f64>, _> = w.take(3).map(str::parse::<f64>).collect();
                let c = c.map_err(|_| format!("line {}: bad vertex", n + 1))?;
                if c.len() != 3 {
                    return Err(format!("line {}: a vertex needs x y z", n + 1));
                }
                m.vertices.push([c[0], c[1], -c[2]]);
            }
            Some("f") => {
                let f: Result<Vec<usize>, String> = w.map(|t| idx(t, m.vertices.len())).collect();
                m.faces.push(f?);
            }
            Some("l") => {
                let l: Result<Vec<usize>, String> = w.map(|t| idx(t, m.vertices.len())).collect();
                let l = l?;
                for p in l.windows(2) {
                    m.lines.push([p[0], p[1]]);
                }
            }
            _ => {}
        }
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TETRA: &str = r#"
name = "tetra"   # a test
shift = 3
vertices = [
  [0, 0, 60],
  [-40, 0, -30], [40, 0, -30],
  [0, 30, -30],
]
faces = [[0, 1, 3], [0, 3, 2], [1, 2, 3], [0, 2, 1]]
lines = [[0, 3]]
"#;

    #[test]
    fn tetrahedron() {
        let m = parse_model(TETRA).unwrap();
        assert_eq!(m.vertices.len(), 4);
        let (o, rep) = make_model(&m).unwrap();
        assert!(rep.convex, "{:?}", rep.warnings);
        assert_eq!((o.verts.len(), o.faces.len(), o.edges.len()), (4, 4, 7));
        assert_eq!(o.shift, 3);
        assert_eq!(o.radius, 60);
        // Every normal points away from the inside, d = n . p.
        for (f, src) in o.faces.iter().zip(&m.faces) {
            let inside: i32 = (0..3).map(|k| f.n[k] as i32 * (o.verts[0][k] as i32 + o.verts[1][k] as i32 + o.verts[2][k] as i32 + o.verts[3][k] as i32) / 4).sum();
            assert!(inside < f.d as i32, "{f:?}");
            let p = o.verts[src[0]];
            assert_eq!(f.d as i32, (0..3).map(|k| f.n[k] as i32 * p[k] as i32).sum::<i32>());
        }
        // Edges between two faces; the line always drawn.
        assert!(o.edges[..6].iter().all(|e| e[2] != 0xFF && e[3] != 0xFF));
        assert_eq!(o.edges[6], [0, 3, 0xFF, 0xFF]);
        let b = o.to_bytes();
        assert_eq!(b.len(), 6 + 12 + 20 + 28);
        assert_eq!(Object::from_bytes(&b).unwrap(), o);
        let asm = o.to_asm("tetra", "a tetrahedron");
        assert!(asm.contains("tetra:") && asm.contains("db 4,4,7,3,60,0"));
    }

    #[test]
    fn obj_import_and_limits() {
        let obj = "v 0 0 1\nv 1 0 -1\nv -1 0 -1\nv 0 1 -1\nf 1 2 4\nf 1 4 3\nf 2 3 4\nf 1 3 2\n";
        let m = parse_obj(obj, "t", 100.0).unwrap();
        let (o, rep) = make_model(&m).unwrap();
        assert!(rep.convex);
        assert_eq!(o.verts[0], [0, 0, -100]);
        let mut big = m.clone();
        big.vertices = (0..33).map(|i| [i as f64, 0.0, 0.0]).collect();
        big.faces.clear();
        assert!(make_model(&big).unwrap_err().contains("33 vertices"));
        // Not convex: a dent.
        let dent = parse_model("vertices = [[0,0,0],[40,0,0],[40,40,0],[20,10,0],[0,40,0],[0,0,40]]\nfaces = [[0,1,2,3,4],[0,5,1],[1,5,2],[2,5,3],[3,5,4],[4,5,0]]").unwrap();
        let (_, rep) = make_model(&dent).unwrap();
        assert!(!rep.convex);
    }

    #[test]
    fn hulls() {
        // A cube's hull: six squares; a point inside changes nothing.
        let m = parse_model("hull = true\nvertices = [[-9,-9,-9],[9,-9,-9],[9,9,-9],[-9,9,-9],[-9,-9,9],[9,-9,9],[9,9,9],[-9,9,9],[0,0,0]]").unwrap();
        let (o, rep) = make_model(&m).unwrap();
        assert!(rep.convex, "{:?}", rep.warnings);
        assert_eq!((o.faces.len(), o.edges.len()), (6, 12));
        assert!(o.edges.iter().all(|e| e[2] != 0xFF && e[3] != 0xFF));
        assert!(rep.warnings.iter().any(|w| w.contains("1 vertices no edge uses")));
        // A hexagonal prism with pyramids on its ends: 18 faces, 30 edges.
        let mut v = Vec::new();
        for i in 0..6 {
            let a = i as f64 * std::f64::consts::PI / 3.0;
            for y in [-30.0, 30.0] {
                v.push(format!("[{:.0},{y},{:.0}]", 60.0 * a.cos(), 60.0 * a.sin()));
            }
        }
        let text = format!("hull = true\nvertices = [{},[0,80,0],[0,-80,0]]", v.join(","));
        let (o, rep) = make_model(&parse_model(&text).unwrap()).unwrap();
        assert!(rep.convex);
        assert_eq!((o.verts.len(), o.faces.len(), o.edges.len()), (14, 18, 30));
    }

    #[test]
    fn marks_follow_their_face() {
        // A cube with a cross on its top face (+y, face 2) and a line
        // off every face (an error).
        let cube = "vertices = [[-9,-9,-9],[9,-9,-9],[9,9,-9],[-9,9,-9],[-9,-9,9],[9,-9,9],[9,9,9],[-9,9,9],[-4,9,0],[4,9,0],[0,0,0]]\nfaces = [[0,1,2,3],[4,5,6,7],[3,2,6,7],[0,1,5,4],[0,3,7,4],[1,2,6,5]]";
        let (o, rep) = make_model(&parse_model(&format!("{cube}\nmarks = [[8, 9]]")).unwrap()).unwrap();
        assert!(rep.convex, "{rep:?}");
        assert_eq!(o.edges.last(), Some(&[8, 9, 2, 2]));
        assert!(make_model(&parse_model(&format!("{cube}\nmarks = [[8, 10]]")).unwrap()).unwrap_err().contains("lies on no face"));
    }
}
