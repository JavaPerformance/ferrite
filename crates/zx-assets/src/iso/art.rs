//! Pictures for isometric rooms drawn from their boxes: blocks with
//! shaded faces, floor tiles and wall pieces, in the Kit's projection.
//! The studio offers them as starting points ("New block"); a game's art
//! is its own images (the room asset names them).

use zx_gfx::Sprite;

use super::{Frame, CELL};

/// How a block's faces are shaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Top plain, left face dithered, right face lined.
    Stone,
    /// A wooden crate: framed faces with a cross brace.
    Crate,
    /// Courses of bricks on the sides.
    Brick,
    /// Outline only.
    Plain,
}

impl Style {
    pub const ALL: [Style; 4] = [Style::Stone, Style::Crate, Style::Brick, Style::Plain];
    pub fn word(self) -> &'static str {
        match self {
            Style::Stone => "stone",
            Style::Crate => "crate",
            Style::Brick => "brick",
            Style::Plain => "plain",
        }
    }
    pub fn from_word(w: &str) -> Option<Style> {
        Style::ALL.into_iter().find(|s| s.word() == w)
    }
}

/// Which face a pixel of a box's picture is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Face {
    Top,
    Left,
    Right,
}

/// The face at pixel (sx, sy) of a w x d x h box's picture, with the
/// position on that face (u along it, v down it).
fn face_at(w: f32, d: f32, h: f32, sx: f32, sy: f32) -> Option<(Face, f32, f32)> {
    // top: x - y = sx - d, x + y = 2 sy
    let x = (2.0 * sy + sx - d) / 2.0;
    let y = (2.0 * sy - sx + d) / 2.0;
    if (0.0..w).contains(&x) && (0.0..d).contains(&y) {
        return Some((Face::Top, x, y));
    }
    // left face (y = d): x = sx, z = (x + d) / 2 + h - sy
    let z = (sx + d) / 2.0 + h - sy;
    if (0.0..w).contains(&sx) && (0.0..h).contains(&z) {
        return Some((Face::Left, sx, h - z));
    }
    // right face (x = w): y = w + d - sx, z = (w + y) / 2 + h - sy
    let y = w + d - sx;
    let z = (w + y) / 2.0 + h - sy;
    if (0.0..d).contains(&y) && (0.0..h).contains(&z) {
        return Some((Face::Right, y, h - z));
    }
    None
}

/// A block's picture: (w + d) x ((w + d) / 2 + h) pixels, drawn from the
/// box's corner (offset 0, 0).
pub fn block(w: u8, d: u8, h: u8, style: Style) -> Frame {
    let (pw, ph) = (w as usize + d as usize, (w as usize + d as usize) / 2 + h as usize);
    let mut s = Sprite::new(pw, ph);
    s.mask = Some(vec![0; s.stride() * ph]);
    let (fw, fd, fh) = (w as f32, d as f32, h as f32);
    let at = |x: i32, y: i32| -> Option<Face> {
        if x < 0 || y < 0 || x >= pw as i32 || y >= ph as i32 {
            return None;
        }
        face_at(fw, fd, fh, x as f32 + 0.5, y as f32 + 0.5).map(|f| f.0)
    };
    for y in 0..ph {
        for x in 0..pw {
            let Some((face, u, v)) = face_at(fw, fd, fh, x as f32 + 0.5, y as f32 + 0.5) else { continue };
            s.set_opaque(x, y, true);
            let (xi, yi) = (x as i32, y as i32);
            let edge = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dy)| at(xi + dx, yi + dy) != Some(face));
            let (ui, vi) = (u as i32, v as i32);
            let ink = edge
                || match (style, face) {
                    (Style::Plain, _) => false,
                    (Style::Stone, Face::Top) => (xi % 6 == 3) && (yi % 4 == 2),
                    (Style::Stone, Face::Left) => (xi + yi) % 2 == 0,
                    (Style::Stone, Face::Right) => yi % 2 == 0 && xi % 2 == 0,
                    (Style::Crate, Face::Top) => {
                        let (a, b) = (u as i32 - w as i32 / 2, v as i32 - d as i32 / 2);
                        a == 0 || b == 0
                    }
                    (Style::Crate, Face::Left) => ui == 1 || ui == w as i32 - 2 || vi == 1 || vi == h as i32 - 2 || ui == vi * w as i32 / h.max(1) as i32,
                    (Style::Crate, Face::Right) => ui == 1 || ui == d as i32 - 2 || vi == 1 || vi == h as i32 - 2 || (d as i32 - 1 - ui) == vi * d as i32 / h.max(1) as i32,
                    (Style::Brick, Face::Top) => false,
                    (Style::Brick, Face::Left | Face::Right) => vi % 4 == 3 || (ui + if (vi / 4) % 2 == 0 { 0 } else { 3 }) % 6 == 0,
                };
            s.set_pixel(x, y, ink);
        }
    }
    Frame::new(s, 0, 0, w % 4 == 0 && d % 4 == 0)
}

/// A floor cell's picture: the cell's diamond, a dotted outline.
pub fn floor() -> Frame {
    let c = CELL as usize;
    let (pw, ph) = (2 * c, c);
    let mut s = Sprite::new(pw, ph);
    s.mask = Some(vec![0; s.stride() * ph]);
    for y in 0..ph {
        for x in 0..pw {
            // the top face of a c x c x 0 box: inside |x - c| / 2 + |y - c/2| <= c/2
            let (fx, fy) = (x as f32 + 0.5 - c as f32, y as f32 + 0.5 - c as f32 / 2.0);
            let inside = fx.abs() / 2.0 + fy.abs() <= c as f32 / 2.0;
            if !inside {
                continue;
            }
            s.set_opaque(x, y, true);
            let edge = fx.abs() / 2.0 + fy.abs() > c as f32 / 2.0 - 1.0;
            // only the two back edges (the front ones are the next cells')
            s.set_pixel(x, y, edge && fy < 0.0 && x % 2 == 0);
        }
    }
    Frame::new(s, 0, 0, true)
}

/// A wall piece `height` units high along x (the y = 0 side, `along_x`)
/// or along y (the x = 0 side), bricks with a cap; drawn from the cell's
/// corner with oy = -height.
pub fn wall(height: u8, along_x: bool) -> Frame {
    let c = CELL as usize;
    let hh = height as usize;
    let (pw, ph) = (c, hh + c / 2 + 1);
    let mut s = Sprite::new(pw, ph);
    s.mask = Some(vec![0; s.stride() * ph]);
    for u in 0..c {
        // the wall's bottom at v = u / 2 (along x) or (c - 1 - u) / 2
        let bottom = if along_x { u / 2 } else { (c - 1 - u) / 2 } + hh;
        for v in bottom.saturating_sub(hh)..=bottom.min(ph - 1) {
            s.set_opaque(u, v, true);
            let k = bottom - v; // height above the floor
            let ink = k == hh || k == hh - 1 || k == 0 || (k % 4 == 0) || ((u + if (k / 4) % 2 == 0 { 0 } else { 3 }) % 6 == 0 && k < hh - 1);
            s.set_pixel(u, v, ink);
        }
    }
    Frame::new(s, 0, -(height as i8), true)
}

/// A figure from an image: its picture drawn centred over a box of w x d
/// footprint, standing on its floor point.
pub fn figure(sprite: Sprite, w: u8, d: u8, h: u8) -> Frame {
    // the box's picture is (w + d) wide, (w + d) / 2 + h tall
    let bw = w as i32 + d as i32;
    let bh = (w as i32 + d as i32) / 2 + h as i32;
    let ox = (bw - sprite.width as i32) / 2;
    let oy = bh - sprite.height as i32 - ((w as i32 + d as i32) / 4 - 1).max(0);
    Frame::new(sprite, ox as i8, oy as i8, false)
}
