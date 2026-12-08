//! Exact models of the Game Kit's pixel routines (games/kit/pixel.asm):
//! the same algorithms in the same integer arithmetic, so a buffer drawn
//! here equals the bytes the Z80 draws. Buffers are 6,144 bytes in the
//! Spectrum's screen layout (or a 4 KB shadow: thirds 0 and 1).
//!
//! * [`line`]: gx_line's Bresenham (drawn downwards, error from half the
//!   major delta).
//! * [`clip_line`]: gx_line_clip's Cohen-Sutherland with exact, rounded
//!   intersections against a view.
//! * [`view_spans`]: the byte runs gx_clear_view / gx_copy_view touch.
//! * [`flood`]: gx_flood's scanline fill with a bounded seed stack.

/// The byte offset of pixel row `y`'s first byte in the screen layout.
pub fn row(y: u8) -> usize {
    let y = y as usize;
    ((y & 0xC0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2)
}

/// The byte offset of pixel (x, y).
pub fn addr(x: u8, y: u8) -> usize {
    row(y) | (x as usize >> 3)
}

/// Pixel x's bit within its byte.
pub fn mask(x: u8) -> u8 {
    0x80 >> (x & 7)
}

/// gx_set_mode's modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Or,
    Xor,
    Clear,
}

/// Apply `mode` to pixel (x, y) of `buf` (rows beyond the buffer are
/// ignored).
pub fn put(buf: &mut [u8], x: u8, y: u8, mode: Mode) {
    let a = addr(x, y);
    if let Some(b) = buf.get_mut(a) {
        match mode {
            Mode::Or => *b |= mask(x),
            Mode::Xor => *b ^= mask(x),
            Mode::Clear => *b &= !mask(x),
        }
    }
}

/// Whether pixel (x, y) is set.
pub fn get(buf: &[u8], x: u8, y: u8) -> bool {
    buf.get(addr(x, y)).is_some_and(|b| b & mask(x) != 0)
}

/// The pixels gx_line draws from (x0, y0) to (x1, y1), in order.
pub fn line(mut x0: u8, mut y0: u8, mut x1: u8, mut y1: u8) -> Vec<(u8, u8)> {
    if y1 < y0 {
        (x0, y0, x1, y1) = (x1, y1, x0, y0);
    }
    let dy = (y1 - y0) as i32;
    let dx = x1 as i32 - x0 as i32;
    let sx = if dx < 0 { -1 } else { 1 };
    let adx = dx.abs();
    let (mut x, mut y) = (x0 as i32, y0 as i32);
    let mut out = Vec::with_capacity(adx.max(dy) as usize + 1);
    if adx >= dy {
        let mut err = adx / 2;
        for _ in 0..=adx {
            out.push((x as u8, y as u8));
            x += sx;
            err -= dy;
            if err < 0 {
                err += adx;
                y += 1;
            }
        }
    } else {
        let mut err = dy / 2;
        for _ in 0..=dy {
            out.push((x as u8, y as u8));
            y += 1;
            err -= adx;
            if err < 0 {
                err += dy;
                x += sx;
            }
        }
    }
    out
}

/// gx_line into `buf`.
pub fn draw_line(buf: &mut [u8], p: (u8, u8), q: (u8, u8), mode: Mode) {
    for (x, y) in line(p.0, p.1, q.0, q.1) {
        put(buf, x, y, mode);
    }
}

/// A view: x0, y0, x1, y1, inclusive (gx_view).
pub type View = [u8; 4];

/// Cohen-Sutherland outcode: 1 left, 2 right, 4 above, 8 below.
pub fn outcode(p: (i32, i32), v: View) -> u8 {
    let mut c = 0;
    if p.0 < v[0] as i32 {
        c |= 1;
    } else if p.0 > v[2] as i32 {
        c |= 2;
    }
    if p.1 < v[1] as i32 {
        c |= 4;
    } else if p.1 > v[3] as i32 {
        c |= 8;
    }
    c
}

/// Move end `e` (the original end; `d` = the other end minus it) onto
/// the boundary that code `c`'s lowest bit names: the other coordinate is
/// e's plus d_other * |limit - e_k| / |d_k|, the magnitude rounded half
/// up.
fn cut(e: (i32, i32), d: (i32, i32), c: u8, v: View) -> (i32, i32) {
    let (k, lim) = if c & 1 != 0 {
        (0, v[0])
    } else if c & 2 != 0 {
        (0, v[2])
    } else if c & 4 != 0 {
        (1, v[1])
    } else {
        (1, v[3])
    };
    let (ek, eo, dk, dov) = if k == 0 { (e.0, e.1, d.0, d.1) } else { (e.1, e.0, d.1, d.0) };
    let b = (lim as i64 - ek as i64).unsigned_abs();
    let (dk, dm) = (dk.unsigned_abs() as u64, dov.unsigned_abs() as u64);
    let q = ((dm * b + dk / 2) / dk) as i32;
    let o = if dov < 0 { eo - q } else { eo + q };
    if k == 0 { (lim as i32, o) } else { (o, lim as i32) }
}

/// gx_line_clip: the ends of the part of the line from p to q inside the
/// view, or None. Coordinates are i16. Each end outside is cut at most
/// four times (each cut from the original ends); one still outside then
/// means nothing is drawn.
pub fn clip_line(p: (i32, i32), q: (i32, i32), v: View) -> Option<((i32, i32), (i32, i32))> {
    let (cp, cq) = (outcode(p, v), outcode(q, v));
    if cp | cq == 0 {
        return Some((p, q));
    }
    if cp & cq != 0 {
        return None;
    }
    let d = (q.0 - p.0, q.1 - p.1);
    let mut a = p;
    let mut c = cp;
    let mut n = 0;
    while c != 0 {
        if n == 4 {
            return None;
        }
        a = cut(p, d, c, v);
        c = outcode(a, v);
        if c & cq != 0 {
            return None;
        }
        n += 1;
    }
    let mut b = q;
    let mut c = cq;
    let mut n = 0;
    while c != 0 {
        if n == 4 {
            return None;
        }
        b = cut(q, (-d.0, -d.1), c, v);
        c = outcode(b, v);
        n += 1;
    }
    Some((a, b))
}

/// gx_line_clip into `buf`: what it draws (the clipped line by gx_line).
pub fn draw_line_clip(buf: &mut [u8], p: (i32, i32), q: (i32, i32), v: View, mode: Mode) {
    if let Some((a, b)) = clip_line(p, q, v) {
        draw_line(buf, (a.0 as u8, a.1 as u8), (b.0 as u8, b.1 as u8), mode);
    }
}

/// The byte runs (offset, length) gx_clear_view and gx_copy_view touch:
/// every byte of the character rows that rows y0..y1 of the view meet.
/// A run of whole thirds is one span; a partial third is eight (one per
/// pixel line of its character rows).
pub fn view_spans(v: View) -> Vec<(usize, usize)> {
    let (r0, r1) = ((v[1] >> 3) as usize, (v[3] >> 3) as usize);
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut t = r0 >> 3;
    while t <= r1 >> 3 {
        let a = if t == r0 >> 3 { r0 & 7 } else { 0 };
        let b = if t == r1 >> 3 { r1 & 7 } else { 7 };
        if a == 0 && b == 7 {
            match out.last_mut() {
                Some(s) if s.0 + s.1 == t * 2048 && s.1 % 2048 == 0 => s.1 += 2048,
                _ => out.push((t * 2048, 2048)),
            }
        } else {
            for l in 0..8 {
                out.push((t * 2048 + l * 256 + a * 32, (b - a + 1) * 32));
            }
        }
        t += 1;
    }
    out
}

/// gx_clear_view: the view's character rows filled with `fill`.
pub fn clear_view(buf: &mut [u8], v: View, fill: u8) {
    for (o, n) in view_spans(v) {
        buf[o..o + n].fill(fill);
    }
}

/// gx_copy_view: the view's character rows copied from `src` to `dst`
/// (both in the screen layout).
pub fn copy_view(src: &[u8], dst: &mut [u8], v: View) {
    for (o, n) in view_spans(v) {
        dst[o..o + n].copy_from_slice(&src[o..o + n]);
    }
}

/// gx_flood: set the 4-connected region of clear pixels around (x, y)
/// within the view, by spans: pop a seed; if clear, extend it left and
/// right, set the span, then push the leftmost pixel of each clear run
/// in the rows above and below (above first, left to right). At most
/// `seeds` seeds wait; more are dropped (their parts may stay clear).
/// Returns the number of spans filled.
pub fn flood(buf: &mut [u8], v: View, x: u8, y: u8, seeds: usize) -> usize {
    let inside = |x: u8, y: u8| x >= v[0] && x <= v[2] && y >= v[1] && y <= v[3];
    if !inside(x, y) {
        return 0;
    }
    let mut stack = vec![(x, y)];
    let mut spans = 0;
    while let Some((x, y)) = stack.pop() {
        if get(buf, x, y) {
            continue;
        }
        let (mut l, mut r) = (x, x);
        while l > v[0] && !get(buf, l - 1, y) {
            l -= 1;
        }
        while r < v[2] && !get(buf, r + 1, y) {
            r += 1;
        }
        for x in l..=r {
            put(buf, x, y, Mode::Or);
        }
        spans += 1;
        let mut rows = Vec::new();
        if y > v[1] {
            rows.push(y - 1);
        }
        if y < v[3] {
            rows.push(y + 1);
        }
        for ny in rows {
            let mut x = l as u16;
            while x <= r as u16 {
                if !get(buf, x as u8, ny) {
                    if stack.len() < seeds {
                        stack.push((x as u8, ny));
                    }
                    while x <= r as u16 && !get(buf, x as u8, ny) {
                        x += 1;
                    }
                } else {
                    x += 1;
                }
            }
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_ends_lie_inside_and_near_the_line() {
        let mut r = 0x1234_5678u64;
        let mut next = |m: i32| {
            r ^= r << 13;
            r ^= r >> 7;
            r ^= r << 17;
            (r % (2 * m as u64)) as i32 - m
        };
        let v = [10, 20, 200, 150];
        for _ in 0..20_000 {
            let p = (next(32000), next(32000));
            let q = (next(400) + 100, next(400) + 90);
            if let Some((a, b)) = clip_line(p, q, v) {
                for e in [a, b] {
                    assert_eq!(outcode(e, v), 0, "{p:?} {q:?} -> {e:?}");
                    // Within a pixel of the exact line.
                    let (dx, dy) = ((q.0 - p.0) as f64, (q.1 - p.1) as f64);
                    let dist = ((e.0 - p.0) as f64 * dy - (e.1 - p.1) as f64 * dx).abs() / (dx * dx + dy * dy).sqrt();
                    assert!(dist <= 1.0, "{p:?} {q:?} -> {e:?}: {dist}");
                }
            }
        }
    }

    #[test]
    fn spans() {
        assert_eq!(view_spans([0, 0, 255, 127]), vec![(0, 4096)]);
        assert_eq!(view_spans([0, 0, 255, 191]), vec![(0, 6144)]);
        let s = view_spans([0, 8, 255, 191]);
        assert_eq!(s.len(), 9);
        assert_eq!(s[0], (32, 224));
        assert_eq!(s[8], (2048, 4096));
        let total: usize = view_spans([3, 13, 100, 70]).iter().map(|s| s.1).sum();
        assert_eq!(total, 8 * 32 * (70 / 8 - 13 / 8 + 1));
    }

    #[test]
    fn flood_fills_the_component() {
        let mut buf = vec![0u8; 6144];
        draw_line(&mut buf, (20, 20), (120, 20), Mode::Or);
        draw_line(&mut buf, (120, 20), (70, 100), Mode::Or);
        draw_line(&mut buf, (70, 100), (20, 20), Mode::Or);
        let v = [0, 0, 255, 191];
        flood(&mut buf, v, 70, 40, 64);
        assert!(get(&buf, 70, 60) && get(&buf, 40, 25) && !get(&buf, 10, 10) && !get(&buf, 200, 100));
    }
}
