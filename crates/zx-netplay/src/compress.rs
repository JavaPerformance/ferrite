//! A small LZ77 compressor (LZ4-like token format) for the state transfer.
//!
//! Spectrum memory is full of empty areas and repeated patterns: a 48K
//! state typically shrinks 3-10x, which matters on a slow uplink. Written
//! here rather than pulling in a compression crate.
//!
//! Format: a sequence of tokens. Token byte = literal count (high nibble)
//! and match length - 4 (low nibble); a nibble of 15 continues in following
//! bytes (each 255 = add 255 and continue). Then the literals, then (unless
//! the input ends right after the literals) a 16-bit little-endian offset
//! back into the output and the match-length continuation bytes.

const MIN_MATCH: usize = 4;
const HASH_BITS: u32 = 14;

fn hash(v: u32) -> usize {
    (v.wrapping_mul(2_654_435_761) >> (32 - HASH_BITS)) as usize
}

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

pub fn compress(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 2 + 16);
    let mut table = vec![usize::MAX; 1 << HASH_BITS];
    let n = data.len();
    let mut anchor = 0;
    let mut i = 0;
    while i + MIN_MATCH <= n {
        let v = read32(data, i);
        let h = hash(v);
        let cand = table[h];
        table[h] = i;
        if cand != usize::MAX && i - cand <= 0xFFFF && read32(data, cand) == v {
            let mut len = MIN_MATCH;
            while i + len < n && data[cand + len] == data[i + len] {
                len += 1;
            }
            emit(&mut out, &data[anchor..i], Some((i - cand, len)));
            // Remember a position inside the match too (cheap, helps
            // repeated structures).
            if len > 8 && i + len - 4 + MIN_MATCH <= n {
                let p = i + len - 4;
                table[hash(read32(data, p))] = p;
            }
            i += len;
            anchor = i;
        } else {
            i += 1;
        }
    }
    emit(&mut out, &data[anchor..], None);
    out
}

fn emit(out: &mut Vec<u8>, literals: &[u8], m: Option<(usize, usize)>) {
    let lit = literals.len();
    let ml = m.map_or(0, |(_, len)| len - MIN_MATCH);
    out.push(((lit.min(15) as u8) << 4) | ml.min(15) as u8);
    if lit >= 15 {
        put_len(out, lit - 15);
    }
    out.extend_from_slice(literals);
    if let Some((offset, _)) = m {
        out.extend_from_slice(&(offset as u16).to_le_bytes());
        if ml >= 15 {
            put_len(out, ml - 15);
        }
    }
}

/// Decompress, refusing to produce more than `max` bytes.
pub fn decompress(data: &[u8], max: usize) -> Result<Vec<u8>, &'static str> {
    let mut out: Vec<u8> = Vec::with_capacity(max.min(1 << 20));
    let mut i = 0;
    let get = |i: &mut usize| -> Result<u8, &'static str> {
        let b = *data.get(*i).ok_or("truncated")?;
        *i += 1;
        Ok(b)
    };
    let get_len = |i: &mut usize, mut n: usize| -> Result<usize, &'static str> {
        loop {
            let b = get(i)?;
            n += b as usize;
            if b != 255 {
                return Ok(n);
            }
        }
    };
    while i < data.len() {
        let token = get(&mut i)?;
        let mut lit = (token >> 4) as usize;
        if lit == 15 {
            lit = get_len(&mut i, lit)?;
        }
        let lits = data.get(i..i + lit).ok_or("truncated")?;
        if out.len() + lit > max {
            return Err("too large");
        }
        out.extend_from_slice(lits);
        i += lit;
        if i == data.len() {
            break;
        }
        let offset = u16::from_le_bytes([get(&mut i)?, get(&mut i)?]) as usize;
        let mut len = (token & 15) as usize;
        if len == 15 {
            len = get_len(&mut i, len)?;
        }
        len += MIN_MATCH;
        if offset == 0 || offset > out.len() {
            return Err("bad offset");
        }
        if out.len() + len > max {
            return Err("too large");
        }
        let start = out.len() - offset;
        for k in 0..len {
            let b = out[start + k];
            out.push(b);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let mut seed = 12345u64;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut cases: Vec<Vec<u8>> = vec![vec![], vec![1], vec![1, 2, 3], vec![0; 5], vec![7; 100_000]];
        let noise: Vec<u8> = (0..70_000).map(|_| rnd() as u8).collect();
        cases.push(noise.clone());
        let mut mixed = Vec::new();
        for k in 0..2000 {
            match rnd() % 4 {
                0 => mixed.extend(std::iter::repeat_n((k % 256) as u8, (rnd() % 300) as usize)),
                1 => mixed.extend((0..rnd() % 40).map(|_| rnd() as u8)),
                _ => {
                    let a = (rnd() as usize) % noise.len().saturating_sub(500);
                    mixed.extend_from_slice(&noise[a..a + (rnd() % 400) as usize]);
                }
            }
        }
        cases.push(mixed);
        let m = zx::Machine::new(zx::Model::Spectrum128k);
        cases.push(m.save_state());
        for c in &cases {
            let z = compress(c);
            assert_eq!(&decompress(&z, c.len()).unwrap(), c, "len {}", c.len());
            if !c.is_empty() {
                assert!(decompress(&z, c.len() - 1).is_err());
            }
        }
        // Garbage must not panic.
        for _ in 0..2000 {
            let g: Vec<u8> = (0..rnd() % 64).map(|_| rnd() as u8).collect();
            let _ = decompress(&g, 1 << 16);
        }
    }
}
