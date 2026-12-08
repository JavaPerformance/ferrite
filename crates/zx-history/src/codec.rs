//! Keyframe compression: a XOR delta against the previous keyframe, coded
//! as runs (equal stretches are skipped eight bytes at a time), then a
//! small LZ77 pass (LZ4-like tokens). Both are fast enough to run once a
//! second on the emulation thread without being noticed: a 128K state is
//! about 130 KB, of which a second of play changes a few kilobytes.

/// A 64-bit hash of a state (frame hashes, replay file checks). Stable
/// across platforms: words are read little-endian. Four independent lanes
/// over 32-byte blocks (about 8 GB/s), folded together at the end.
pub fn hash64(data: &[u8]) -> u64 {
    const K: u64 = 0x9E37_79B9_7F4A_7C15;
    let seed = 0x2545_F491_4F6C_DD1D ^ (data.len() as u64).wrapping_mul(K);
    let mut lanes = [seed, seed ^ 0x6A09_E667_F3BC_C908, seed ^ 0xBB67_AE85_84CA_A73B, seed ^ 0x3C6E_F372_FE94_F82B];
    let mut blocks = data.chunks_exact(32);
    for c in &mut blocks {
        for (j, lane) in lanes.iter_mut().enumerate() {
            let v = u64::from_le_bytes(c[j * 8..j * 8 + 8].try_into().unwrap());
            *lane = (*lane ^ v).wrapping_mul(K).rotate_left(31);
        }
    }
    let mut h = lanes[0] ^ lanes[1].rotate_left(17) ^ lanes[2].rotate_left(29) ^ lanes[3].rotate_left(43);
    for &b in blocks.remainder() {
        h = (h ^ b as u64).wrapping_mul(K).rotate_left(31);
    }
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^ (h >> 32)
}

pub(crate) fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

pub(crate) fn get_varint(data: &[u8], pos: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    let mut shift = 0;
    loop {
        let b = *data.get(*pos)?;
        *pos += 1;
        if shift > 63 {
            return None;
        }
        v |= ((b & 0x7F) as u64) << shift;
        if b & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
    }
}

/// `new` against `base` (same length) as (skip, count, XOR bytes)*.
pub fn xor_delta(base: &[u8], new: &[u8]) -> Vec<u8> {
    debug_assert_eq!(base.len(), new.len());
    let n = new.len().min(base.len());
    let mut out = Vec::new();
    let mut i = 0;
    let mut last = 0;
    while i < n {
        // Skip equal bytes, 64 then 8 at a time.
        while i + 64 <= n && base[i..i + 64] == new[i..i + 64] {
            i += 64;
        }
        while i + 8 <= n && base[i..i + 8] == new[i..i + 8] {
            i += 8;
        }
        while i < n && base[i] == new[i] {
            i += 1;
        }
        if i >= n {
            break;
        }
        let start = i;
        // A run of differences ends at 8 equal bytes in a row.
        let mut same = 0;
        while i < n && same < 8 {
            if base[i] == new[i] {
                same += 1;
            } else {
                same = 0;
            }
            i += 1;
        }
        let end = i - same;
        put_varint(&mut out, (start - last) as u64);
        put_varint(&mut out, (end - start) as u64);
        out.extend(new[start..end].iter().zip(&base[start..end]).map(|(a, b)| a ^ b));
        last = end;
    }
    out
}

/// Apply a [`xor_delta`] to `state` (in place).
pub fn apply_xor_delta(state: &mut [u8], delta: &[u8]) -> Result<(), String> {
    let mut pos = 0;
    let mut at = 0usize;
    while pos < delta.len() {
        let skip = get_varint(delta, &mut pos).ok_or("bad delta")? as usize;
        let len = get_varint(delta, &mut pos).ok_or("bad delta")? as usize;
        at += skip;
        let lits = delta.get(pos..pos + len).ok_or("bad delta")?;
        let dst = state.get_mut(at..at + len).ok_or("delta past the end of the state")?;
        for (d, l) in dst.iter_mut().zip(lits) {
            *d ^= l;
        }
        pos += len;
        at += len;
    }
    Ok(())
}

const MIN_MATCH: usize = 4;
const HASH_BITS: u32 = 13;

fn read32(d: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]])
}

fn put_len(out: &mut Vec<u8>, mut n: usize) {
    while n >= 255 {
        out.push(255);
        n -= 255;
    }
    out.push(n as u8);
}

fn emit(out: &mut Vec<u8>, lits: &[u8], m: Option<(usize, usize)>) {
    let ln = lits.len();
    let ml = m.map_or(0, |(_, l)| l - MIN_MATCH);
    out.push(((ln.min(15) as u8) << 4) | ml.min(15) as u8);
    if ln >= 15 {
        put_len(out, ln - 15);
    }
    out.extend_from_slice(lits);
    if let Some((off, _)) = m {
        out.extend_from_slice(&(off as u16).to_le_bytes());
        if ml >= 15 {
            put_len(out, ml - 15);
        }
    }
}

/// LZ77 with LZ4-like tokens: (literal count, match length - 4) nibbles,
/// extra length bytes, literals, a 16-bit offset. Prefixed by the
/// uncompressed length (varint).
pub fn lz_compress(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 3 + 16);
    put_varint(&mut out, data.len() as u64);
    let mut table = vec![u32::MAX; 1 << HASH_BITS];
    let n = data.len();
    let mut anchor = 0;
    let mut i = 0;
    while i + MIN_MATCH <= n {
        let v = read32(data, i);
        let h = (v.wrapping_mul(2_654_435_761) >> (32 - HASH_BITS)) as usize;
        let cand = table[h] as usize;
        table[h] = i as u32;
        if cand != u32::MAX as usize && i - cand <= 0xFFFF && read32(data, cand) == v {
            let mut len = MIN_MATCH;
            while i + len < n && data[cand + len] == data[i + len] {
                len += 1;
            }
            emit(&mut out, &data[anchor..i], Some((i - cand, len)));
            i += len;
            anchor = i;
        } else {
            i += 1;
        }
    }
    emit(&mut out, &data[anchor..], None);
    out
}

fn get_len(d: &[u8], p: &mut usize, mut n: usize) -> Option<usize> {
    loop {
        let b = *d.get(*p)?;
        *p += 1;
        n += b as usize;
        if b != 255 {
            return Some(n);
        }
    }
}

pub fn lz_decompress(d: &[u8]) -> Result<Vec<u8>, String> {
    let err = || "corrupt compressed data".to_string();
    let mut p = 0;
    let total = get_varint(d, &mut p).ok_or_else(err)? as usize;
    if total > 64 << 20 {
        return Err(err());
    }
    let mut out = Vec::with_capacity(total);
    while p < d.len() {
        let token = d[p];
        p += 1;
        let mut ln = (token >> 4) as usize;
        if ln == 15 {
            ln = get_len(d, &mut p, 15).ok_or_else(err)?;
        }
        out.extend_from_slice(d.get(p..p + ln).ok_or_else(err)?);
        p += ln;
        if p >= d.len() {
            break;
        }
        let off = u16::from_le_bytes([d[p], *d.get(p + 1).ok_or_else(err)?]) as usize;
        p += 2;
        let mut ml = (token & 15) as usize;
        if ml == 15 {
            ml = get_len(d, &mut p, 15).ok_or_else(err)?;
        }
        ml += MIN_MATCH;
        if off == 0 || off > out.len() || out.len() + ml > total {
            return Err(err());
        }
        let start = out.len() - off;
        for k in 0..ml {
            let b = out[start + k];
            out.push(b);
        }
    }
    if out.len() != total {
        return Err(err());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(seed: u32) -> Vec<u8> {
        let mut s = vec![0u8; 49_000];
        let mut x = 12345u32;
        for (i, b) in s.iter_mut().enumerate() {
            if i % 7 == 0 {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            }
            *b = if i < 20_000 { (x >> 16) as u8 } else { 0 };
        }
        for k in 0..300 {
            s[(k * 97 + seed as usize * 13) % 49_000] ^= seed as u8 | 1;
        }
        s
    }

    #[test]
    fn delta_and_lz_round_trip() {
        let a = state(1);
        let b = state(2);
        let d = xor_delta(&a, &b);
        assert!(d.len() < 4000, "{}", d.len());
        let mut c = a.clone();
        apply_xor_delta(&mut c, &d).unwrap();
        assert_eq!(c, b);
        assert!(xor_delta(&a, &a).is_empty());
        for data in [a.clone(), b.clone(), d.clone(), Vec::new(), vec![7; 3], vec![0; 100_000]] {
            let z = lz_compress(&data);
            assert_eq!(lz_decompress(&z).unwrap(), data);
        }
        assert!(lz_compress(&vec![0; 100_000]).len() < 600);
        // Edges: a difference in the last byte, in the first.
        let mut e = a.clone();
        let last = e.len() - 1;
        e[last] ^= 1;
        e[0] ^= 1;
        let mut f = a.clone();
        apply_xor_delta(&mut f, &xor_delta(&a, &e)).unwrap();
        assert_eq!(f, e);
    }

    #[test]
    fn hash_is_stable_and_sensitive() {
        let a = state(1);
        let mut b = a.clone();
        assert_eq!(hash64(&a), hash64(&b));
        b[1234] ^= 0x10;
        assert_ne!(hash64(&a), hash64(&b));
        assert_eq!(hash64(b"Ferrite"), hash64(b"Ferrite"));
    }
}
