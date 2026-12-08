// Sound output: an AudioWorklet fed one chunk per emulated frame, with
// dynamic rate control like the desktop application's pacing.rs: the
// sample rate given to the emulator is nudged by at most ±0.5 %,
// proportionally to the (smoothed) queue error plus a slow integral trim,
// so the queue stays at the target latency although the frames are paced
// by the display clock and the samples are consumed by the sound card's.
//
// Browsers only start audio from a user gesture: `start()` is called from
// the first pointer/key event.

const MAX_CORRECTION = 0.005;
const KP = MAX_CORRECTION / 0.5;
const KI = 2.0e-5;
const ALPHA = 0.04;

export class AudioOut {
  constructor() {
    this.ctx = null;
    this.node = null;
    this.gain = null;
    this.starting = null;
    this.latencyMs = 60;
    this.volume = 0.8;
    this.muted = false;
    this.sent = 0;
    this.qAvg = null;
    this.integral = 0;
    this.correction = 0;
    this.stats = { level: 0, queued: 0, underruns: 0, skipped: 0, playing: false };
    this.error = null;
    this.onstate = null;
  }

  get supported() {
    return typeof AudioContext !== 'undefined' || typeof webkitAudioContext !== 'undefined';
  }

  get running() {
    return !!(this.node && this.ctx && this.ctx.state === 'running');
  }

  /** Device sample rate (Hz), or 48000 before the context exists. */
  get deviceRate() {
    return this.ctx ? this.ctx.sampleRate : 48000;
  }

  /** The rate the emulator should produce now. */
  get rate() {
    return this.deviceRate * (1 + this.correction);
  }

  get targetFrames() {
    return Math.max(256, Math.round((this.latencyMs / 1000) * this.deviceRate));
  }

  /** Create (or resume) the context. Call from a user gesture. */
  start() {
    if (!this.supported) return Promise.resolve(false);
    if (this.ctx) {
      if (this.ctx.state !== 'running') this.ctx.resume().catch(() => {});
      return this.starting || Promise.resolve(true);
    }
    const AC = typeof AudioContext !== 'undefined' ? AudioContext : webkitAudioContext; // eslint-disable-line no-undef
    try {
      this.ctx = new AC({ latencyHint: 'interactive' });
    } catch (e) {
      this.error = String(e);
      return Promise.resolve(false);
    }
    // Resume synchronously inside the gesture (iOS needs that).
    this.ctx.resume().catch(() => {});
    this.ctx.onstatechange = () => this.onstate && this.onstate(this.ctx.state);
    this.starting = (async () => {
      try {
        if (!this.ctx.audioWorklet) throw new Error('AudioWorklet is not supported');
        await this.ctx.audioWorklet.addModule(new URL('./audio-worklet.js', import.meta.url));
        this.node = new AudioWorkletNode(this.ctx, 'ferrite-audio', {
          numberOfInputs: 0,
          numberOfOutputs: 1,
          outputChannelCount: [2],
          processorOptions: { target: this.targetFrames },
        });
        this.node.port.onmessage = (e) => this.report(e.data);
        this.gain = this.ctx.createGain();
        this.applyGain();
        this.node.connect(this.gain).connect(this.ctx.destination);
        this.sent = 0;
        return true;
      } catch (e) {
        this.error = String(e && e.message ? e.message : e);
        console.warn('audio:', e);
        return false;
      }
    })();
    return this.starting;
  }

  applyGain() {
    if (this.gain) this.gain.gain.value = this.muted ? 0 : this.volume;
  }

  setVolume(v) {
    this.volume = v;
    this.applyGain();
  }

  setMuted(m) {
    this.muted = m;
    this.applyGain();
  }

  setLatency(ms) {
    this.latencyMs = ms;
    this.qAvg = null;
    if (this.node) this.node.port.postMessage({ type: 'target', frames: this.targetFrames });
  }

  /** Queue one frame of interleaved stereo samples (copied). */
  push(samples) {
    if (!this.running || samples.length === 0) return;
    const copy = samples.slice();
    this.node.port.postMessage(copy, [copy.buffer]);
    this.sent += copy.length >> 1;
  }

  /** Drop what is queued (after a pause or a jump in time). */
  flush() {
    if (this.node) this.node.port.postMessage({ type: 'reset' });
    this.qAvg = null;
  }

  suspend() {
    if (this.ctx && this.ctx.state === 'running') this.ctx.suspend().catch(() => {});
  }

  resume() {
    if (this.ctx && this.ctx.state !== 'running') this.ctx.resume().catch(() => {});
    this.flush();
  }

  report(d) {
    // Samples posted but not yet received by the worklet are queued too.
    const queued = d.level + Math.max(0, this.sent - d.received);
    this.stats = { level: d.level, queued, underruns: d.underruns, skipped: d.skipped, playing: d.playing };
    if (!d.playing) return;
    const target = this.targetFrames;
    this.qAvg = this.qAvg === null ? queued : this.qAvg + ALPHA * (queued - this.qAvg);
    const err = (this.qAvg - target) / target;
    this.integral = Math.max(-MAX_CORRECTION, Math.min(MAX_CORRECTION, this.integral + KI * err));
    this.correction = Math.max(-MAX_CORRECTION, Math.min(MAX_CORRECTION, -(KP * err + this.integral)));
  }

  /** Smoothed queue level in milliseconds. */
  get avgMs() {
    return this.qAvg === null ? 0 : (this.qAvg / this.deviceRate) * 1000;
  }

  /** Queue level in milliseconds (for the statistics overlay). */
  get queuedMs() {
    return (this.stats.queued / this.deviceRate) * 1000;
  }
}
