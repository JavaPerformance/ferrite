//! Numbers and units as the style guide writes them (UX.md §12.13): one
//! formatter per quantity, so "70,908 T", "41 %", "$8000", "3.2 KB" and
//! "×2" read the same in every tab.

use std::time::{SystemTime, UNIX_EPOCH};

/// "70,908": thousands with ",".
pub fn thousands(v: u64) -> String {
    crate::perf::thousands(v)
}

/// T-states: "70,908 T".
pub fn tstates(v: u64) -> String {
    format!("{} T", thousands(v))
}

/// A share in % with a space: whole numbers, one decimal under 10 %
/// ("41 %", "1.8 %", "0 %").
pub fn percent(v: f64) -> String {
    if v.abs() < 10.0 && v.fract().abs() > 1e-9 && v != 0.0 {
        format!("{v:.1} %")
    } else {
        format!("{v:.0} %")
    }
}

/// An address: "$8000".
pub fn addr(a: u16) -> String {
    format!("${a:04X}")
}

/// A byte or a port's low byte: "$FE".
pub fn byte(b: u8) -> String {
    format!("${b:02X}")
}

/// A size: "175 B", "3.2 KB", "48 KB", "1.5 MB" (1 KB = 1024 B; whole
/// numbers lose the ".0").
pub fn size(bytes: u64) -> String {
    let one = |v: f64, unit: &str| {
        if (v - v.round()).abs() < 0.05 { format!("{v:.0} {unit}") } else { format!("{v:.1} {unit}") }
    };
    match bytes {
        b if b < 1024 => format!("{b} B"),
        b if b < 1024 * 1024 => one(b as f64 / 1024.0, "KB"),
        b => one(b as f64 / (1024.0 * 1024.0), "MB"),
    }
}

/// A size given in MB (the rewind memory).
pub fn megabytes(mb: f64) -> String {
    if mb < 10.0 { format!("{mb:.1} MB") } else { format!("{mb:.0} MB") }
}

/// A duration: "18 ms" under a second, "4.6 s" under a minute, then
/// "0:44.9"-style minutes ("2:05.0").
pub fn duration(secs: f64) -> String {
    if secs < 1.0 {
        format!("{:.0} ms", secs * 1000.0)
    } else if secs < 60.0 {
        format!("{secs:.1} s")
    } else {
        let m = (secs / 60.0).floor();
        format!("{m:.0}:{:04.1}", secs - m * 60.0)
    }
}

/// A multiplier: "×2", "×94,000".
pub fn times(v: u64) -> String {
    format!("×{}", thousands(v))
}

/// A clock rate: "3.5 MHz", "224 MHz", "14.3 GHz" (the argument in MHz).
pub fn mhz(v: f32) -> String {
    if v >= 1000.0 {
        format!("{:.1} GHz", v / 1000.0)
    } else if v >= 100.0 {
        format!("{v:.0} MHz")
    } else {
        format!("{v:.1} MHz")
    }
}

/// A calendar date in UTC: "2026-12-07".
pub fn date(t: SystemTime) -> String {
    let days = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400) as i64;
    let (y, m, d) = civil(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since 1970-01-01 to (year, month, day) (H. Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_style_guide_examples() {
        assert_eq!(tstates(70_908), "70,908 T");
        assert_eq!(tstates(69_888), "69,888 T");
        assert_eq!(percent(41.0), "41 %");
        assert_eq!(percent(41.4), "41 %");
        assert_eq!(percent(1.8), "1.8 %");
        assert_eq!(percent(0.0), "0 %");
        assert_eq!(percent(100.0), "100 %");
        assert_eq!(addr(0x8000), "$8000");
        assert_eq!(addr(0x5c78), "$5C78");
        assert_eq!(byte(0xfe), "$FE");
        assert_eq!(size(175), "175 B");
        assert_eq!(size(3277), "3.2 KB");
        assert_eq!(size(48 * 1024), "48 KB");
        assert_eq!(size(3 * 1024 * 1024 / 2), "1.5 MB");
        assert_eq!(megabytes(3.25), "3.2 MB");
        assert_eq!(megabytes(512.0), "512 MB");
        assert_eq!(duration(0.018), "18 ms");
        assert_eq!(duration(4.6), "4.6 s");
        assert_eq!(duration(44.9 + 60.0), "1:44.9");
        assert_eq!(duration(125.0), "2:05.0");
        assert_eq!(times(2), "×2");
        assert_eq!(times(94_000), "×94,000");
        assert_eq!(mhz(3.5), "3.5 MHz");
        assert_eq!(mhz(224.0), "224 MHz");
        assert_eq!(mhz(14_300.0), "14.3 GHz");
    }

    #[test]
    fn dates() {
        assert_eq!(date(UNIX_EPOCH), "1970-01-01");
        assert_eq!(date(UNIX_EPOCH + Duration::from_secs(951_782_400)), "2000-02-29");
        // 2026-12-07 12:00 UTC.
        assert_eq!(date(UNIX_EPOCH + Duration::from_secs(1_796_644_800)), "2026-12-07");
    }
}
