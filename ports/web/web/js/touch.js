// On-screen Spectrum keyboard and touch joystick.
//
// The keyboard is an original flat design: every key shows its legend, the
// BASIC keyword it types in K mode (above) and its SYMBOL SHIFT character
// (beside). CAPS SHIFT and SYMBOL SHIFT can be held with a second finger, or
// tapped: a tapped shift stays down ("latched") until the next key has been
// released; tapping CAPS SHIFT then SYMBOL SHIFT enters extended mode.

import { K, JOY } from './keys.js';

const MIN_HOLD = 3; // frames a tap keeps a key down

// [legend, keyword, symbol, key]
const ROWS = [
  [['1', 'EDIT', '!', K.N1], ['2', 'CAPS LK', '@', K.N2], ['3', 'TRUE VID', '#', K.N3], ['4', 'INV VID', '$', K.N4],
    ['5', '←', '%', K.N5], ['6', '↓', '&', K.N6], ['7', '↑', "'", K.N7], ['8', '→', '(', K.N8],
    ['9', 'GRAPH', ')', K.N9], ['0', 'DELETE', '_', K.N0]],
  [['Q', 'PLOT', '<=', K.Q], ['W', 'DRAW', '<>', K.W], ['E', 'REM', '>=', K.E], ['R', 'RUN', '<', K.R],
    ['T', 'RAND', '>', K.T], ['Y', 'RETURN', 'AND', K.Y], ['U', 'IF', 'OR', K.U], ['I', 'INPUT', 'AT', K.I],
    ['O', 'POKE', ';', K.O], ['P', 'PRINT', '"', K.P]],
  [['A', 'NEW', 'STOP', K.A], ['S', 'SAVE', 'NOT', K.S], ['D', 'DIM', 'STEP', K.D], ['F', 'FOR', 'TO', K.F],
    ['G', 'GO TO', 'THEN', K.G], ['H', 'GO SUB', '↑', K.H], ['J', 'LOAD', '-', K.J], ['K', 'LIST', '+', K.K],
    ['L', 'LET', '=', K.L], ['ENTER', '', '', K.ENTER]],
  [['CAPS', 'SHIFT', '', K.CAPS], ['Z', 'COPY', ':', K.Z], ['X', 'CLEAR', '£', K.X], ['C', 'CONT', '?', K.C],
    ['V', 'CLS', '/', K.V], ['B', 'BORDER', '*', K.B], ['N', 'NEXT', ',', K.N], ['M', 'PAUSE', '.', K.M],
    ['SYM', 'SHIFT', '', K.SYM], ['SPACE', 'BREAK', '', K.SPACE]],
];

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

function vibrate(on) {
  if (on && navigator.vibrate) {
    try {
      navigator.vibrate(8);
    } catch {
      /* not allowed */
    }
  }
}

export class TouchKeyboard {
  constructor(root, hub, settings) {
    this.root = root;
    this.hub = hub;
    this.settings = settings;
    this.buttons = new Map(); // key -> button
    this.latched = new Set();
    this.shiftHeld = new Map(); // shift key -> {alone, wasLatched}
    this.build();
    hub.onChange((want) => this.show(want));
  }

  build() {
    this.root.textContent = '';
    for (const row of ROWS) {
      const r = el('div', 'row');
      for (const [legend, kw, sym, key] of row) {
        const b = el('button');
        b.type = 'button';
        const shift = key === K.CAPS || key === K.SYM;
        if (shift) b.classList.add('mod');
        if (key === K.ENTER || key === K.SPACE) b.classList.add('wide');
        if (sym) b.classList.add('has-sym');
        b.setAttribute('aria-label', shift ? `${legend} shift` : legend);
        if (kw) b.append(el('span', 'kw', kw));
        b.append(el('span', 'main', legend));
        if (sym) b.append(el('span', 'sym', sym));
        b.addEventListener('pointerdown', (e) => this.down(e, b, key));
        b.addEventListener('pointerup', (e) => this.up(e, key));
        b.addEventListener('pointercancel', (e) => this.up(e, key));
        b.addEventListener('contextmenu', (e) => e.preventDefault());
        this.buttons.set(key, b);
        r.append(b);
      }
      this.root.append(r);
    }
  }

  down(e, b, key) {
    e.preventDefault();
    try {
      b.setPointerCapture(e.pointerId);
    } catch {
      /* synthetic event */
    }
    vibrate(this.settings.get('vibrate'));
    const shift = key === K.CAPS || key === K.SYM;
    if (shift) {
      const wasLatched = this.latched.delete(key);
      this.shiftHeld.set(key, { alone: true, wasLatched });
      this.hub.press('osk', key);
    } else {
      for (const s of this.shiftHeld.values()) s.alone = false;
      this.hub.press('osk', key);
    }
    this.refreshLatch();
  }

  up(e, key) {
    e.preventDefault();
    const shift = key === K.CAPS || key === K.SYM;
    if (shift) {
      const h = this.shiftHeld.get(key);
      this.shiftHeld.delete(key);
      if (!h) return;
      if (h.alone && !h.wasLatched) {
        // Tapped on its own: keep it down for the next key.
        this.latched.add(key);
        if (this.latched.has(K.CAPS) && this.latched.has(K.SYM)) {
          // Both shifts: extended mode. Release them (after the ROM saw them).
          for (const k of this.latched) this.hub.release('osk', k, MIN_HOLD);
          this.latched.clear();
        }
      } else {
        this.hub.release('osk', key, MIN_HOLD);
      }
    } else {
      // Latched shifts go up together with the key, never before it.
      const due = this.hub.release('osk', key, MIN_HOLD);
      for (const k of this.latched) {
        if (!this.shiftHeld.has(k)) this.hub.release('osk', k, MIN_HOLD, due);
      }
      this.latched.clear();
    }
    this.refreshLatch();
  }

  refreshLatch() {
    for (const k of [K.CAPS, K.SYM]) this.buttons.get(k).classList.toggle('latched', this.latched.has(k));
  }

  /** Highlight the keys the machine sees pressed (from any source). */
  show(want) {
    for (const [k, b] of this.buttons) b.classList.toggle('down', want[k] === 1 && !this.latched.has(k));
  }
}

/** A d-pad: 8 directions from the touch position; the nub follows the finger. */
class DPad {
  constructor(root, hub, source, settings) {
    this.hub = hub;
    this.source = source;
    this.settings = settings;
    this.el = el('div', 'dpad');
    this.nub = el('div', 'nub');
    this.el.append(this.nub);
    this.el.setAttribute('aria-label', 'Joystick directions');
    this.pointer = null;
    this.bits = 0;
    this.el.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      if (this.pointer !== null) return;
      this.pointer = e.pointerId;
      try {
        this.el.setPointerCapture(e.pointerId);
      } catch {
        /* synthetic event */
      }
      this.el.classList.add('active');
      this.move(e);
    });
    this.el.addEventListener('pointermove', (e) => {
      if (e.pointerId === this.pointer) this.move(e);
    });
    const end = (e) => {
      if (e.pointerId !== this.pointer) return;
      this.pointer = null;
      this.el.classList.remove('active');
      this.nub.style.transform = '';
      this.set(0);
    };
    this.el.addEventListener('pointerup', end);
    this.el.addEventListener('pointercancel', end);
    this.el.addEventListener('contextmenu', (e) => e.preventDefault());
    root.append(this.el);
  }

  move(e) {
    const r = this.el.getBoundingClientRect();
    const half = r.width / 2;
    let dx = (e.clientX - (r.left + half)) / half;
    let dy = (e.clientY - (r.top + r.height / 2)) / half;
    const d = Math.hypot(dx, dy);
    let bits = 0;
    if (d > 0.22) {
      // 8 sectors of 45 degrees.
      const a = Math.atan2(dy, dx); // 0 = right, +pi/2 = down
      const sector = Math.round(a / (Math.PI / 4)) & 7;
      bits = [JOY.RIGHT, JOY.RIGHT | JOY.DOWN, JOY.DOWN, JOY.DOWN | JOY.LEFT, JOY.LEFT, JOY.LEFT | JOY.UP, JOY.UP, JOY.UP | JOY.RIGHT][sector];
    }
    if (d > 1) {
      dx /= d;
      dy /= d;
    }
    this.nub.style.transform = `translate(${dx * 70}%, ${dy * 70}%)`;
    this.set(bits);
  }

  set(bits) {
    if (bits !== this.bits) {
      if (bits & ~this.bits) vibrate(this.settings.get('vibrate'));
      this.bits = bits;
      this.hub.setJoy(this.source, bits);
    }
  }
}

function fireButton(root, hub, source, settings) {
  const b = el('button', 'fire', 'FIRE');
  b.type = 'button';
  const set = (on) => {
    b.classList.toggle('down', on);
    hub.setJoy(source, on ? JOY.FIRE : 0);
  };
  b.addEventListener('pointerdown', (e) => {
    e.preventDefault();
    try {
      b.setPointerCapture(e.pointerId);
    } catch {
      /* synthetic event */
    }
    vibrate(settings.get('vibrate'));
    set(true);
  });
  b.addEventListener('pointerup', () => set(false));
  b.addEventListener('pointercancel', () => set(false));
  b.addEventListener('contextmenu', (e) => e.preventDefault());
  root.append(b);
  return b;
}

const QUICK = [['1', K.N1], ['2', K.N2], ['3', K.N3], ['4', K.N4], ['5', K.N5], ['0', K.N0], ['SPACE', K.SPACE], ['ENTER', K.ENTER]];

/** The joystick panel (portrait) and the side overlays (landscape). */
export class TouchJoystick {
  constructor(panel, left, right, hub, settings) {
    this.hub = hub;
    new DPad(panel, hub, 'tj-pad', settings);
    const quick = el('div', 'quick');
    for (const [label, key] of QUICK) {
      const b = el('button', null, label);
      b.type = 'button';
      b.addEventListener('pointerdown', (e) => {
        e.preventDefault();
        try {
          b.setPointerCapture(e.pointerId);
        } catch {
          /* synthetic event */
        }
        b.classList.add('down');
        vibrate(settings.get('vibrate'));
        hub.press('tj-quick', key);
      });
      const up = () => {
        b.classList.remove('down');
        hub.release('tj-quick', key, MIN_HOLD);
      };
      b.addEventListener('pointerup', up);
      b.addEventListener('pointercancel', up);
      quick.append(b);
    }
    panel.append(quick);
    fireButton(panel, hub, 'tj-fire', settings);
    new DPad(left, hub, 'tj-side-pad', settings);
    fireButton(right, hub, 'tj-side-fire', settings);
  }
}
