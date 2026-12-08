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

use crate::audio::Preview;

/// About this much audio is kept queued ahead of the sound card.
const AHEAD_S: f64 = 0.06;

enum Job {
    Module { module: Vec<u8>, looping: bool, tag: u64 },
    Beeper { song: Box<Song>, opts: BeeperOptions, tag: u64 },
    Audio(Vec<f32>),
    Stop,
}

/// What is playing, for the UI.
#[derive(Clone, Debug, Default)]
pub struct PlayState {
    pub playing: bool,
    /// The `tag` given to `play_module` (which song / variant).
    pub tag: u64,
    /// Frames (interrupts) heard so far.
    pub frame: u64,
    /// The AY registers of the frame being heard (R13 0xFF = not written).
    pub regs: [u8; 14],
    /// The last 48K beeper conversion: its summary, or why it failed.
    pub beeper: Option<Result<String, String>>,
}

pub struct MusicPreview {
    tx: Sender<Job>,
    pub state: Arc<Mutex<PlayState>>,
}

impl MusicPreview {
    pub fn new(out: Preview) -> MusicPreview {
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(PlayState::default()));
        let st = state.clone();
        let r = std::thread::Builder::new().name("music-preview".into()).spawn(move || run(rx, out, st));
        if let Err(e) = r {
            log::error!("cannot start the music preview thread: {e}");
        }
        MusicPreview { tx, state }
    }

    /// Play a module from its start (`looping`: forever, else once).
    pub fn play_module(&self, module: Vec<u8>, looping: bool, tag: u64) {
        let _ = self.tx.send(Job::Module { module, looping, tag });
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
        let _ = self.tx.send(Job::Audio(samples));
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Job::Stop);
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
    player: Pt3Player,
    renderer: Renderer,
    looping: bool,
    rendered: u64,
    /// Registers of the frames still queued (oldest first).
    queue: std::collections::VecDeque<[u8; 14]>,
}

fn run(rx: Receiver<Job>, out: Preview, state: Arc<Mutex<PlayState>>) {
    let opts = RenderOptions { sample_rate: out.rate, ..RenderOptions::default() };
    let per_frame = out.rate as f64 * opts.frame_tstates as f64 / opts.cpu_hz;
    let ahead = (out.rate as f64 * AHEAD_S) as usize;
    let mut current: Option<Playing> = None;
    let mut beeper: Option<OnMachine> = None;
    let mut pending: Vec<f32> = Vec::new();
    let mut buf = Vec::new();
    let set = |f: &dyn Fn(&mut PlayState)| {
        if let Ok(mut s) = state.lock() {
            f(&mut s);
        }
    };
    loop {
        let idle = current.is_none() && beeper.is_none() && pending.is_empty();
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
        match job {
            Some(Job::Module { module, looping, tag }) => {
                pending.clear();
                beeper = None;
                let mut player = Pt3Player::new(&module);
                player.set_looping(looping);
                let mut renderer = Renderer::new(&opts);
                // What the player's init writes (all zero).
                let init = player.init_frame();
                renderer.frame(&init, &mut buf);
                buf.clear();
                current = Some(Playing { player, renderer, looping, rendered: 0, queue: Default::default() });
                set(&|s| {
                    s.playing = true;
                    s.tag = tag;
                    s.frame = 0;
                });
            }
            Some(Job::Beeper { song, opts, tag }) => {
                current = None;
                beeper = None;
                pending.clear();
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
            Some(Job::Audio(samples)) => {
                current = None;
                beeper = None;
                pending = samples;
                set(&|s| {
                    s.playing = true;
                    s.tag = 0;
                    s.regs = [0; 14];
                });
            }
            Some(Job::Stop) => {
                current = None;
                beeper = None;
                pending.clear();
                set(&|s| {
                    s.playing = false;
                    s.regs = [0; 14];
                });
            }
            None => {}
        }
        if !pending.is_empty() {
            let n = out.push(&pending);
            pending.drain(..n);
            if pending.is_empty() {
                set(&|s| s.playing = false);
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
                p.renderer.frame(&f, &mut buf);
                out.push(&buf);
                buf.clear();
                p.rendered += 1;
                p.queue.push_back(f.regs);
            }
            // The frame being heard: the queued audio is still ahead of it.
            let queued = (out.queued_frames() as f64 / per_frame).round() as usize;
            while p.queue.len() > queued.max(1) {
                p.queue.pop_front();
            }
            let heard = p.rendered.saturating_sub(queued as u64);
            let regs = p.queue.front().copied().unwrap_or([0; 14]);
            set(&|s| {
                s.frame = heard;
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
                b.rendered += (out.push(&buf) / 2) as u64;
                b.ended = b.m.cpu().pc == b.done;
            }
            buf.clear();
            let heard = b.rendered.saturating_sub(out.queued_frames() as u64);
            let frame = (heard as f64 / out.rate as f64 / b.tick_s) as u64;
            set(&|s| s.frame = frame);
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
