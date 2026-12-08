// The frame loop. requestAnimationFrame drives it; machine frames are due on
// the machine's own clock (69888 T-states at 3.5 MHz = 50.08 Hz on the 48K,
// 70908 at 3.5469 MHz = 50.02 Hz on the 128K), kept by an accumulator, so
// the emulation speed does not depend on the display's refresh rate.
// On a display running at (almost exactly) the machine's rate the loop
// locks to it instead: one frame per refresh, judder-free scrolling, and the
// audio rate control absorbs the tiny speed difference.
//
// requestAnimationFrame does not run in hidden tabs, and the app also pauses
// explicitly there (see app.js).

export class Runner {
  constructor(app) {
    this.app = app;
    this.paused = false;
    this.hidden = false;
    this.ffToggle = false;
    this.ffHold = false;
    this.tapeLoading = false;
    this.acc = 0;
    this.last = null;
    this.disp = null; // smoothed display frame interval (s)
    this.locked = false;
    this.ffFrameMs = 0.2;
    this.turbo = false;
    this.turboDt = null;
    this.turboFrames = 0;
    this.sampleRate = 0;
    this.frames = 0;
    this.statT = 0;
    this.statFrames = 0;
    this.frameMs = 0;
    this.fps = 0;
    this.listeners = [];
    this.tick = this.tick.bind(this);
  }

  get running() {
    return !this.paused && !this.hidden && !!this.app.emu;
  }

  get fastForward() {
    return this.ffToggle || this.ffHold || (this.tapeLoading && this.app.settings.get('autoFastForward'));
  }

  start() {
    requestAnimationFrame(this.tick);
  }

  /** Called once per animation frame in which machine frames ran. */
  onFrames(fn) {
    this.listeners.push(fn);
  }

  /** After a pause, a load or a reset: no catching up. */
  resync() {
    this.acc = 0;
    this.turboDt = null;
    this.turboFrames = 0;
  }

  tick(now) {
    requestAnimationFrame(this.tick);
    const dt = this.last === null ? 0 : (now - this.last) / 1000;
    this.last = now;
    if (dt > 0.002 && dt < 0.25) this.disp = this.disp === null ? dt : this.disp + 0.05 * (dt - this.disp);
    const app = this.app;
    app.gamepads.poll();
    if (!this.running) {
      this.acc = 0;
      return;
    }
    const emu = app.emu;
    const period = 1 / emu.frame_hz();
    const t0 = performance.now();
    let ran = 0;
    if (this.fastForward) {
      // As many frames as fit in most of a display frame; draw the last.
      const budget = Math.max(4, Math.min(14, (this.disp ?? 1 / 60) * 1000 * 0.65));
      emu.set_frame_skip(true);
      for (;;) {
        const elapsed = performance.now() - t0;
        if (ran > 0 && elapsed + 2 * this.ffFrameMs > budget) break;
        if (ran >= 4000) break;
        this.step(true);
        ran++;
      }
      emu.set_frame_skip(false);
      this.step(true);
      ran++;
      this.ffFrameMs = Math.max(0.02, (performance.now() - t0) / ran);
      this.acc = 0;
      this.locked = false;
    } else {
      this.locked = this.disp !== null && Math.abs(this.disp - period) / period < 0.006;
      let n;
      if (this.locked) {
        n = dt > 0 ? Math.max(1, Math.min(4, Math.round(dt / this.disp))) : 1;
        this.acc = period / 2;
      } else {
        this.acc += Math.min(dt, 0.25);
        n = Math.floor(this.acc / period);
        this.acc -= n * period;
        if (n > 4) {
          // Far behind (a stall, or a slow device): drop the time.
          n = 4;
          this.acc = 0;
        }
      }
      for (let i = 0; i < n; i++) this.step(false);
      ran = n;
    }
    if (ran) {
      app.draw();
      this.frames += ran;
      this.statFrames += ran;
      for (const fn of this.listeners) fn();
    }
    if (now - this.statT >= 1000) {
      this.fps = (this.statFrames * 1000) / Math.max(1, now - this.statT);
      this.statFrames = 0;
      this.statT = now;
    }
  }

  step(fast) {
    const app = this.app;
    const emu = app.emu;
    const audio = app.audio;
    app.hub.tick();
    if (!fast && audio.running) {
      const r = audio.rate;
      if (Math.abs(r - this.sampleRate) > 0.01) {
        emu.set_sample_rate(r);
        this.sampleRate = r;
      }
    }
    const t = performance.now();
    const flags = emu.run_frame();
    const dt = performance.now() - t;
    this.frameMs = this.frameMs * 0.9 + dt * 0.1;
    this.tapeLoading = (flags & 2) !== 0;
    if (fast || !audio.running) {
      emu.discard_audio();
    } else {
      const n = emu.take_audio();
      if (n) audio.push(new Float32Array(app.wasm.memory.buffer, emu.audio_ptr(), n));
    }
    if (this.turbo && !fast) this.adaptTurbo(dt / 1000);
  }

  setTurbo(on) {
    this.turbo = on;
    const fixed = this.app.settings.get('turboSpeed');
    this.app.emu.set_cpu_speed(on ? fixed || 8 : 1);
    this.turboDt = null;
    this.turboFrames = 0;
  }

  /** Adaptive turbo ("Max"): keep each frame within about half a frame period. */
  adaptTurbo(dt) {
    if (this.app.settings.get('turboSpeed') !== 0) return;
    const emu = this.app.emu;
    if (emu.rzx_status().length) return;
    const budget = 0.5 / emu.frame_hz();
    dt = Math.max(dt, 1e-6);
    const avg = this.turboDt === null ? dt : this.turboDt * 0.8 + dt * 0.2;
    this.turboDt = avg;
    this.turboFrames++;
    const m = emu.cpu_speed();
    let next;
    if (dt > budget * 1.2) next = m * Math.max(budget / dt, 0.5);
    else if (this.turboFrames >= 5) next = m * Math.min(2, Math.max(0.5, budget / avg));
    else return;
    next = Math.max(1, Math.min(4096, Math.round(next)));
    if (next !== m) {
      emu.set_cpu_speed(next);
      this.turboDt = (avg * next) / m;
      this.turboFrames = 0;
    }
  }
}
