//! Small helpers: numbers as people and editors write them, memory
//! references, base64 (readMemory/writeMemory).

/// A number: `42`, `-3`, `$2A`, `0x2A`, `#2A`, `2Ah`, `%101010`,
/// `0b101010`, `'A'`.
pub fn parse_number(s: &str) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r.trim_start()),
        None => (false, s),
    };
    let v = if let Some(h) = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .or_else(|| s.strip_prefix('$'))
        .or_else(|| s.strip_prefix('#'))
    {
        i64::from_str_radix(h, 16).ok()?
    } else if let Some(b) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")).or_else(|| s.strip_prefix('%')) {
        i64::from_str_radix(b, 2).ok()?
    } else if let Some(h) = s.strip_suffix('h').or_else(|| s.strip_suffix('H'))
        && h.starts_with(|c: char| c.is_ascii_digit())
    {
        i64::from_str_radix(h, 16).ok()?
    } else if s.len() == 3 && s.starts_with('\'') && s.ends_with('\'') {
        s.as_bytes()[1] as i64
    } else if s.eq_ignore_ascii_case("true") {
        1
    } else if s.eq_ignore_ascii_case("false") {
        0
    } else {
        s.parse::<i64>().ok()?
    };
    Some(if neg { -v } else { v })
}

/// A memory reference (`0x8000`, `$8000`, `32768`) to an address.
pub fn parse_address(s: &str) -> Option<u16> {
    let v = parse_number(s)?;
    (0..=0xFFFF).contains(&v).then_some(v as u16)
}

/// The memory reference of an address, as this adapter writes them.
pub fn mem_ref(a: u16) -> String {
    format!("0x{a:04X}")
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(B64[(n >> 18) as usize & 63] as char);
        s.push(B64[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    s
}

pub fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0;
    for ch in s.bytes() {
        let v = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err(format!("not base64: '{}'", ch as char)),
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_base64() {
        for (s, v) in [
            ("42", 42),
            ("-3", -3),
            ("$2A", 42),
            ("0x2a", 42),
            ("#2A", 42),
            ("2Ah", 42),
            ("%101", 5),
            ("0b11", 3),
            ("'A'", 65),
        ] {
            assert_eq!(parse_number(s), Some(v), "{s}");
        }
        assert_eq!(parse_number("hl"), None);
        assert_eq!(parse_address("0x10000"), None);
        for data in [&b""[..], b"f", b"fo", b"foo", b"foob", b"fooba", b"foobar", &[0, 255, 128, 7]] {
            let e = base64_encode(data);
            assert_eq!(base64_decode(&e).unwrap(), data, "{e}");
        }
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
    }
}
