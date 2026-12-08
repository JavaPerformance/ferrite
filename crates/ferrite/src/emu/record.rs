//! Recording the Spectrum's picture and sound: animated GIF, video through
//! an external ffmpeg, and WAV.
//!
//! The emulation thread hands every emulated frame (and its sound) to the
//! active recorders. Encoding happens on worker threads so a slow encoder
//! never stalls the emulation; GIF and video receive frames through bounded
//! queues (a full queue drops frames and says so at the end).

use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::thread::JoinHandle;

/// Reports from worker threads (shown as toasts).
pub type Notify = std::sync::Arc<dyn Fn(bool, String) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecKind {
    Gif,
    Video,
    Wav,
}

impl RecKind {
    pub fn label(self) -> &'static str {
        match self {
            RecKind::Gif => "GIF",
            RecKind::Video => "video",
            RecKind::Wav => "WAV",
        }
    }
}

/// A cropped frame: RGBA bytes, width, height.
struct Picture {
    rgba: Vec<u8>,
    w: u32,
    h: u32,
}

fn crop_rgba(px: &[u32], fb_w: u32, crop: [u32; 4]) -> Picture {
    let [cx, cy, cw, ch] = crop;
    let mut rgba = Vec::with_capacity((cw * ch * 4) as usize);
    for y in cy..cy + ch {
        let row = &px[(y * fb_w) as usize..][..fb_w as usize];
        for &p in &row[cx as usize..(cx + cw) as usize] {
            rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, 0xFF]);
        }
    }
    Picture { rgba, w: cw, h: ch }
}

// ---------------------------------------------------------------- WAV

pub struct WavWriter {
    out: BufWriter<File>,
    samples: u64,
    path: PathBuf,
}

impl WavWriter {
    pub fn create(path: &Path, rate: u32) -> std::io::Result<WavWriter> {
        let mut out = BufWriter::new(File::create(path)?);
        let byte_rate = rate * 4;
        out.write_all(b"RIFF\0\0\0\0WAVEfmt ")?;
        out.write_all(&16u32.to_le_bytes())?;
        out.write_all(&1u16.to_le_bytes())?; // PCM
        out.write_all(&2u16.to_le_bytes())?; // stereo
        out.write_all(&rate.to_le_bytes())?;
        out.write_all(&byte_rate.to_le_bytes())?;
        out.write_all(&4u16.to_le_bytes())?; // block align
        out.write_all(&16u16.to_le_bytes())?; // bits
        out.write_all(b"data\0\0\0\0")?;
        Ok(WavWriter { out, samples: 0, path: path.to_path_buf() })
    }

    /// Interleaved stereo f32.
    pub fn write(&mut self, samples: &[f32]) -> std::io::Result<()> {
        for s in samples {
            let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            self.out.write_all(&v.to_le_bytes())?;
        }
        self.samples += samples.len() as u64;
        Ok(())
    }

    pub fn finish(mut self) -> std::io::Result<PathBuf> {
        let data = (self.samples * 2).min(u32::MAX as u64 - 36) as u32;
        self.out.flush()?;
        let f = self.out.get_mut();
        f.seek(SeekFrom::Start(4))?;
        f.write_all(&(36 + data).to_le_bytes())?;
        f.seek(SeekFrom::Start(40))?;
        f.write_all(&data.to_le_bytes())?;
        f.flush()?;
        Ok(self.path)
    }
}

// ---------------------------------------------------------------- GIF

struct GifWorker {
    tx: Option<SyncSender<Picture>>,
    thread: Option<JoinHandle<()>>,
    dropped: u32,
}

fn gif_thread(path: PathBuf, delay: u16, rx: std::sync::mpsc::Receiver<Picture>, notify: Notify) {
    let result = (|| -> Result<u64, String> {
        let mut enc: Option<gif::Encoder<BufWriter<File>>> = None;
        let mut prev: Option<Picture> = None;
        // The last differing frame, held back until we know how long it stays.
        let mut pending: Option<(gif::Frame<'static>, u16)> = None;
        let mut frames = 0u64;
        let flush = |enc: &mut gif::Encoder<BufWriter<File>>, p: (gif::Frame<'static>, u16)| -> Result<(), String> {
            let (mut f, d) = p;
            f.delay = d;
            enc.write_frame(&f).map_err(|e| e.to_string())
        };
        for pic in rx {
            frames += 1;
            if enc.is_none() {
                let file = File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let mut e = gif::Encoder::new(BufWriter::new(file), pic.w as u16, pic.h as u16, &[])
                    .map_err(|e| e.to_string())?;
                e.set_repeat(gif::Repeat::Infinite).map_err(|e| e.to_string())?;
                enc = Some(e);
            }
            let e = enc.as_mut().unwrap();
            // Only the rectangle that changed since the previous frame.
            let rect = match &prev {
                Some(p) if p.w == pic.w && p.h == pic.h => changed_rect(&p.rgba, &pic.rgba, pic.w, pic.h),
                _ => Some((0, 0, pic.w, pic.h)),
            };
            match rect {
                None => {
                    if let Some((_, d)) = &mut pending {
                        *d = d.saturating_add(delay);
                    }
                }
                Some(r) => {
                    if let Some(p) = pending.take() {
                        flush(e, p)?;
                    }
                    pending = Some((indexed_frame(&pic, r), delay));
                }
            }
            prev = Some(pic);
        }
        if let (Some(e), Some(p)) = (enc.as_mut(), pending.take()) {
            flush(e, p)?;
        }
        if let Some(e) = enc {
            e.into_inner().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())?;
        }
        Ok(frames)
    })();
    match result {
        Ok(n) => notify(true, format!("GIF saved: {} ({n} frames)", path.display())),
        Err(e) => notify(false, format!("GIF recording failed: {e}")),
    }
}

/// Bounding box of the pixels that differ, or `None` if none do.
fn changed_rect(a: &[u8], b: &[u8], w: u32, h: u32) -> Option<(u32, u32, u32, u32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..h {
        let row = (y * w * 4) as usize..((y + 1) * w * 4) as usize;
        if a[row.clone()] == b[row.clone()] {
            continue;
        }
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            if a[i..i + 4] != b[i..i + 4] {
                x0 = x0.min(x);
                x1 = x1.max(x);
            }
        }
        y0 = y0.min(y);
        y1 = y1.max(y);
    }
    (x0 != u32::MAX).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

/// A palette-exact indexed frame of a rectangle (the Spectrum, even with
/// ULAplus, never shows more than 256 colours).
fn indexed_frame(pic: &Picture, (x, y, w, h): (u32, u32, u32, u32)) -> gif::Frame<'static> {
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut lookup = std::collections::HashMap::new();
    let mut indices = Vec::with_capacity((w * h) as usize);
    for yy in y..y + h {
        for xx in x..x + w {
            let i = ((yy * pic.w + xx) * 4) as usize;
            let c = [pic.rgba[i], pic.rgba[i + 1], pic.rgba[i + 2]];
            let idx = *lookup.entry(c).or_insert_with(|| {
                if palette.len() < 256 {
                    palette.push(c);
                    palette.len() - 1
                } else {
                    0
                }
            });
            indices.push(idx as u8);
        }
    }
    // GIF palettes have a power-of-two size of at least 2 entries.
    let size = palette.len().max(2).next_power_of_two();
    palette.resize(size, [0, 0, 0]);
    gif::Frame {
        left: x as u16,
        top: y as u16,
        width: w as u16,
        height: h as u16,
        palette: Some(palette.concat()),
        buffer: std::borrow::Cow::Owned(indices),
        dispose: gif::DisposalMethod::Keep,
        ..Default::default()
    }
}

// ---------------------------------------------------------------- video

struct VideoWorker {
    tx: Option<SyncSender<Picture>>,
    thread: Option<JoinHandle<()>>,
    wav: Option<WavWriter>,
    dropped: u32,
}

/// Is an ffmpeg on PATH?
pub fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn video_thread(
    out: PathBuf,
    tmp_video: PathBuf,
    tmp_audio: PathBuf,
    fps: f64,
    rx: std::sync::mpsc::Receiver<Picture>,
    finished_audio: std::sync::mpsc::Receiver<Option<PathBuf>>,
    notify: Notify,
) {
    let result = (|| -> Result<u64, String> {
        let mut child: Option<std::process::Child> = None;
        let mut frames = 0u64;
        let mut size = (0, 0);
        for pic in rx {
            if child.is_none() {
                size = (pic.w, pic.h);
                let c = Command::new("ffmpeg")
                    .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba"])
                    .args(["-s", &format!("{}x{}", pic.w, pic.h), "-framerate", &format!("{fps:.4}"), "-i", "-"])
                    // Double the pixels so 4:2:0 chroma does not smear single pixels.
                    .args(["-vf", "scale=iw*2:ih*2:flags=neighbor", "-c:v", "libx264", "-preset", "veryfast"])
                    .args(["-crf", "16", "-pix_fmt", "yuv420p"])
                    .arg(&tmp_video)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped())
                    .spawn()
                    .map_err(|e| format!("cannot start ffmpeg: {e}"))?;
                child = Some(c);
            }
            if (pic.w, pic.h) != size {
                continue; // The model changed size mid-recording: skip.
            }
            let stdin = child.as_mut().unwrap().stdin.as_mut().unwrap();
            stdin.write_all(&pic.rgba).map_err(|e| format!("ffmpeg stopped: {e}"))?;
            frames += 1;
        }
        let Some(mut c) = child else { return Err("no frames recorded".into()) };
        drop(c.stdin.take());
        let o = c.wait_with_output().map_err(|e| e.to_string())?;
        if !o.status.success() {
            return Err(format!("ffmpeg: {}", String::from_utf8_lossy(&o.stderr).trim()));
        }
        // Mux the sound (written by the emulation thread meanwhile).
        let audio = finished_audio.recv().ok().flatten();
        let mut mux = Command::new("ffmpeg");
        mux.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]).arg(&tmp_video);
        if let Some(a) = &audio {
            mux.arg("-i").arg(a).args(["-c:a", "aac", "-b:a", "192k", "-shortest"]);
        }
        mux.args(["-c:v", "copy"]).arg(&out);
        let o = mux.output().map_err(|e| format!("cannot start ffmpeg: {e}"))?;
        let _ = std::fs::remove_file(&tmp_video);
        if let Some(a) = &audio {
            let _ = std::fs::remove_file(a);
        }
        if !o.status.success() {
            return Err(format!("ffmpeg (mux): {}", String::from_utf8_lossy(&o.stderr).trim()));
        }
        Ok(frames)
    })();
    let _ = std::fs::remove_file(&tmp_audio);
    match result {
        Ok(n) => notify(true, format!("Video saved: {} ({n} frames)", out.display())),
        Err(e) => notify(false, format!("Video recording failed: {e}")),
    }
}

// ---------------------------------------------------------------- all

#[derive(Default)]
pub struct Recorders {
    /// Workers still finishing their files (joined at exit).
    finishing: Vec<JoinHandle<()>>,
    gif: Option<GifWorker>,
    gif_every: u32,
    video: Option<VideoWorker>,
    video_audio_done: Option<SyncSender<Option<PathBuf>>>,
    wav: Option<WavWriter>,
    frames: u64,
    pictures: u64,
}

impl Recorders {
    /// Frames recorded since the first recording started.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Wait for workers to finish writing their files.
    pub fn join(&mut self) {
        for t in self.finishing.drain(..) {
            let _ = t.join();
        }
    }

    pub fn active(&self) -> Vec<RecKind> {
        let mut v = Vec::new();
        if self.gif.is_some() {
            v.push(RecKind::Gif);
        }
        if self.video.is_some() {
            v.push(RecKind::Video);
        }
        if self.wav.is_some() {
            v.push(RecKind::Wav);
        }
        v
    }

    /// Frames must be drawn (not frame-skipped) while this is true.
    pub fn wants_frames(&self) -> bool {
        self.gif.is_some() || self.video.is_some()
    }

    pub fn start_gif(&mut self, path: PathBuf, every: u32, notify: Notify) {
        if self.active().is_empty() {
            self.frames = 0;
        }
        let (tx, rx) = sync_channel(256);
        let delay = 2 * every.max(1) as u16;
        let thread =
            std::thread::Builder::new().name("gif".into()).spawn(move || gif_thread(path, delay, rx, notify)).ok();
        self.gif = Some(GifWorker { tx: Some(tx), thread, dropped: 0 });
        self.gif_every = every.max(1);
    }

    pub fn start_video(&mut self, path: PathBuf, fps: f64, rate: u32, notify: Notify) -> Result<(), String> {
        if self.active().is_empty() {
            self.frames = 0;
        }
        if !ffmpeg_available() {
            return Err("ffmpeg was not found on PATH (install it to record video)".into());
        }
        let stem = path.with_extension("");
        let tmp_video = PathBuf::from(format!("{}.ferrite-tmp.mkv", stem.display()));
        let tmp_audio = PathBuf::from(format!("{}.ferrite-tmp.wav", stem.display()));
        let wav = WavWriter::create(&tmp_audio, rate).map_err(|e| format!("{}: {e}", tmp_audio.display()))?;
        let (tx, rx) = sync_channel(128);
        let (atx, arx) = sync_channel(1);
        let ta = tmp_audio.clone();
        let thread = std::thread::Builder::new()
            .name("video".into())
            .spawn(move || video_thread(path, tmp_video, ta, fps, rx, arx, notify))
            .map_err(|e| e.to_string())?;
        self.video = Some(VideoWorker { tx: Some(tx), thread: Some(thread), wav: Some(wav), dropped: 0 });
        self.video_audio_done = Some(atx);
        Ok(())
    }

    pub fn start_wav(&mut self, path: &Path, rate: u32) -> Result<(), String> {
        if self.active().is_empty() {
            self.frames = 0;
        }
        self.wav = Some(WavWriter::create(path, rate).map_err(|e| format!("{}: {e}", path.display()))?);
        Ok(())
    }

    /// Stop one recorder; returns a message for the user, if any.
    pub fn stop(&mut self, kind: RecKind) -> Option<String> {
        match kind {
            RecKind::Gif => {
                let mut g = self.gif.take()?;
                drop(g.tx.take());
                // The worker finishes the file and reports.
                self.finishing.extend(g.thread.take());
                (g.dropped > 0).then(|| format!("GIF: {} frames dropped (encoder too slow)", g.dropped))
            }
            RecKind::Video => {
                let mut v = self.video.take()?;
                drop(v.tx.take());
                let audio = v.wav.take().and_then(|w| w.finish().ok());
                if let Some(tx) = self.video_audio_done.take() {
                    let _ = tx.send(audio);
                }
                self.finishing.extend(v.thread.take());
                (v.dropped > 0).then(|| format!("Video: {} frames dropped (ffmpeg too slow)", v.dropped))
            }
            RecKind::Wav => {
                let w = self.wav.take()?;
                Some(match w.finish() {
                    Ok(p) => format!("WAV saved: {}", p.display()),
                    Err(e) => format!("WAV: {e}"),
                })
            }
        }
    }

    pub fn stop_all(&mut self) -> Vec<String> {
        [RecKind::Gif, RecKind::Video, RecKind::Wav].into_iter().filter_map(|k| self.stop(k)).collect()
    }

    /// An emulated frame: the framebuffer (`fb_w` wide) and the visible part.
    pub fn frame(&mut self, px: &[u32], fb_w: u32, crop: [u32; 4]) {
        self.pictures += 1;
        if let Some(g) = &mut self.gif
            && self.pictures.is_multiple_of(self.gif_every as u64)
            && let Some(tx) = &g.tx
            && let Err(TrySendError::Full(_)) = tx.try_send(crop_rgba(px, fb_w, crop))
        {
            g.dropped += 1;
        }
        if let Some(v) = &mut self.video
            && let Some(tx) = &v.tx
            && let Err(TrySendError::Full(_)) = tx.try_send(crop_rgba(px, fb_w, crop))
        {
            v.dropped += 1;
        }
    }

    /// The frame's sound (interleaved stereo f32); also counts the frame.
    pub fn audio(&mut self, samples: &[f32]) {
        self.frames += 1;
        if let Some(w) = &mut self.wav {
            let _ = w.write(samples);
        }
        if let Some(v) = &mut self.video
            && let Some(w) = &mut v.wav
        {
            let _ = w.write(samples);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_sizes() {
        let dir = std::env::temp_dir().join(format!("ferrite-wav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.wav");
        let mut w = WavWriter::create(&p, 48_000).unwrap();
        w.write(&[0.5, -0.5, 1.0, -1.0]).unwrap();
        w.finish().unwrap();
        let d = std::fs::read(&p).unwrap();
        assert_eq!(d.len(), 44 + 8);
        assert_eq!(&d[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(d[4..8].try_into().unwrap()), 36 + 8);
        assert_eq!(u32::from_le_bytes(d[40..44].try_into().unwrap()), 8);
        assert_eq!(i16::from_le_bytes([d[44], d[45]]), 16384);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn changed_rectangle() {
        let a = vec![0u8; 4 * 4 * 4];
        let mut b = a.clone();
        assert_eq!(changed_rect(&a, &b, 4, 4), None);
        b[((2 * 4 + 1) * 4) as usize] = 9;
        b[((3 * 4 + 2) * 4) as usize] = 9;
        assert_eq!(changed_rect(&a, &b, 4, 4), Some((1, 2, 2, 2)));
    }
}
