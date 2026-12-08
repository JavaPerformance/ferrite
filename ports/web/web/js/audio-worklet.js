// AudioWorklet: plays the emulator's interleaved stereo samples from a ring
// buffer. The main thread posts one Float32Array per emulated frame and
// keeps the queue near the target level by nudging the emulator's sample
// rate (see audio.js); this side only handles the edges:
//
// * start / underrun: output silence until the target level is queued again
//   (playback restarts without a burst);
// * overrun (well above the target, e.g. after the page was stalled and
//   caught up): skip the oldest samples back down to the target.
//
// Every 8 render quanta it reports the queue level, the total received and
// the underrun/skip counters.

class FerriteAudio extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const o = (options && options.processorOptions) || {};
    this.cap = 1 << 16; // sample frames (1.4 s at 48 kHz)
    this.mask = this.cap - 1;
    this.buf = new Float32Array(this.cap * 2);
    this.r = 0;
    this.w = 0;
    this.level = 0;
    this.target = o.target || 2880;
    this.playing = false;
    this.received = 0;
    this.underruns = 0;
    this.skipped = 0;
    this.quanta = 0;
    this.last = [0, 0];
    this.port.onmessage = (e) => {
      const d = e.data;
      if (d instanceof Float32Array) this.write(d);
      else if (d && d.type === 'target') this.target = d.frames;
      else if (d && d.type === 'reset') {
        this.r = this.w = this.level = 0;
        this.playing = false;
      }
    };
  }

  write(d) {
    const frames = d.length >> 1;
    this.received += frames;
    let src = 0;
    let n = frames;
    if (n > this.cap - 1) {
      src = (n - (this.cap - 1)) * 2;
      n = this.cap - 1;
    }
    // Make room by dropping the oldest frames.
    const over = this.level + n - (this.cap - 1);
    if (over > 0) {
      this.r = (this.r + over) & this.mask;
      this.level -= over;
      this.skipped++;
    }
    let w = this.w;
    const first = Math.min(n, this.cap - w);
    this.buf.set(d.subarray(src, src + first * 2), w * 2);
    if (n > first) this.buf.set(d.subarray(src + first * 2, src + n * 2), 0);
    w = (w + n) & this.mask;
    this.w = w;
    this.level += n;
  }

  process(inputs, outputs) {
    const out = outputs[0];
    const L = out[0];
    const R = out[1] || out[0];
    const n = L.length;
    if (!this.playing && this.level >= this.target) this.playing = true;
    // High watermark like the desktop pacer: target * 1.5 plus about a frame.
    if (this.level > this.target * 1.5 + 1024) {
      const drop = this.level - this.target;
      this.r = (this.r + drop) & this.mask;
      this.level -= drop;
      this.skipped++;
    }
    if (this.playing) {
      const k = Math.min(n, this.level);
      const buf = this.buf;
      let r = this.r;
      for (let i = 0; i < k; i++) {
        L[i] = buf[r * 2];
        R[i] = buf[r * 2 + 1];
        r = (r + 1) & this.mask;
      }
      this.r = r;
      this.level -= k;
      if (k > 0) this.last = [L[k - 1], R[k - 1]];
      if (k < n) {
        // Ran dry: fade the last sample out instead of a click, then refill.
        let l = this.last[0];
        let rr = this.last[1];
        for (let i = k; i < n; i++) {
          l *= 0.94;
          rr *= 0.94;
          L[i] = l;
          R[i] = rr;
        }
        this.last = [0, 0];
        this.underruns++;
        this.playing = false;
      }
    } else {
      L.fill(0);
      if (R !== L) R.fill(0);
    }
    if (++this.quanta % 8 === 0) {
      this.port.postMessage({ level: this.level, received: this.received, underruns: this.underruns, skipped: this.skipped, playing: this.playing });
    }
    return true;
  }
}

registerProcessor('ferrite-audio', FerriteAudio);
