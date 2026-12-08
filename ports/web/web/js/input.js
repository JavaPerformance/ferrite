// Input hub: every input source (PC keyboard, on-screen keyboard, gamepads,
// touch joystick, typing helpers) owns a set of held Spectrum keys and a set
// of joystick bits. The hub sends the machine only the changes of their
// union, so sources never fight over a key. Touch presses are held for at
// least a few emulated frames (the ROM scans the keyboard once per frame, so
// a quick tap could otherwise fall between two scans).

import { K } from './keys.js';

export class InputHub {
  constructor() {
    this.emu = null;
    this.keys = new Map(); // source -> Set(key index)
    this.joys = new Map(); // source -> bits
    this.sent = new Uint8Array(40);
    this.joyKind = 0;
    this.joySent = 0;
    this.frame = 0;
    this.pressedAt = new Map(); // "source:key" -> frame
    this.pending = []; // deferred releases {source, key, frame}
    this.listeners = [];
  }

  attach(emu) {
    this.emu = emu;
    this.sent.fill(0);
    this.joySent = 0;
    this.flush();
  }

  /** Called when the visible key state changes (for the on-screen keyboard). */
  onChange(fn) {
    this.listeners.push(fn);
  }

  setKeys(source, keys) {
    this.keys.set(source, new Set(keys));
    this.flush();
  }

  press(source, key) {
    let s = this.keys.get(source);
    if (!s) this.keys.set(source, (s = new Set()));
    s.add(key);
    this.pressedAt.set(source + ':' + key, this.frame);
    this.pending = this.pending.filter((p) => !(p.source === source && p.key === key));
    this.flush();
  }

  /**
   * Release, but not before `minFrames` frames since the press, nor before
   * frame `notBefore`. Returns the frame at which the key goes up.
   */
  release(source, key, minFrames = 0, notBefore = 0) {
    const at = this.pressedAt.get(source + ':' + key) ?? -1e9;
    const due = Math.max(at + minFrames, notBefore);
    this.pending = this.pending.filter((p) => !(p.source === source && p.key === key));
    if (due > this.frame) {
      this.pending.push({ source, key, frame: due });
      return due;
    }
    this.keys.get(source)?.delete(key);
    this.flush();
    return this.frame;
  }

  isHeld(source, key) {
    return this.keys.get(source)?.has(key) ?? false;
  }

  setJoy(source, bits) {
    if ((this.joys.get(source) ?? 0) === bits) return;
    this.joys.set(source, bits);
    this.flush();
  }

  /** 0 Kempston, 1 Sinclair 1, 2 Sinclair 2, 3 Cursor, 4 Fuller. */
  setJoyKind(kind) {
    if (kind === this.joyKind) return;
    if (this.emu && this.joySent) this.emu.joystick(this.joyKind, 0);
    this.joyKind = kind;
    this.joySent = 0;
    this.flush();
  }

  releaseSource(source) {
    this.keys.delete(source);
    this.joys.delete(source);
    this.pending = this.pending.filter((p) => p.source !== source);
    this.flush();
  }

  releaseAll() {
    this.keys.clear();
    this.joys.clear();
    this.pending = [];
    this.flush();
  }

  /** One emulated frame is about to run. */
  tick() {
    this.frame++;
    if (this.pending.length) {
      const due = this.pending.filter((p) => p.frame <= this.frame);
      if (due.length) {
        this.pending = this.pending.filter((p) => p.frame > this.frame);
        for (const p of due) this.keys.get(p.source)?.delete(p.key);
        this.flush();
      }
    }
  }

  /** The machine was reset or replaced: send the held state again. */
  resync() {
    this.sent.fill(0);
    this.joySent = 0;
    this.emu?.release_all_keys();
    this.flush();
  }

  flush() {
    const want = new Uint8Array(40);
    for (const s of this.keys.values()) for (const k of s) want[k] = 1;
    let joy = 0;
    for (const b of this.joys.values()) joy |= b;
    let changed = false;
    if (this.emu) {
      for (let i = 0; i < 40; i++) {
        if (want[i] !== this.sent[i]) {
          this.emu.key(i, want[i] === 1);
          changed = true;
        }
      }
      if (joy !== this.joySent) this.emu.joystick(this.joyKind, joy);
    }
    this.sent = want;
    this.joySent = joy;
    if (changed || !this.emu) for (const fn of this.listeners) fn(want);
  }
}

/** Gamepad API → joystick bits (+ Start = ENTER, Back/Select = SPACE). */
export class Gamepads {
  constructor(hub) {
    this.hub = hub;
    this.deadzone = 0.4;
    this.enabled = typeof navigator !== 'undefined' && 'getGamepads' in navigator;
    this.count = 0;
    this.lastKeys = '';
  }

  poll() {
    if (!this.enabled) return;
    let pads;
    try {
      pads = navigator.getGamepads();
    } catch {
      return;
    }
    let bits = 0;
    const keys = [];
    let n = 0;
    for (const p of pads) {
      if (!p || !p.connected) continue;
      n++;
      const b = (i) => p.buttons[i] && (p.buttons[i].pressed || p.buttons[i].value > 0.5);
      const x = p.axes[0] ?? 0;
      const y = p.axes[1] ?? 0;
      const dz = this.deadzone;
      if (b(15) || x > dz) bits |= 1;
      if (b(14) || x < -dz) bits |= 2;
      if (b(13) || y > dz) bits |= 4;
      if (b(12) || y < -dz) bits |= 8;
      for (const i of [0, 1, 2, 3, 4, 5, 6, 7]) if (b(i)) bits |= 16;
      if (b(9)) keys.push(K.ENTER);
      if (b(8)) keys.push(K.SPACE);
    }
    this.count = n;
    this.hub.setJoy('gamepad', bits);
    const ks = keys.join(',');
    if (ks !== this.lastKeys) {
      this.lastKeys = ks;
      this.hub.setKeys('gamepad', keys);
    }
  }
}
