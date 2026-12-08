//! Sound output through cpal.
//!
//! The emulation thread pushes interleaved stereo `f32` into a lock-free ring;
//! the device callback pulls from it, converts to the device's sample format
//! and channel layout and applies the master volume. On an underrun the
//! callback fades the last sample out (no click) and then waits until the
//! ring holds a comfortable amount again before fading back in, so a slow
//! producer causes one clean gap instead of a crackle loop.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::ring::{self, Consumer, Producer};

/// Samples over which the output fades in or out around gaps.
const RAMP: usize = 96;

/// Counters shared between the callback and the rest of the program.
pub struct AudioStats {
    pub underruns: AtomicU64,
    pub callbacks: AtomicU64,
    /// Sample frames the device took in the last callback.
    pub last_frames: AtomicU32,
    /// When the last callback ran (ns since `epoch`).
    pub last_callback_ns: AtomicU64,
    /// Predicted delay from the callback to the DAC, microseconds.
    pub device_latency_us: AtomicU32,
    /// Master volume as f32 bits.
    pub volume: AtomicU32,
    /// Sample frames the ring must hold before playback resumes after an underrun.
    pub resume_frames: AtomicU32,
    /// The callback is waiting for data (initially, and after an underrun).
    pub starved: AtomicBool,
    /// The stream reported an error (device lost).
    pub failed: AtomicBool,
    /// The emulation is deliberately not producing sound (paused, stopped,
    /// fast-forwarding): running dry then is not an underrun.
    pub idle: AtomicBool,
    pub epoch: Instant,
}

impl AudioStats {
    fn new(volume: f32) -> Self {
        AudioStats {
            underruns: AtomicU64::new(0),
            callbacks: AtomicU64::new(0),
            last_frames: AtomicU32::new(0),
            last_callback_ns: AtomicU64::new(0),
            device_latency_us: AtomicU32::new(0),
            volume: AtomicU32::new(volume.to_bits()),
            resume_frames: AtomicU32::new(1024),
            starved: AtomicBool::new(true),
            failed: AtomicBool::new(false),
            idle: AtomicBool::new(false),
            epoch: Instant::now(),
        }
    }

    pub fn set_volume(&self, v: f32) {
        self.volume.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
}

/// The producer end handed to the emulation thread.
pub struct AudioSink {
    pub producer: Producer,
    pub stats: Arc<AudioStats>,
    /// Device sample rate (frames per second).
    pub rate: u32,
}

impl AudioSink {
    /// Stereo frames waiting in the ring.
    pub fn queued_frames(&self) -> usize {
        self.producer.len() / 2
    }
}

/// Keeps the stream alive (cpal streams must stay on the thread that made them).
pub struct AudioOutput {
    _stream: cpal::Stream,
    pub stats: Arc<AudioStats>,
    pub description: String,
    /// A second input mixed over the emulator's sound (music studio and
    /// effect previews): interleaved stereo at `rate`.
    pub preview: Preview,
}

/// The preview input: whoever holds the lock may push.
#[derive(Clone)]
pub struct Preview {
    pub producer: Arc<Mutex<Producer>>,
    pub rate: u32,
}

impl Preview {
    /// Stereo frames waiting.
    pub fn queued_frames(&self) -> usize {
        self.producer.lock().map(|p| p.len() / 2).unwrap_or(0)
    }

    /// Push what fits; returns the samples taken.
    pub fn push(&self, samples: &[f32]) -> usize {
        self.producer.lock().map(|mut p| p.push_slice(samples)).unwrap_or(0)
    }
}

/// Open the default output device.
pub fn open(volume: f32) -> Result<(AudioOutput, AudioSink), String> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("no audio output device")?;
    let name = device.description().map(|d| d.to_string()).unwrap_or_else(|_| "unknown device".into());
    let supported = device.default_output_config().map_err(|e| format!("{name}: {e}"))?;
    let rate = supported.sample_rate();
    let channels = supported.channels().max(1);
    let format = supported.sample_format();

    // About 10 ms device buffers when the device lets us choose.
    let buffer_size = match supported.buffer_size() {
        cpal::SupportedBufferSize::Range { min, max } => {
            let want = (rate / 100).next_power_of_two() / 2;
            cpal::BufferSize::Fixed(want.clamp(*min, *max))
        }
        cpal::SupportedBufferSize::Unknown => cpal::BufferSize::Default,
    };

    let stats = Arc::new(AudioStats::new(volume));
    // One second of stereo is far more than the pacing ever queues.
    let capacity = rate as usize * 2;

    let mut last_err = String::new();
    for buffer_size in [buffer_size, cpal::BufferSize::Default] {
        let (producer, consumer) = ring::ring(capacity);
        let (preview_producer, preview) = ring::ring(capacity);
        let config = cpal::StreamConfig { channels, sample_rate: rate, buffer_size };
        let ins = Inputs { main: consumer, preview };
        let result = match format {
            cpal::SampleFormat::F32 => build::<f32>(&device, &config, ins, stats.clone()),
            cpal::SampleFormat::F64 => build::<f64>(&device, &config, ins, stats.clone()),
            cpal::SampleFormat::I16 => build::<i16>(&device, &config, ins, stats.clone()),
            cpal::SampleFormat::U16 => build::<u16>(&device, &config, ins, stats.clone()),
            cpal::SampleFormat::I32 => build::<i32>(&device, &config, ins, stats.clone()),
            cpal::SampleFormat::U32 => build::<u32>(&device, &config, ins, stats.clone()),
            cpal::SampleFormat::I8 => build::<i8>(&device, &config, ins, stats.clone()),
            cpal::SampleFormat::U8 => build::<u8>(&device, &config, ins, stats.clone()),
            other => Err(format!("unsupported sample format {other:?}")),
        };
        match result {
            Ok(stream) => {
                stream.play().map_err(|e| format!("{name}: cannot start stream: {e}"))?;
                let description = format!(
                    "{name}: {rate} Hz, {channels} ch, {format:?}, buffer {}",
                    match buffer_size {
                        cpal::BufferSize::Fixed(n) => format!("{n} frames"),
                        cpal::BufferSize::Default => "default".into(),
                    }
                );
                log::info!("audio: {description}");
                let sink = AudioSink { producer, stats: stats.clone(), rate };
                let preview = Preview { producer: Arc::new(Mutex::new(preview_producer)), rate };
                return Ok((AudioOutput { _stream: stream, stats, description, preview }, sink));
            }
            Err(e) => {
                log::debug!("audio: {e} (buffer {buffer_size:?})");
                last_err = e;
            }
        }
    }
    Err(format!("{name}: {last_err}"))
}

/// The callback's two inputs.
struct Inputs {
    main: Consumer,
    preview: Consumer,
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    ins: Inputs,
    stats: Arc<AudioStats>,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let channels = config.channels as usize;
    let mut cb = Callback {
        consumer: ins.main,
        preview: ins.preview,
        stats: stats.clone(),
        scratch: vec![0.0; 16384],
        scratch2: vec![0.0; 16384],
        last: [0.0; 2],
        ramp: 0,
    };
    let err_stats = stats;
    device
        .build_output_stream::<T, _, _>(
            *config,
            move |out: &mut [T], info: &cpal::OutputCallbackInfo| cb.fill(out, channels, info),
            move |e| {
                log::error!("audio stream error: {e}");
                err_stats.failed.store(true, Ordering::Relaxed);
            },
            None,
        )
        .map_err(|e| e.to_string())
}

struct Callback {
    consumer: Consumer,
    /// Previews, mixed over whatever the emulator plays.
    preview: Consumer,
    stats: Arc<AudioStats>,
    scratch: Vec<f32>,
    scratch2: Vec<f32>,
    /// Last stereo sample played (for the fade-out on underrun).
    last: [f32; 2],
    /// Fade-in progress after a gap (0..RAMP; RAMP = full volume).
    ramp: usize,
}

impl Callback {
    fn fill<T: cpal::Sample + cpal::FromSample<f32>>(
        &mut self,
        out: &mut [T],
        channels: usize,
        info: &cpal::OutputCallbackInfo,
    ) {
        let st = &*self.stats;
        let frames = out.len() / channels;
        st.callbacks.fetch_add(1, Ordering::Relaxed);
        st.last_frames.store(frames as u32, Ordering::Relaxed);
        st.last_callback_ns.store(st.epoch.elapsed().as_nanos() as u64, Ordering::Relaxed);
        let ts = info.timestamp();
        let lat = ts.playback.duration_since(ts.callback).as_micros().min(u32::MAX as u128) as u32;
        st.device_latency_us.store(lat, Ordering::Relaxed);
        let volume = f32::from_bits(st.volume.load(Ordering::Relaxed));

        let avail = self.consumer.len() / 2;
        let mut starved = st.starved.load(Ordering::Relaxed);
        if starved {
            let resume = st.resume_frames.load(Ordering::Relaxed) as usize;
            if avail >= resume.max(1) {
                starved = false;
                self.ramp = 0;
            }
        }

        let take = if starved { 0 } else { avail.min(frames) };
        if self.scratch.len() < take * 2 {
            self.scratch.resize(take * 2, 0.0);
        }
        let got = self.consumer.pop_slice(&mut self.scratch[..take * 2]) / 2;
        let pre_take = (self.preview.len() / 2).min(frames);
        if self.scratch2.len() < pre_take * 2 {
            self.scratch2.resize(pre_take * 2, 0.0);
        }
        let pre = self.preview.pop_slice(&mut self.scratch2[..pre_take * 2]) / 2;

        let mut fade_out = RAMP;
        for f in 0..frames {
            let (l, r) = if f < got {
                let mut l = self.scratch[2 * f];
                let mut r = self.scratch[2 * f + 1];
                if self.ramp < RAMP {
                    let g = self.ramp as f32 / RAMP as f32;
                    l *= g;
                    r *= g;
                    self.ramp += 1;
                }
                self.last = [l, r];
                (l, r)
            } else if fade_out > 0 {
                // Underrun (or still starved): glide to silence.
                fade_out -= 1;
                let g = fade_out as f32 / RAMP as f32;
                (self.last[0] * g, self.last[1] * g)
            } else {
                (0.0, 0.0)
            };
            let (l, r) = if f < pre { (l + self.scratch2[2 * f], r + self.scratch2[2 * f + 1]) } else { (l, r) };
            let (l, r) = (l * volume, r * volume);
            let frame = &mut out[f * channels..(f + 1) * channels];
            match channels {
                1 => frame[0] = T::from_sample((l + r) * 0.5),
                _ => {
                    frame[0] = T::from_sample(l);
                    frame[1] = T::from_sample(r);
                    for s in &mut frame[2..] {
                        *s = T::EQUILIBRIUM;
                    }
                }
            }
        }
        if got < frames {
            if !starved && frames > 0 && !st.idle.load(Ordering::Relaxed) {
                st.underruns.fetch_add(1, Ordering::Relaxed);
            }
            self.last = [0.0, 0.0];
            starved = true;
        }
        st.starved.store(starved, Ordering::Relaxed);
    }
}
