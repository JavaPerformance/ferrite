//! RZX input recordings (the format of the RZX Archive): a snapshot plus,
//! for every frame, the number of M1 cycles (opcode fetches, i.e. R
//! increments) the frame lasted and the values every IN instruction read.
//! Playing one back feeds the recorded port values to the CPU and ends each
//! frame (with its interrupt) after the recorded number of fetches.

/// One recorded frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    pub fetches: u16,
    pub inputs: Vec<u8>,
}

/// A snapshot (file extension, data) followed by recorded frames.
#[derive(Clone, Debug, Default)]
pub(crate) struct Segment {
    pub snapshot: Option<(String, Vec<u8>)>,
    pub initial_t: u32,
    pub frames: Vec<Frame>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Rzx {
    pub creator: String,
    pub segments: Vec<Segment>,
}

fn u16_at(d: &[u8], o: usize) -> Result<u16, String> {
    d.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(|| "truncated .rzx".into())
}

fn u32_at(d: &[u8], o: usize) -> Result<u32, String> {
    d.get(o..o + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| "truncated .rzx".into())
}

fn inflate(d: &[u8]) -> Result<Vec<u8>, String> {
    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(d, 256 << 20).map_err(|_| "corrupt compressed .rzx block".into())
}

pub(crate) fn parse(d: &[u8]) -> Result<Rzx, String> {
    if d.len() < 10 || &d[0..4] != b"RZX!" {
        return Err("not an .rzx file".into());
    }
    let mut rzx = Rzx::default();
    let mut pending_snapshot = None;
    let mut o = 10;
    while o + 5 <= d.len() {
        let id = d[o];
        let len = u32_at(d, o + 1)? as usize;
        if len < 5 || o + len > d.len() {
            return Err("truncated .rzx block".into());
        }
        let b = &d[o + 5..o + len];
        o += len;
        match id {
            0x10 => {
                let name = &b[..b.len().min(20)];
                let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
                rzx.creator = String::from_utf8_lossy(&name[..end]).trim().to_string();
            }
            0x30 => {
                let flags = u32_at(b, 0)?;
                if flags & 1 != 0 {
                    return Err(".rzx refers to an external snapshot file".into());
                }
                let ext_raw = b.get(4..8).ok_or("truncated .rzx snapshot")?;
                let end = ext_raw.iter().position(|&c| c == 0).unwrap_or(4);
                let ext = String::from_utf8_lossy(&ext_raw[..end]).to_ascii_lowercase();
                let data = if flags & 2 != 0 { inflate(&b[12..])? } else { b[12..].to_vec() };
                pending_snapshot = Some((ext, data));
            }
            0x80 => {
                let count = u32_at(b, 0)? as usize;
                let initial_t = u32_at(b, 5)?;
                let flags = u32_at(b, 9)?;
                if flags & 1 != 0 {
                    return Err("encrypted .rzx recordings are not supported".into());
                }
                let raw;
                let fd: &[u8] = if flags & 2 != 0 {
                    raw = inflate(&b[13..])?;
                    &raw
                } else {
                    &b[13..]
                };
                // Every frame takes at least 4 bytes: a count beyond that is
                // corrupt (and must not reserve memory before it is checked).
                if count > fd.len() / 4 {
                    return Err("truncated .rzx frame block".into());
                }
                let mut frames: Vec<Frame> = Vec::with_capacity(count);
                let mut p = 0;
                for _ in 0..count {
                    let fetches = u16_at(fd, p)?;
                    let n = u16_at(fd, p + 2)?;
                    p += 4;
                    let inputs = if n == 0xFFFF {
                        frames.last().map(|f| f.inputs.clone()).unwrap_or_default()
                    } else {
                        let v = fd.get(p..p + n as usize).ok_or("truncated .rzx frame")?.to_vec();
                        p += n as usize;
                        v
                    };
                    frames.push(Frame { fetches, inputs });
                }
                rzx.segments.push(Segment { snapshot: pending_snapshot.take(), initial_t, frames });
            }
            _ => {} // security information, signatures, unknown blocks
        }
    }
    if rzx.segments.is_empty() {
        return Err(".rzx has no input recording".into());
    }
    if rzx.segments[0].snapshot.is_none() {
        return Err(".rzx has no snapshot to start from".into());
    }
    Ok(rzx)
}

fn block(out: &mut Vec<u8>, id: u8, body: &[u8]) {
    out.push(id);
    out.extend_from_slice(&((body.len() + 5) as u32).to_le_bytes());
    out.extend_from_slice(body);
}

/// Write a recording: one or more segments, each starting from an .szx
/// snapshot (`snapshot.0` must be "szx").
pub(crate) fn write(segments: &[Segment]) -> Vec<u8> {
    let mut d = b"RZX!".to_vec();
    d.extend_from_slice(&[0, 13, 0, 0, 0, 0]);

    let mut creator = vec![0u8; 20];
    creator[..7].copy_from_slice(b"Ferrite");
    creator.extend_from_slice(&0u16.to_le_bytes());
    creator.extend_from_slice(&1u16.to_le_bytes());
    block(&mut d, 0x10, &creator);

    for seg in segments {
        if let Some((_, szx)) = &seg.snapshot {
            let mut snap = 2u32.to_le_bytes().to_vec(); // compressed
            snap.extend_from_slice(b"szx\0");
            snap.extend_from_slice(&(szx.len() as u32).to_le_bytes());
            snap.extend_from_slice(&miniz_oxide::deflate::compress_to_vec_zlib(szx, 6));
            block(&mut d, 0x30, &snap);
        }
        let mut raw = Vec::new();
        let mut prev: Option<&Vec<u8>> = None;
        for f in &seg.frames {
            raw.extend_from_slice(&f.fetches.to_le_bytes());
            if prev == Some(&f.inputs) && !f.inputs.is_empty() {
                raw.extend_from_slice(&0xFFFFu16.to_le_bytes());
            } else {
                raw.extend_from_slice(&(f.inputs.len() as u16).to_le_bytes());
                raw.extend_from_slice(&f.inputs);
            }
            prev = Some(&f.inputs);
        }
        let mut input = (seg.frames.len() as u32).to_le_bytes().to_vec();
        input.push(0);
        input.extend_from_slice(&seg.initial_t.to_le_bytes());
        input.extend_from_slice(&2u32.to_le_bytes()); // compressed
        input.extend_from_slice(&miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6));
        block(&mut d, 0x80, &input);
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Security review: a 0x80 block claiming 0xFFFFFFFF frames reserved
    /// 137 GB up front and aborted the process (an abort, not a panic).
    #[test]
    fn huge_frame_counts_are_rejected_before_allocating() {
        let mut d = b"RZX!".to_vec();
        d.extend([0, 13, 0, 0, 0, 0]); // version 0.13, flags
        let mut blk = vec![0x80];
        let body: Vec<u8> = [&0xFFFF_FFFFu32.to_le_bytes()[..], &[0], &0u32.to_le_bytes(), &0u32.to_le_bytes(), &[1, 0, 0, 0]].concat();
        blk.extend(((5 + body.len()) as u32).to_le_bytes());
        blk.extend(&body);
        d.extend(blk);
        assert_eq!(parse(&d).err().as_deref(), Some("truncated .rzx frame block"));
    }
}
