//! The music studio's analysis views (U6.1), computed from audio buffers
//! (a machine run's, see [`crate::studio`]): the spectrum (a Hann-windowed
//! FFT, written here), the spectrogram (its columns over time) and the
//! AY's hardware envelope shapes.

/// Left and right summed to mono (halved).
pub fn mono(stereo: &[f32]) -> Vec<f32> {
    stereo.chunks(2).map(|p| 0.5 * (p[0] + p.get(1).copied().unwrap_or(p[0]))).collect()
}

/// In-place radix-2 FFT of `re` + i`im` (length a power of two).
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
        }
        len <<= 1;
    }
}

/// Magnitudes in dB (full-scale sine = 0 dB, floor -120) of `n` samples
/// from `start` (a power of two; zero-padded past the end): `n / 2` bins,
/// bin `k` at `k * rate / n` Hz.
pub fn spectrum(mono: &[f32], start: usize, n: usize) -> Vec<f32> {
    let n = n.next_power_of_two().max(2);
    let mut re = vec![0.0f64; n];
    let mut im = vec![0.0f64; n];
    for (i, r) in re.iter_mut().enumerate() {
        let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64).cos();
        *r = mono.get(start + i).copied().unwrap_or(0.0) as f64 * w;
    }
    fft(&mut re, &mut im);
    // Hann window gain 0.5; a sine of amplitude 1 gives n/4.
    (0..n / 2)
        .map(|k| {
            let mag = (re[k] * re[k] + im[k] * im[k]).sqrt() / (n as f64 / 4.0);
            (20.0 * mag.max(1e-6).log10()) as f32
        })
        .collect()
}

/// The strongest bin's frequency in `lo..hi` Hz.
pub fn peak_hz(bins: &[f32], rate: u32, lo: f64, hi: f64) -> f64 {
    let n = bins.len() * 2;
    let hz = |k: usize| k as f64 * rate as f64 / n as f64;
    let k = (1..bins.len())
        .filter(|&k| hz(k) >= lo && hz(k) <= hi)
        .max_by(|&a, &b| bins[a].total_cmp(&bins[b]))
        .unwrap_or(0);
    // Parabolic interpolation between the neighbours.
    if k > 0 && k + 1 < bins.len() {
        let (a, b, c) = (bins[k - 1] as f64, bins[k] as f64, bins[k + 1] as f64);
        let d = a - 2.0 * b + c;
        let off = if d.abs() > 1e-9 { 0.5 * (a - c) / d } else { 0.0 };
        return hz(k) + off * rate as f64 / n as f64;
    }
    hz(k)
}

/// Spectrogram columns: a spectrum of `n` samples every `hop` samples.
pub fn spectrogram(mono: &[f32], n: usize, hop: usize) -> Vec<Vec<f32>> {
    let hop = hop.max(1);
    (0..mono.len().saturating_sub(n / 2)).step_by(hop).map(|s| spectrum(mono, s, n)).collect()
}

/// The hardware envelope's level (0-31) for shape `shape` (R13, 0-15),
/// 32 steps a period, over `periods` periods: what the envelope view
/// draws.
pub fn envelope_levels(shape: u8, periods: usize) -> Vec<u8> {
    let cont = shape & 8 != 0;
    let mut att = shape & 4 != 0;
    let alt = shape & 2 != 0;
    let hold = shape & 1 != 0;
    let mut out = Vec::with_capacity(32 * periods);
    let mut holding: Option<u8> = None;
    for _ in 0..periods {
        for s in 0..32u8 {
            out.push(holding.unwrap_or(if att { s } else { 31 - s }));
        }
        if holding.is_none() {
            if !cont {
                holding = Some(0);
            } else if hold {
                let last = if att { 31 } else { 0 };
                holding = Some(if alt { 31 - last } else { last });
            } else if alt {
                att = !att;
            }
        }
    }
    out
}

/// Envelope shape as the trackers draw it (`\___`, `/\/\`...).
pub fn envelope_glyph(shape: u8) -> String {
    let l = envelope_levels(shape, 4);
    (0..4)
        .map(|p| {
            let (a, b) = (l[p * 32], l[p * 32 + 31]);
            match (a, b) {
                (0, 31) => '/',
                (31, 0) => '\\',
                (0, 0) => '_',
                _ => '‾',
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sine_peaks_at_its_frequency() {
        let rate = 48_000;
        let s: Vec<f32> = (0..8192).map(|i| (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / rate as f32).sin()).collect();
        let b = spectrum(&s, 0, 4096);
        let f = peak_hz(&b, rate, 20.0, 20_000.0);
        assert!((f - 1000.0).abs() < 3.0, "{f}");
        let top = b.iter().cloned().fold(f32::MIN, f32::max);
        assert!(top.abs() < 1.0, "full scale sine near 0 dB: {top}");
        assert_eq!(spectrogram(&s, 1024, 512).len(), 15);
    }

    #[test]
    fn envelope_shapes() {
        let g: Vec<String> = (0..16).map(envelope_glyph).collect();
        assert_eq!(g[0], "\\___");
        assert_eq!(g[4], "/___");
        assert_eq!(g[8], "\\\\\\\\");
        assert_eq!(g[9], "\\___");
        assert_eq!(g[10], "\\/\\/");
        assert_eq!(g[11], "\\‾‾‾");
        assert_eq!(g[12], "////");
        assert_eq!(g[13], "/‾‾‾");
        assert_eq!(g[14], "/\\/\\");
        assert_eq!(g[15], "/___");
    }
}
