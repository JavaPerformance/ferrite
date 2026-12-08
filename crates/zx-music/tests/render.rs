//! Audio previews: a few seconds of songs through the emulator's AY, as WAV.
mod common;

use common::*;
use zx_music::render::*;
use zx_music::*;

#[test]
fn demo_song_to_wav() {
    let module = to_pt3(&demo_song()).unwrap();
    let opts = RenderOptions::default();
    let audio = render_module(&module, 8.0, &opts);
    let seconds = audio.len() as f64 / 2.0 / opts.sample_rate as f64;
    assert!((seconds - 8.0).abs() < 0.05, "{seconds} s");
    let (peak, rms) = levels(&audio);
    eprintln!("demo song, 8 s: peak {peak:.3}, rms {rms:.3}");
    assert!(peak < 0.99, "clipping: peak {peak}");
    assert!(peak > 0.15 && rms > 0.03, "too quiet: peak {peak} rms {rms}");
    // Left and right differ (ABC stereo), and both carry sound.
    let (l, r): (Vec<f32>, Vec<f32>) = audio.chunks(2).map(|c| (c[0], c[1])).unzip();
    assert!(levels(&l).1 > 0.02 && levels(&r).1 > 0.02 && l != r);
    let wav = wav(&audio, 2, opts.sample_rate);
    assert_eq!(&wav[..4], b"RIFF");
    assert_eq!(wav.len(), 44 + audio.len() * 2);
    std::fs::write(scratch_dir().join("zx-music-demo.wav"), &wav).unwrap();
}

#[test]
fn loud_random_song_does_not_clip() {
    // Three channels at full volume with envelopes: the AY's own maximum.
    let mut song = random_song(5, 2, 6);
    for s in song.samples.iter_mut().flatten() {
        for t in &mut s.ticks {
            t.volume = 15;
        }
    }
    let module = to_pt3(&song).unwrap();
    for stereo in [zx_sound::StereoMode::Mono, zx_sound::StereoMode::Abc, zx_sound::StereoMode::Acb] {
        let audio = render_module(&module, 4.0, &RenderOptions { stereo, ..RenderOptions::default() });
        let (peak, rms) = levels(&audio);
        assert!(peak < 0.99 && rms > 0.03, "{stereo:?}: peak {peak} rms {rms}");
    }
    let audio = render_module(&module, 4.0, &RenderOptions::default());
    std::fs::write(scratch_dir().join("zx-music-random.wav"), wav(&audio, 2, 48_000)).unwrap();
}

#[test]
fn streaming_renderer_matches_batch() {
    let module = to_pt3(&demo_song()).unwrap();
    let opts = RenderOptions { sample_rate: 44_100, ..RenderOptions::default() };
    let batch = render_module(&module, 2.0, &opts);
    let mut p = Pt3Player::new(&module);
    let mut r = Renderer::new(&opts);
    let mut out = Vec::new();
    while out.len() < batch.len() {
        r.frame(&p.next_frame(), &mut out);
    }
    assert_eq!(&out[..batch.len()], &batch[..]);
}
