// Ferrite web: start-up and the actions behind the toolbar, menu and
// shortcuts. Everything runs locally: the emulator is WebAssembly built from
// the same Rust crates as the desktop application; files never leave the
// browser and nothing is requested from any other origin.

import init, { Emu, models, version } from '../pkg/ferrite_web.js';
import { AudioOut } from './audio.js';
import { Gamepads, InputHub } from './input.js';
import { Keyboard } from './keys.js';
import { Runner } from './runner.js';
import { DEMO } from './demo.js';
import { FILE_ADVICE, releaseOf } from './release.js';
import { db, persistStorage, Settings } from './storage.js';
import { TouchJoystick, TouchKeyboard } from './touch.js';
import { borderCrop, FB_W, Video } from './video.js';
import { buildMenu } from './ui.js';

const $ = (id) => document.getElementById(id);

export const SLOTS = 8;
const TRDOS_KEY = 'trdos.rom';
const AUTOSAVE_KEY = 'auto';

/** Machine options: settings key -> Emu.set_option name. */
const OPTIONS = {
  issue2: 'issue2', lateTimings: 'late_timings', ulaplus: 'ulaplus', kempstonMouse: 'kempston_mouse',
  turbosound: 'turbosound', ayOn48k: 'ay_on_48k', specdrum: 'specdrum', covox: 'covox',
  tapeFastLoad: 'tape_fast_load', tapeAccelerate: 'tape_accelerate', tapeAutoPlay: 'tape_auto_play',
  tapeSound: 'tape_sound', beeperVolume: 'beeper_volume', ayVolume: 'ay_volume', ayStereo: 'ay_stereo', ayChip: 'ay_chip',
};

const VIDEO_KEYS = ['filter', 'border', 'aspect', 'integer', 'scanlines', 'mask', 'maskStrength', 'glow', 'curvature', 'vignette', 'bleed', 'rf'];

export const app = {
  wasm: null,
  emu: null,
  models: [],
  version: '',
  settings: new Settings(),
  hub: new InputHub(),
  keyboard: new Keyboard(),
  audio: new AudioOut(),
  video: null,
  runner: null,
  gamepads: null,
  savedTape: null,
  menu: null,
  /** A release's playable page: its game (js/release.js); null otherwise. */
  release: releaseOf(document),
  releaseKeyboard: () => releaseKeyboard(),
  coarse: matchMedia('(pointer: coarse)').matches,

  model() {
    return this.models.find((m) => m.id === this.emu.model()) ?? this.models[1];
  },

  // ---------------------------------------------------------------- drawing

  draw() {
    const emu = this.emu;
    const w = emu.width();
    const h = emu.height();
    const fb = new Uint8Array(this.wasm.memory.buffer, emu.framebuffer_ptr(), w * h * 4);
    this.video.draw(fb, w, h, () => {
      const ptr = emu.framebuffer_rgba(); // may grow the memory: take the buffer after
      return new Uint8Array(this.wasm.memory.buffer, ptr, w * h * 4);
    });
  },

  resize() {
    const stage = $('stage');
    const r = stage.getBoundingClientRect();
    this.video.valignTop = r.height > r.width * 1.05;
    this.video.resize(r.width, r.height, window.devicePixelRatio || 1);
    if (this.emu) this.draw();
  },

  // ---------------------------------------------------------------- machine

  /** Apply all machine options from the settings. */
  applyOptions() {
    const s = this.settings;
    for (const [k, name] of Object.entries(OPTIONS)) {
      const v = s.get(k);
      this.emu.set_option(name, typeof v === 'boolean' ? (v ? 1 : 0) : v);
    }
  },

  afterMachineChange() {
    this.video.cpuHz = this.model().cpu_hz;
    this.hub.resync();
    this.runner.resync();
    this.updateStatus();
    this.menu?.refresh();
  },

  setModel(id) {
    // On a release page, once the game has been played, a change of machine
    // loads the game again on the new one (a bare reset would leave the
    // player at the new machine's BASIC or menu, without the game).
    if (this.release && this.releasePlayed && id !== this.emu.model()) {
      this.settings.set('model', id);
      this.playRelease(id).then((ok) => { if (ok) toast(`${this.model().name}: ${this.release.title} loaded again`); });
      return;
    }
    if (!this.emu.set_model(id)) return;
    this.settings.set('model', id);
    this.afterMachineChange();
    toast(`${this.model().name}`);
  },

  reset(hard) {
    this.emu.reset(hard);
    this.afterMachineChange();
    toast(hard ? 'Power cycled' : 'Reset');
  },

  nmi() {
    this.emu.nmi();
    toast('NMI');
  },

  setPaused(p) {
    this.runner.paused = p;
    $('paused-badge').hidden = !p;
    const b = $('btn-pause');
    b.querySelector('use').setAttribute('href', p ? '#i-play' : '#i-pause');
    b.title = p ? 'Resume (F9)' : 'Pause (F9)';
    b.setAttribute('aria-label', p ? 'Resume' : 'Pause');
    if (!p) {
      this.runner.resync();
      this.audio.flush();
    }
  },

  setTurbo(on) {
    this.runner.setTurbo(on);
    $('btn-turbo').setAttribute('aria-pressed', String(on));
    toast(on ? 'Turbo CPU on' : 'Turbo CPU off');
  },

  setFastForward(on) {
    this.runner.ffToggle = on;
    $('btn-ff').setAttribute('aria-pressed', String(on));
  },

  // ---------------------------------------------------------------- files

  async openFiles(files) {
    const f = files && files[0];
    if (!f) return;
    try {
      const data = new Uint8Array(await f.arrayBuffer());
      this.loadData(f.name, data);
    } catch (e) {
      toast(`Could not read ${f.name}: ${e.message || e}`, 'error');
    }
  },

  loadData(name, data) {
    const lower = name.toLowerCase();
    if ((/\.(trd|scl|fdi|udi)$/.test(lower)) && !this.emu.has_beta128()) {
      toast('TR-DOS disks need a TR-DOS ROM: add yours under Menu > Disks (it is not included).', 'error');
      return false;
    }
    try {
      const info = JSON.parse(this.emu.load_file(name, data));
      if (info.model_changed) this.settings.set('model', info.model);
      this.afterMachineChange();
      this.audio.flush();
      showDemoHint(false);
      toast(info.message || `${name} loaded`);
      return true;
    } catch (e) {
      toast(`${name}: ${e}`, 'error');
      return false;
    }
  },

  /**
   * The built-in demo game (Menu > Play Glimmerwood, or the first-run
   * hint): the tape bundled with the app, fetched from its own origin (the
   * service worker has it cached, so this works offline), on the 128K for
   * the AY music, then opened exactly like a file the user opened (the
   * machine has just been power-cycled, so it loads at once, with fast
   * loading and fast-forward as set in the Tape menu).
   */
  async playDemo() {
    showDemoHint(false);
    this.settings.set('demoHint', false);
    let data;
    try {
      const r = await fetch(DEMO.url);
      if (!r.ok) throw new Error(`HTTP ${r.status}`);
      data = new Uint8Array(await r.arrayBuffer());
    } catch (e) {
      toast(`Could not load ${DEMO.title}: ${e.message || e}`, 'error');
      return false;
    }
    this.setModel(DEMO.model);
    if (this.runner.paused) this.setPaused(false);
    return this.loadData(DEMO.name, data);
  },

  /**
   * A release's playable page: its game's tape from the release's own
   * folder (same origin), on its model, opened like a file the user
   * opened. Called from the "Play" button: the click also starts the sound.
   */
  async playRelease(model) {
    const rel = this.release;
    const want = model || rel.model;
    $('release-play').hidden = true;
    let data;
    try {
      const r = await fetch(rel.tape);
      if (!r.ok) throw new Error(`HTTP ${r.status}`);
      data = new Uint8Array(await r.arrayBuffer());
    } catch (e) {
      if (location.protocol === 'file:') {
        showFileAdvice();
      } else {
        toast(`Could not load ${rel.title}: ${e.message || e}`, 'error');
      }
      return false;
    }
    if (this.emu.model() !== want && this.emu.set_model(want)) this.afterMachineChange();
    else this.emu.reset(true);
    if (this.runner.paused) this.setPaused(false);
    const ok = this.loadData(rel.name, data);
    if (ok) this.releasePlayed = true;
    $('screen').focus({ preventScroll: true });
    return ok;
  },

  download(bytes, name, type = 'application/octet-stream') {
    const blob = bytes instanceof Blob ? bytes : new Blob([bytes], { type });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = name;
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10000);
  },

  stamp() {
    const d = new Date();
    const p = (n) => String(n).padStart(2, '0');
    return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
  },

  /** The picture (border as shown) as a PNG blob; `scale` < 1 for thumbnails. */
  async picturePng(scale = 1) {
    const emu = this.emu;
    const w = emu.width();
    const h = emu.height();
    const ptr = emu.framebuffer_rgba(); // may grow the memory: take the buffer after
    const rgba = new Uint8ClampedArray(this.wasm.memory.buffer, ptr, w * h * 4).slice();
    const full = document.createElement('canvas');
    full.width = w;
    full.height = h;
    full.getContext('2d').putImageData(new ImageData(rgba, w, h), 0, 0);
    const k = w / FB_W;
    const [cx, cy, cw, ch] = borderCrop(this.settings.get('border'));
    const out = document.createElement('canvas');
    out.width = Math.round(cw * k * scale);
    out.height = Math.round(ch * scale);
    const c = out.getContext('2d');
    c.imageSmoothingEnabled = scale < 1;
    c.drawImage(full, cx * k, cy, cw * k, ch, 0, 0, out.width, out.height);
    return new Promise((resolve) => out.toBlob(resolve, 'image/png'));
  },

  async screenshot() {
    const png = await this.picturePng(1);
    if (png) {
      this.download(png, `ferrite-${this.stamp()}.png`);
      toast('Screenshot saved');
    }
  },

  exportSnapshot(fmt) {
    try {
      this.download(this.emu.save_snapshot(fmt), `ferrite-${this.stamp()}.${fmt}`);
    } catch (e) {
      toast(String(e), 'error');
    }
  },

  /** Collect what the program SAVEd to tape (offered as a .tap download). */
  collectSavedTape() {
    const t = this.emu.take_saved_tape();
    if (!t || !t.length) return;
    const prev = this.savedTape;
    if (prev) {
      const both = new Uint8Array(prev.length + t.length);
      both.set(prev);
      both.set(t, prev.length);
      this.savedTape = both;
    } else {
      this.savedTape = t;
    }
    toast('Saved to tape', 'info', { label: 'Download .tap', run: () => this.downloadSavedTape() });
    this.menu?.refresh();
  },

  downloadSavedTape() {
    if (this.savedTape) this.download(this.savedTape, `ferrite-saved-${this.stamp()}.tap`);
  },

  // ---------------------------------------------------------------- states

  async saveSlot(slot) {
    try {
      const data = this.emu.save_state();
      const thumb = await this.picturePng(0.5);
      const rec = { data, time: Date.now(), model: this.emu.model(), thumb: thumb ? new Uint8Array(await thumb.arrayBuffer()) : null };
      await db.put('states', String(slot), rec);
      toast(`Saved to slot ${slot}`);
      this.menu?.refreshSlots();
    } catch (e) {
      toast(`Could not save: ${e.message || e}`, 'error');
    }
  },

  async loadSlot(slot) {
    try {
      const rec = await db.get('states', String(slot));
      if (!rec) {
        toast(`Slot ${slot} is empty`);
        return;
      }
      this.emu.load_state(rec.data);
      this.settings.set('model', this.emu.model());
      this.afterMachineChange();
      this.audio.flush();
      showDemoHint(false);
      toast(`Loaded slot ${slot}`);
    } catch (e) {
      toast(`Could not load: ${e.message || e}`, 'error');
    }
  },

  async deleteSlot(slot) {
    try {
      await db.del('states', String(slot));
      this.menu?.refreshSlots();
    } catch (e) {
      toast(String(e), 'error');
    }
  },

  async autosave() {
    // A release's page never replaces the app's resumable session.
    if (!this.emu || !this.settings.get('resume') || this.release) return;
    try {
      await db.put('states', AUTOSAVE_KEY, { data: this.emu.save_state(), time: Date.now(), model: this.emu.model() });
    } catch {
      /* storage unavailable */
    }
  },

  // ---------------------------------------------------------------- TR-DOS

  async setTrdosRom(file) {
    const rom = new Uint8Array(await file.arrayBuffer());
    if (rom.length !== 16384) {
      toast(`A TR-DOS ROM is 16384 bytes (this file has ${rom.length})`, 'error');
      return;
    }
    try {
      this.emu.attach_beta128(rom);
      await db.put('files', TRDOS_KEY, rom).catch(() => {});
      this.afterMachineChange();
      toast('Beta 128 attached: open a .trd or .scl disk to boot it');
    } catch (e) {
      toast(String(e), 'error');
    }
  },

  async removeTrdos() {
    this.emu.detach_beta128();
    await db.del('files', TRDOS_KEY).catch(() => {});
    this.afterMachineChange();
    toast('Beta 128 removed');
  },

  // ---------------------------------------------------------------- status

  updateStatus() {
    const m = this.model();
    $('st-model').textContent = m.name.replace('ZX Spectrum ', '');
    const t = this.emu.tape_summary();
    const tapeEl = $('st-tape');
    if (t.length) {
      tapeEl.hidden = false;
      $('st-tape-text').textContent = `${t[1] + 1 > t[0] ? t[0] : t[1] + 1}/${t[0]}`;
      tapeEl.classList.toggle('playing', t[2] === 1);
      tapeEl.style.opacity = t[2] === 1 ? '1' : '.55';
      tapeEl.title = t[2] === 1 ? 'Tape playing' : 'Tape stopped';
    } else {
      tapeEl.hidden = true;
    }
    $('st-disk').hidden = !this.emu.disk_active();
    const r = this.runner;
    let speed = '';
    if (r.paused) speed = 'paused';
    else if (r.fastForward) speed = `${Math.round((r.fps / m.hz) * 100)}%`;
    else if (this.emu.cpu_speed() > 1) speed = `CPU ×${this.emu.cpu_speed()}`;
    $('st-speed').textContent = speed;
    if (this.settings.get('stats')) {
      const a = this.audio;
      $('stats').textContent = [
        `emulated ${r.fps.toFixed(1)} fps (machine ${m.hz.toFixed(2)} Hz)`,
        `display  ${r.disp ? (1 / r.disp).toFixed(1) : '?'} Hz${r.locked ? ' (locked)' : ''}`,
        `frame    ${r.frameMs.toFixed(2)} ms  cpu ×${this.emu.cpu_speed()}`,
        a.running
          ? `audio    ${a.queuedMs.toFixed(0)} ms queued, avg ${a.avgMs.toFixed(1)} (target ${a.latencyMs}), rate ${(a.correction * 1e6).toFixed(0)} ppm\n         ${a.stats.underruns} underruns, ${a.stats.skipped} skips, ${a.deviceRate} Hz`
          : `audio    ${a.error ? 'error: ' + a.error : 'not started'}`,
        `video    ${this.video.kind}, ${this.settings.get('filter')}`,
      ].join('\n');
    }
  },
};

// -------------------------------------------------------------------- toasts

export function toast(text, kind = 'info', action = null) {
  const box = $('toasts');
  const t = document.createElement('div');
  t.className = `toast ${kind}`;
  const span = document.createElement('span');
  span.textContent = text;
  t.append(span);
  if (action) {
    const b = document.createElement('button');
    b.className = 'btn primary';
    b.textContent = action.label;
    b.addEventListener('click', () => {
      action.run();
      t.remove();
    });
    t.append(b);
  }
  box.append(t);
  while (box.children.length > 3) box.firstChild.remove();
  setTimeout(() => t.remove(), action ? 8000 : kind === 'error' ? 6000 : 2600);
}

// -------------------------------------------------------------------- release page

/** Opened from the disk and the browser will not load from files: say what to do. */
function showFileAdvice() {
  const sp = $('splash');
  sp.hidden = false;
  sp.classList.add('error');
  $('splash-text').textContent = FILE_ADVICE;
}

/** A release's page: "Play <title>" over the picture until clicked. */
function setupReleasePlay(rel) {
  document.title = `${rel.title} — play`;
  $('release-title').textContent = `Play ${rel.title}`;
  const el = $('release-play');
  el.hidden = false;
  el.addEventListener('click', () => app.playRelease());
}

// -------------------------------------------------------------------- demo hint

/** The "Play Glimmerwood" hint over the picture (first run / nothing loaded). */
function showDemoHint(on) {
  const el = $('demo-hint');
  if (el) el.hidden = !on;
}

function setupDemoHint(show) {
  const done = () => $('screen').focus({ preventScroll: true });
  $('demo-play').addEventListener('click', () => {
    app.playDemo();
    done();
  });
  $('demo-close').addEventListener('click', () => {
    showDemoHint(false);
    app.settings.set('demoHint', false);
    done();
  });
  showDemoHint(show);
}

// -------------------------------------------------------------------- layout

function applyPanels() {
  const s = app.settings;
  const kb = s.get('showKeyboard') ?? app.coarse;
  const joy = s.get('showJoystick');
  $('zxkb').hidden = !kb;
  $('joypad').hidden = !joy;
  $('panel').classList.toggle('empty', !kb && !joy);
  $('app').classList.toggle('landscape-joy', joy);
  $('app').classList.toggle('kb-on', kb);
  $('btn-keyboard').setAttribute('aria-pressed', String(kb));
  $('btn-joystick').setAttribute('aria-pressed', String(joy));
  requestAnimationFrame(() => app.resize());
}

function applyVideo() {
  for (const k of VIDEO_KEYS) app.video.opts[k] = app.settings.get(k);
  $('stats').hidden = !app.settings.get('stats');
  if (app.emu) app.draw();
}

function applyInput() {
  const s = app.settings;
  app.keyboard.mode = s.get('keyboardMode');
  app.keyboard.joystick = s.get('cursorJoystick');
  app.keyboard.fire = s.get('fireKey');
  releaseKeyboard();
  app.hub.setJoyKind(s.get('joystick'));
}

function applySound() {
  const s = app.settings;
  app.audio.setVolume(s.get('volume'));
  app.audio.setMuted(!s.get('sound'));
  app.audio.setLatency(s.get('latency'));
}

// -------------------------------------------------------------------- input

function isFormField(t) {
  return t instanceof HTMLElement && (t.isContentEditable || /^(INPUT|SELECT|TEXTAREA)$/.test(t.tagName) || !!t.closest('.drawer'));
}

function hotkey(e) {
  const shift = e.shiftKey;
  const r = app.runner;
  switch (e.code) {
    case 'F1': app.menu.toggle(); return true;
    case 'F2': app.saveSlot(1); return true;
    case 'F3': app.loadSlot(1); return true;
    case 'F4': app.menu.open('tape'); return true;
    case 'F5': {
      const t = app.emu.tape_summary();
      if (!t.length) toast('No tape inserted');
      else if (t[2]) { app.emu.tape_stop(); toast('Tape stopped'); } else { app.emu.tape_play(); toast('Tape playing'); }
      return true;
    }
    case 'F6': if (shift) app.nmi(); return true;
    case 'F7': if (shift) app.setFastForward(!r.ffToggle); else r.ffHold = true; return true;
    case 'F8': return true;
    case 'F9': if (shift) app.setTurbo(!r.turbo); else app.setPaused(!r.paused); return true;
    case 'F10': app.reset(shift); return true;
    case 'F11': toggleFullscreen(); return true;
    case 'F12':
      if (shift) app.settings.set('stats', !app.settings.get('stats'));
      else app.screenshot();
      return true;
    default: return false;
  }
}

function keyEvent(e, pressed) {
  if (pressed && e.code === 'Escape' && app.menu.isOpen()) {
    e.preventDefault();
    app.menu.close();
    return;
  }
  if (pressed && isFormField(e.target)) return;
  // Enter/Space on a focused button press the button.
  if (pressed && e.target instanceof HTMLButtonElement && (e.code === 'Enter' || e.code === 'Space')) return;
  if (e.metaKey) {
    // Cmd+key never reaches the Spectrum (Cmd+O opens a file on macOS).
    if (pressed && e.code === 'KeyO') {
      e.preventDefault();
      $('file-input').click();
    }
    return;
  }
  if (pressed && !e.repeat && /^F([1-9]|1[0-2])$/.test(e.code)) {
    hotkey(e);
    e.preventDefault();
    return;
  }
  if (!pressed && e.code === 'F7') app.runner.ffHold = false;
  if (e.repeat) {
    e.preventDefault();
    return;
  }
  const handled = app.keyboard.event(e.code, e.key, pressed);
  if (handled) {
    e.preventDefault();
    syncKeyboard();
  }
}

// Keys held on the PC keyboard. Releases are kept for at least 2 frames
// after the press so that even an instantaneous key event (some soft
// keyboards, automation) is seen by the ROM's once-per-frame scan.
let kbdHeld = new Set();

function syncKeyboard() {
  const st = app.keyboard.state();
  for (const k of st.keys) if (!kbdHeld.has(k)) app.hub.press('kbd', k);
  for (const k of kbdHeld) if (!st.keys.has(k)) app.hub.release('kbd', k, 2);
  kbdHeld = new Set(st.keys);
  app.hub.setJoy('kbd', st.joy);
}

function releaseKeyboard() {
  app.keyboard.releaseAll();
  kbdHeld = new Set();
  app.hub.releaseSource('kbd');
}

function toggleFullscreen() {
  const el = document.documentElement;
  if (document.fullscreenElement || document.webkitFullscreenElement) {
    (document.exitFullscreen || document.webkitExitFullscreen).call(document);
  } else {
    const req = el.requestFullscreen || el.webkitRequestFullscreen;
    if (req) {
      Promise.resolve(req.call(el, { navigationUI: 'hide' })).catch(() => toast('Full screen is not available here', 'error'));
    }
  }
}

function startAudioOnGesture() {
  const go = () => {
    if (!app.settings.get('sound')) return;
    if (app.audio.running) return;
    app.audio.start().then((ok) => {
      $('sound-hint').hidden = ok || !app.audio.supported;
      if (!ok && app.audio.error) toast(`Sound unavailable: ${app.audio.error}`, 'error');
    });
  };
  for (const ev of ['pointerdown', 'keydown', 'touchend']) window.addEventListener(ev, go, { capture: true, passive: true });
  app.audio.onstate = (st) => {
    $('sound-hint').hidden = st === 'running' || !app.settings.get('sound') || app.runner.hidden;
  };
}

function setupDragDrop() {
  let depth = 0;
  const drop = $('drop');
  window.addEventListener('dragenter', (e) => {
    if (!e.dataTransfer || ![...e.dataTransfer.types].includes('Files')) return;
    e.preventDefault();
    depth++;
    drop.hidden = false;
  });
  window.addEventListener('dragover', (e) => {
    if (!e.dataTransfer) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = 'copy';
  });
  window.addEventListener('dragleave', () => {
    depth = Math.max(0, depth - 1);
    if (!depth) drop.hidden = true;
  });
  window.addEventListener('drop', (e) => {
    e.preventDefault();
    depth = 0;
    drop.hidden = true;
    if (e.dataTransfer && e.dataTransfer.files.length) app.openFiles(e.dataTransfer.files);
  });
}

function setupMouse() {
  // Kempston mouse: click the picture to capture the pointer (Esc releases).
  const canvas = $('screen');
  let buttons = 0;
  canvas.addEventListener('click', () => {
    if (app.settings.get('kempstonMouse') && !app.coarse && document.pointerLockElement !== canvas) {
      canvas.requestPointerLock?.();
    }
  });
  const btn = (e) => (e.buttons & 1 ? 1 : 0) | (e.buttons & 2 ? 2 : 0) | (e.buttons & 4 ? 4 : 0);
  document.addEventListener('mousemove', (e) => {
    if (document.pointerLockElement !== canvas) return;
    buttons = btn(e);
    app.emu.mouse(Math.round(e.movementX / 2), Math.round(e.movementY / 2), buttons);
  });
  for (const ev of ['mousedown', 'mouseup']) {
    document.addEventListener(ev, (e) => {
      if (document.pointerLockElement !== canvas) return;
      buttons = btn(e);
      app.emu.mouse(0, 0, buttons);
    });
  }
  canvas.addEventListener('contextmenu', (e) => {
    if (document.pointerLockElement === canvas) e.preventDefault();
  });
}

function setupLifecycle() {
  const hide = () => {
    app.runner.hidden = true;
    app.audio.suspend();
    releaseKeyboard();
    app.hub.releaseAll();
    app.autosave();
  };
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) hide();
    else {
      app.runner.hidden = false;
      app.runner.resync();
      app.audio.resume();
    }
  });
  window.addEventListener('pagehide', () => app.autosave());
  window.addEventListener('blur', releaseKeyboard);
}

function setupServiceWorker() {
  // A release's page is part of the release's folder, not the installable app.
  if (!('serviceWorker' in navigator) || location.protocol === 'file:' || app.release) return;
  // Reload only for an update the user accepted (the first install also
  // changes the controller, through clients.claim()).
  let updating = false;
  navigator.serviceWorker.register('sw.js').then((reg) => {
    const offer = (w) => {
      toast('An update is ready', 'info', {
        label: 'Reload',
        run: () => {
          updating = true;
          w.postMessage({ type: 'skip-waiting' });
        },
      });
    };
    if (reg.waiting && navigator.serviceWorker.controller) offer(reg.waiting);
    reg.addEventListener('updatefound', () => {
      const w = reg.installing;
      w?.addEventListener('statechange', () => {
        if (w.state === 'installed' && navigator.serviceWorker.controller) offer(w);
      });
    });
  }).catch((e) => console.warn('service worker:', e));
  let reloading = false;
  navigator.serviceWorker.addEventListener('controllerchange', () => {
    if (reloading || !updating) return;
    reloading = true;
    app.autosave().finally(() => location.reload());
  });
}

function setupLaunchQueue() {
  // Files opened with the installed app (manifest file_handlers).
  if ('launchQueue' in window) {
    window.launchQueue.setConsumer(async (params) => {
      if (!params.files || !params.files.length) return;
      const f = await params.files[0].getFile();
      app.openFiles([f]);
    });
  }
}

function wireToolbar() {
  const s = app.settings;
  $('btn-open').addEventListener('click', () => $('file-input').click());
  $('file-input').addEventListener('change', (e) => {
    app.openFiles(e.target.files);
    e.target.value = '';
  });
  $('btn-pause').addEventListener('click', () => app.setPaused(!app.runner.paused));
  $('btn-reset').addEventListener('click', () => app.reset(false));
  $('btn-turbo').addEventListener('click', () => app.setTurbo(!app.runner.turbo));
  $('btn-ff').addEventListener('click', () => app.setFastForward(!app.runner.ffToggle));
  $('btn-shot').addEventListener('click', () => app.screenshot());
  $('btn-keyboard').addEventListener('click', () => s.set('showKeyboard', !(s.get('showKeyboard') ?? app.coarse)));
  $('btn-joystick').addEventListener('click', () => s.set('showJoystick', !s.get('showJoystick')));
  const fs = $('btn-fullscreen');
  if (!(document.fullscreenEnabled || document.webkitFullscreenEnabled)) fs.hidden = true;
  fs.addEventListener('click', toggleFullscreen);
  // Toolbar buttons must not keep the keyboard focus (Space/Enter would
  // press them again instead of reaching the Spectrum).
  for (const b of document.querySelectorAll('.toolbar .tb')) b.addEventListener('pointerup', () => b.blur());
}

// -------------------------------------------------------------------- start

async function main() {
  setupServiceWorker();
  const s = app.settings;
  try {
    app.wasm = await init();
  } catch (e) {
    if (location.protocol === 'file:') {
      showFileAdvice();
      return;
    }
    const sp = $('splash');
    sp.classList.add('error');
    $('splash-text').textContent = `Could not start the emulator: ${e.message || e}. A browser with WebAssembly is needed.`;
    return;
  }
  app.version = version();
  app.models = JSON.parse(models());
  const rel = app.release;
  app.emu = new Emu(rel ? rel.model : s.get('model'));
  app.emu.set_sample_rate(48000);
  app.applyOptions();
  try {
    const rom = await db.get('files', TRDOS_KEY);
    if (rom) app.emu.attach_beta128(rom);
  } catch {
    /* storage unavailable */
  }
  let resumed = false;
  if (s.get('resume') && !rel) {
    try {
      const rec = await db.get('states', AUTOSAVE_KEY);
      if (rec && rec.data) {
        app.emu.load_state(rec.data);
        s.set('model', app.emu.model());
        resumed = true;
      }
    } catch {
      /* no saved session, or it does not load: start fresh */
    }
  }
  app.video = new Video($('screen'));
  app.video.cpuHz = app.model().cpu_hz;
  app.hub.attach(app.emu);
  app.gamepads = new Gamepads(app.hub);
  app.runner = new Runner(app);
  new TouchKeyboard($('zxkb'), app.hub, s);
  new TouchJoystick($('joypad'), $('joy-left'), $('joy-right'), app.hub, s);
  app.menu = buildMenu(app, $('menu'), $('menu-body'), $('scrim'));

  applyVideo();
  applyInput();
  applySound();
  applyPanels();
  s.onChange((k) => {
    if (VIDEO_KEYS.includes(k) || k === 'stats') applyVideo();
    if (['keyboardMode', 'cursorJoystick', 'fireKey', 'joystick'].includes(k)) applyInput();
    if (['volume', 'sound', 'latency'].includes(k)) applySound();
    if (k === 'sound' && s.get('sound')) app.audio.start();
    if (['showKeyboard', 'showJoystick'].includes(k)) applyPanels();
    if (k in OPTIONS) app.applyOptions();
    if (k === 'turboSpeed' && app.runner.turbo) app.runner.setTurbo(true);
    if (k === 'resume' && !s.get('resume')) db.del('states', AUTOSAVE_KEY).catch(() => {});
  });

  wireToolbar();
  // Offered until it is played or dismissed, when the app starts fresh (no
  // resumed session); a file opened meanwhile hides it.
  setupDemoHint(!resumed && !rel && s.get('demoHint'));
  if (rel) setupReleasePlay(rel);
  window.addEventListener('keydown', (e) => keyEvent(e, true));
  window.addEventListener('keyup', (e) => keyEvent(e, false));
  startAudioOnGesture();
  setupDragDrop();
  setupMouse();
  setupLifecycle();
  setupLaunchQueue();
  persistStorage();
  window.addEventListener('gamepadconnected', (e) => {
    const kind = ['Kempston', 'Sinclair 1', 'Sinclair 2', 'Cursor', 'Fuller'][s.get('joystick')];
    toast(`Gamepad connected (${kind} joystick): ${e.gamepad.id.replace(/\s*\(.*\)\s*$/, '')}`);
  });

  new ResizeObserver(() => app.resize()).observe($('stage'));
  window.addEventListener('orientationchange', () => setTimeout(() => app.resize(), 250));
  app.resize();
  app.runner.start();
  app.runner.onFrames(() => {});
  setInterval(() => {
    if (!app.runner.running) return;
    app.updateStatus();
    app.collectSavedTape();
  }, 300);
  app.updateStatus();
  $('splash').hidden = true;
  // A release's page says "with sound" on its Play button instead.
  $('sound-hint').hidden = !!rel || !(s.get('sound') && app.audio.supported);
  $('screen').focus({ preventScroll: true });
  // For tests and the console.
  window.ferrite = app;
}

main();
