//! Music studio previews on a worker thread: a PT3 module played by
//! zx-music's reference player through its AY renderer, a song's 48K
//! beeper version (zx-music's `to_beeper`, played by the Kit's b2_ engine
//! on an emulated 48K), or ready-made audio (beeper effects), into the
//! audio output's preview input, which the sound card mixes over the
//! emulator (running or paused).

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use zx::{Machine, Model};
use zx_music::beeper_music::{BeeperOptions, BeeperSong};
use zx_music::render::{RenderOptions, Renderer};
use zx_music::{AyFrame, Pt3Player, Song};
use zx_music::tuning::AyClock;

mod channels;

const PIANO_TAG: u64 = u64::MAX;

use crate::audio::Preview;

/// About this much audio is kept queued ahead of the sound card.
const AHEAD_S: f64 = 0.06;

enum Job {
    Module { module: Vec<u8>, looping: bool, tag: u64, clock: AyClock },
    Beeper { song: Box<Song>, opts: BeeperOptions, tag: u64 },
    Audio { samples: Vec<f32>, tag: u64 },
    Stop,
    ReleasePiano,
}

/// What is playing, for the UI.
#[derive(Clone, Debug, Default)]
pub struct PlayState {
    pub playing: bool,
    /// Identifies the preview job, including rendered machine recordings.
    pub tag: u64,
    /// Frames (interrupts) heard so far.
    pub frame: u64,
    /// Stereo sample pairs heard since this preview began.
    pub heard_samples: usize,
    /// Clock of a live AY module or piano audition. PCM and beeper previews have no AY.
    pub ay_clock: Option<AyClock>,
    /// The AY registers of the frame being heard, including the last written envelope shape.
    pub regs: [u8; 14],
    /// The last 48K beeper conversion: its summary, or why it failed.
    pub beeper: Option<Result<String, String>>,
}

/// Mono history for the live meters, including the samples queued ahead of the sound card.
struct Monitor {
    serial: u64,
    submitted: usize,
    capacity: usize,
    samples: std::collections::VecDeque<f32>,
}

impl Monitor {
    const WINDOW: usize = 2048;

    fn new(rate: u32) -> Self {
        // Keep the audible window, the render-ahead queue and one whole AY frame of margin.
        let capacity = Self::WINDOW + ((AHEAD_S + 0.04) * f64::from(rate)).ceil() as usize;
        Self { serial: 0, submitted: 0, capacity, samples: Default::default() }
    }

    fn append(&mut self, stereo: &[f32]) {
        let len = stereo.len() / 2;
        if len == 0 { return; }
        self.submitted = self.submitted.saturating_add(len);
        let take = len.min(self.capacity);
        self.samples.drain(..(self.samples.len() + take).saturating_sub(self.capacity));
        self.samples.extend(stereo[(len - take)*2..].chunks_exact(2).map(|s| (s[0]+s[1])*0.5));
        self.serial = self.serial.wrapping_add(1);
    }

    fn ending_at(&self, heard: usize) -> Vec<f32> {
        let first = self.submitted - self.samples.len();
        let end = heard.clamp(first, self.submitted) - first;
        self.samples.range(end.saturating_sub(Self::WINDOW)..end).copied().collect()
    }
}

pub struct MusicPreview {
    channel_scopes: Arc<channels::ChannelScopes>,
    monitor: Arc<Mutex<Monitor>>,
    tx: Sender<Job>,
    pub state: Arc<Mutex<PlayState>>,
}

impl MusicPreview {
    pub fn new(out: Preview) -> MusicPreview {
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(PlayState::default()));
        let monitor = Arc::new(Mutex::new(Monitor::new(out.rate)));
        let feed = monitor.clone();
        let channel_scopes = Arc::new(channels::ChannelScopes::default());
        let taps = Arc::clone(&channel_scopes);
        let st = state.clone();
        let r = std::thread::Builder::new().name("music-preview".into()).spawn(move || run(rx, out, st, feed, taps));
        if let Err(e) = r {
            log::error!("cannot start the music preview thread: {e}");
        }
        MusicPreview { tx, state, monitor, channel_scopes }
    }

    /// Play a module from its start (`looping`: forever, else once).
    pub fn play_module(&self, module: Vec<u8>, looping: bool, tag: u64) {
        let _ = self.tx.send(Job::Module { module, looping, tag, clock: AyClock::Spectrum128k });
    }

    pub fn play_piano(&self, module: Vec<u8>, clock: AyClock) {
        let _ = self.tx.send(Job::Module { module, looping: true, tag: PIANO_TAG, clock });
    }

    pub fn release_piano(&self) {
        let _ = self.tx.send(Job::ReleasePiano);
    }

    /// Play `song` as a 48K without an AY hears it: converted with `opts`
    /// (on the worker), then the Kit's b2_ engine on an emulated 48K, its
    /// beeper sound streamed. Frames in the state are the song's (a tick
    /// is an AY frame), so a song timeline follows it as for the AY.
    pub fn play_beeper(&self, song: &Song, opts: BeeperOptions, tag: u64) {
        let _ = self.tx.send(Job::Beeper { song: Box::new(song.clone()), opts, tag });
    }

    /// Play interleaved stereo samples at the output's rate.
    pub fn play_audio(&self, samples: Vec<f32>) {
        self.play_recording(samples, 0);
    }

    pub fn play_recording(&self, samples: Vec<f32>, tag: u64) {
        let _ = self.tx.send(Job::Audio { samples, tag });
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Job::Stop);
    }

    pub fn monitor_since(&self, previous: u64) -> Option<(u64, Vec<f32>)> {
        let m = self.monitor.lock().ok()?;
        (m.serial != previous).then(|| (m.serial, m.ending_at(m.submitted)))
    }

    /// Mixed samples up to the audio position reported for the current preview.
    pub fn heard_signal(&self, heard_samples: usize) -> Vec<f32> {
        self.monitor.lock().map(|m| m.ending_at(heard_samples)).unwrap_or_default()
    }

    pub fn enable_channel_scopes(&self, enabled: bool) {
        self.channel_scopes.enable(enabled);
    }

    /// One mono trace per AY channel, from the frame at this sample in the audible job.
    pub fn scoped_channels(&self, tag: u64, heard_sample: usize) -> Option<Arc<[Vec<f32>; 3]>> {
        self.channel_scopes.heard(tag, heard_sample)
    }

    pub fn state(&self) -> PlayState {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

/// A beeper song on an emulated 48K.
struct OnMachine {
    m: Machine,
    /// The driver's `JR $` once the song has ended.
    done: u16,
    tick_s: f64,
    /// Stereo frames rendered.
    rendered: u64,
    ended: bool,
}

/// A 48K playing `b` (beeper_music's preview program: the engine and the
/// song at $8000, uncontended), its sound at `rate`.
pub fn beeper_machine(b: &BeeperSong, rate: u32) -> Result<(Machine, u16), String> {
    let a = z80_asm::assemble(&b.program_source(0x8000)).map_err(|e| format!("{e:?}"))?;
    let sym = |n: &str| a.symbol(n).ok_or_else(|| format!("no {n} in the beeper program"));
    let (start, done) = (sym("start")?, sym("done")?);
    let mut m = Machine::new(Model::Spectrum48k);
    m.set_sample_rate(rate as f64);
    // the ROM's start-up (its interrupt routine runs after the song)
    for _ in 0..50 {
        m.run_frame();
    }
    for (at, bytes) in &a.chunks {
        for (i, &v) in bytes.iter().enumerate() {
            m.poke(at.wrapping_add(i as u16), v);
        }
    }
    m.cpu_mut().pc = start;
    m.cpu_mut().halted = false;
    let mut junk = Vec::new();
    m.take_audio(&mut junk);
    Ok((m, done))
}

struct Playing {
    tag: u64,
    scopes: Option<channels::SoloRenderers>,
    player: Pt3Player,
    renderer: Renderer,
    looping: bool,
    rendered: u64,
    sample_pairs: usize,
    envelope_shape: u8,
    /// End sample and AY registers of each frame still queued (oldest first).
    queue: std::collections::VecDeque<(usize, [u8; 14])>,
}

fn run(rx: Receiver<Job>, out: Preview, state: Arc<Mutex<PlayState>>, monitor: Arc<Mutex<Monitor>>, taps: Arc<channels::ChannelScopes>) {
    let push_audio = |samples: &[f32]| {
        let n = out.push(samples);
        if n > 0 && let Ok(mut m) = monitor.lock() { m.append(&samples[..n]); }
        n
    };
    let opts = RenderOptions { sample_rate: out.rate, ..RenderOptions::default() };
    let ahead = (out.rate as f64 * AHEAD_S) as usize;
    let mut current: Option<Playing> = None;
    let mut beeper: Option<OnMachine> = None;
    let mut recording: Option<(Vec<f32>, usize)> = None;
    let mut buf = Vec::new();
    let set = |f: &dyn Fn(&mut PlayState)| {
        if let Ok(mut s) = state.lock() {
            f(&mut s);
        }
    };
    loop {
        let idle = current.is_none() && beeper.is_none() && recording.is_none();
        let job = if idle {
            match rx.recv() {
                Ok(j) => Some(j),
                Err(_) => return,
            }
        } else {
            match rx.try_recv() {
                Ok(j) => Some(j),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            }
        };
        if matches!(job, Some(Job::ReleasePiano)) && !state.lock().is_ok_and(|s| s.tag == PIANO_TAG) {
            continue;
        }
        if job.is_some() {
            taps.reset();
        }
        if job.is_some() && let Ok(mut m) = monitor.lock() {
            m.samples.clear();
            m.submitted = 0;
            m.serial = m.serial.wrapping_add(1);
        }
        match job {
            Some(Job::Module { module, looping, tag, clock }) => {
                recording = None;
                beeper = None;
                let mut player = Pt3Player::new(&module);
                player.set_looping(looping);
                let cpu_hz = clock.hz() * 2.0;
                let frame_tstates = match clock {
                    AyClock::Spectrum128k => opts.frame_tstates,
                    AyClock::Pentagon => 71_680,
                    AyClock::Ay48k(_) => (cpu_hz / (3_500_000.0 / 69_888.0)).round() as u32,
                };
                let playback = RenderOptions { cpu_hz, frame_tstates, ..opts };
                let mut renderer = Renderer::new(&playback);
                // What the player's init writes (all zero).
                let init = player.init_frame();
                renderer.frame(&init, &mut buf);
                buf.clear();
                current = Some(Playing { tag, scopes: None, player, renderer, looping, rendered: 0, sample_pairs: 0, envelope_shape: 0, queue: Default::default() });
                set(&|s| {
                    s.playing = true;
                    s.tag = tag;
                    s.frame = 0;
                    s.heard_samples = 0;
                    s.ay_clock = Some(clock);
                    s.regs = [0; 14];
                });
            }
            Some(Job::Beeper { song, opts, tag }) => {
                current = None;
                beeper = None;
                recording = None;
                let made = zx_music::beeper_music::to_beeper(&song, &opts).and_then(|b| {
                    let (m, done) = beeper_machine(&b, out.rate)?;
                    Ok((b.summary(), OnMachine { m, done, tick_s: b.options.tick_seconds, rendered: 0, ended: false }))
                });
                match made {
                    Ok((summary, on)) => {
                        beeper = Some(on);
                        set(&|s| {
                            s.playing = true;
                            s.tag = tag;
                            s.frame = 0;
                            s.heard_samples = 0;
                            s.ay_clock = None;
                            s.regs = [0; 14];
                            s.beeper = Some(Ok(summary.clone()));
                        });
                    }
                    Err(e) => set(&|s| {
                        s.playing = false;
                        s.beeper = Some(Err(e.clone()));
                    }),
                }
            }
            Some(Job::Audio { samples, tag }) => {
                current = None;
                beeper = None;
                recording = Some((samples, 0));
                set(&|s| {
                    s.playing = true;
                    s.tag = tag;
                    s.frame = 0;
                    s.heard_samples = 0;
                    s.ay_clock = None;
                    s.regs = [0; 14];
                });
            }
            Some(Job::Stop | Job::ReleasePiano) => {
                current = None;
                beeper = None;
                recording = None;
                set(&|s| {
                    s.playing = false;
                    s.regs = [0; 14];
                });
            }
            None => {}
        }
        if let Some((samples, submitted)) = &mut recording {
            let room = ahead.saturating_sub(out.queued_frames()) * 2;
            let end = (*submitted + room).min(samples.len());
            *submitted += push_audio(&samples[*submitted..end]);
            let queued = out.queued_frames();
            let heard = (*submitted / 2).saturating_sub(queued);
            let ended = *submitted == samples.len() && queued == 0;
            set(&|s| {
                s.heard_samples = heard;
                s.playing = !ended;
            });
            if ended {
                recording = None;
            }
        }
        if let Some(p) = current.as_mut() {
            let mut ended = false;
            while out.queued_frames() < ahead {
                if !p.looping && p.player.stopped() {
                    ended = true;
                    break;
                }
                let f: AyFrame = p.player.next_frame();
                let lanes = if taps.enabled() {
                    let renderers = p.scopes.get_or_insert_with(|| channels::SoloRenderers::from_mixer(&p.renderer));
                    Some(renderers.frame(&f))
                } else {
                    p.scopes = None;
                    None
                };
                p.renderer.frame(&f, &mut buf);
                let submitted = push_audio(&buf) / 2;
                if let Some(lanes) = lanes {
                    taps.push(p.tag, p.sample_pairs, submitted, lanes);
                }
                p.sample_pairs += submitted;
                buf.clear();
                p.rendered += 1;
                p.envelope_shape = f.envelope_shape().unwrap_or(p.envelope_shape);
                let mut regs = f.regs;
                regs[13] = p.envelope_shape;
                p.queue.push_back((p.sample_pairs, regs));
            }
            // The frame being heard: the queued audio is still ahead of it.
            let heard = p.sample_pairs.saturating_sub(out.queued_frames());
            while p.queue.len() > 1 && p.queue.front().is_some_and(|(end, _)| *end <= heard) {
                p.queue.pop_front();
            }
            let regs = p.queue.front().map_or([0; 14], |&(_, regs)| regs);
            set(&|s| {
                s.frame = p.rendered.saturating_sub(p.queue.len() as u64);
                s.heard_samples = heard;
                s.regs = regs;
            });
            if ended && out.queued_frames() == 0 {
                current = None;
                set(&|s| s.playing = false);
            }
        }
        if let Some(b) = beeper.as_mut() {
            while !b.ended && out.queued_frames() < ahead {
                b.m.run_frame();
                buf.clear();
                b.m.take_audio(&mut buf);
                // (the ring holds far more than AHEAD_S: all of it fits)
                b.rendered += (push_audio(&buf) / 2) as u64;
                b.ended = b.m.cpu().pc == b.done;
            }
            buf.clear();
            let heard = b.rendered.saturating_sub(out.queued_frames() as u64);
            let frame = (heard as f64 / out.rate as f64 / b.tick_s) as u64;
            set(&|s| {
                s.frame = frame;
                s.heard_samples = heard as usize;
            });
            if b.ended && out.queued_frames() == 0 {
                beeper = None;
                set(&|s| s.playing = false);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The preview thread renders the demo song into the preview input:
    /// a "sound card" draining it hears sound, and the state follows.
    #[test]
    fn monitor_keeps_the_latest_stereo_mix_and_reports_silence() {
        let mut monitor = Monitor::new(48_000);
        let signal = (0..4096).flat_map(|i| {
            let y = (std::f32::consts::TAU * 1000. * i as f32 / 48_000.).sin();
            [y, y]
        }).collect::<Vec<_>>();
        monitor.append(&signal);
        let samples = monitor.ending_at(monitor.submitted);
        assert_eq!(samples.len(),2048);
        let bins = zx_music::analysis::spectrum(&samples,0,2048);
        assert!((zx_music::analysis::peak_hz(&bins,48_000,30.,16_000.)-1000.).abs()<3.);
        monitor.append(&vec![0.0;4096]);
        assert!(monitor.ending_at(monitor.submitted).iter().all(|s| *s==0.));
        assert_eq!(monitor.ending_at(4096), samples, "queued silence must not overwrite the heard tone");
        assert!(monitor.ending_at(0).is_empty());
    }

    #[test]
    fn a_recording_reports_consumed_samples_and_remains_playing_until_drained() {
        let (producer, mut consumer) = crate::ring::ring(48_000);
        let out = Preview { producer: Arc::new(Mutex::new(producer)), rate: 48_000 };
        let p = MusicPreview::new(out);
        let until = |condition: &dyn Fn(&PlayState) -> bool| {
            let start = std::time::Instant::now();
            loop {
                let state = p.state();
                if condition(&state) { return state; }
                assert!(start.elapsed() < Duration::from_secs(5), "last state: {state:?}");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        p.play_recording(vec![0.25; 4000], 42);
        until(&|s| s.playing && s.tag == 42);
        let mut buf = vec![0.0; 4000];
        let total = std::time::Instant::now();
        let mut read = 0;
        while read < 1280 {
            read += consumer.pop_slice(&mut buf[read..1280]);
            assert!(total.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(2));
        }
        until(&|s| s.playing && s.heard_samples == 640);
        assert_eq!(consumer.pop_slice(&mut buf), 2720);
        assert_eq!(until(&|s| !s.playing).heard_samples, 2000);
    }

    #[test]
    fn plays_a_module_and_audio() {
        let (producer, mut consumer) = crate::ring::ring(48_000);
        let out = Preview { producer: Arc::new(Mutex::new(producer)), rate: 48_000 };
        let p = MusicPreview::new(out);
        let module = zx_music::to_pt3(&zx_music::demo_song()).unwrap();
        p.play_module(module, true, 7);
        let mut heard = Vec::new();
        let mut buf = vec![0.0; 960];
        let t0 = std::time::Instant::now();
        // Half a second at the card's pace.
        while heard.len() < 48_000 {
            std::thread::sleep(Duration::from_millis(10));
            let n = consumer.pop_slice(&mut buf);
            heard.extend_from_slice(&buf[..n]);
            assert!(t0.elapsed() < Duration::from_secs(10));
        }
        let st = p.state();
        assert!(st.playing && st.tag == 7);
        assert!(st.frame > 10, "frame {}", st.frame);
        assert!(st.regs[8..11].iter().any(|&v| v & 15 > 0), "{:?}", st.regs);
        let (peak, rms) = zx_music::render::levels(&heard);
        assert!(peak > 0.05 && rms > 0.005, "peak {peak} rms {rms}");
        p.stop();
        std::thread::sleep(Duration::from_millis(50));
        assert!(!p.state().playing);
        // What was queued when it stopped.
        while consumer.pop_slice(&mut buf) > 0 {}
        // The 48K beeper version: converted, played on the 48K, the song's
        // frames counted.
        p.play_beeper(&zx_music::demo_song(), BeeperOptions::default(), 9);
        let mut heard = Vec::new();
        let t0 = std::time::Instant::now();
        while heard.len() < 48_000 {
            std::thread::sleep(Duration::from_millis(10));
            let n = consumer.pop_slice(&mut buf);
            heard.extend_from_slice(&buf[..n]);
            assert!(t0.elapsed() < Duration::from_secs(10));
        }
        let st = p.state();
        assert!(st.playing && st.tag == 9, "{:?}", st.beeper);
        assert!(st.frame > 10, "frame {}", st.frame);
        assert!(st.beeper.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|s| s.contains("bytes"))), "{:?}", st.beeper);
        let (peak, rms) = zx_music::render::levels(&heard);
        assert!(peak > 0.05 && rms > 0.005, "beeper: peak {peak} rms {rms}");
        p.stop();
        std::thread::sleep(Duration::from_millis(50));
        assert!(!p.state().playing);
        while consumer.pop_slice(&mut buf) > 0 {}
        // Ready-made audio.
        p.play_audio(vec![0.25; 2000]);
        std::thread::sleep(Duration::from_millis(50));
        let n = consumer.pop_slice(&mut buf);
        assert!(n > 0 && buf[..n].contains(&0.25));
    }
}
