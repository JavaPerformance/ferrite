// Spectrum keys and the PC keyboard mapping (a port of the desktop
// application's crates/ferrite/src/input/keyboard.rs).
//
// Every physical key remembers what it produced when it went down, so the
// release always undoes exactly that, whatever the modifiers or layout are
// at release time.
//
// * Positional: PC keys stand for the Spectrum keys at the same place;
//   Left Shift is CAPS SHIFT, Right Shift and Ctrl are SYMBOL SHIFT.
// * Symbolic (default): the character a key types (KeyboardEvent.key, so any
//   host layout works) becomes the Spectrum key combination for it: `"` is
//   SYMBOL SHIFT + P, `+` is SYMBOL SHIFT + K, `A` is CAPS SHIFT + A. While
//   such a combination is held, the Shift/Ctrl keys used to type it are
//   masked so they do not add a CAPS/SYMBOL SHIFT of their own.

/** Spectrum key indices in matrix order (half-row * 5 + bit), as `Emu.key` takes them. */
export const K = Object.freeze({
  CAPS: 0, Z: 1, X: 2, C: 3, V: 4,
  A: 5, S: 6, D: 7, F: 8, G: 9,
  Q: 10, W: 11, E: 12, R: 13, T: 14,
  N1: 15, N2: 16, N3: 17, N4: 18, N5: 19,
  N0: 20, N9: 21, N8: 22, N7: 23, N6: 24,
  P: 25, O: 26, I: 27, U: 28, Y: 29,
  ENTER: 30, L: 31, K: 32, J: 33, H: 34,
  SPACE: 35, SYM: 36, M: 37, N: 38, B: 39,
});

export const JOY = Object.freeze({ RIGHT: 1, LEFT: 2, DOWN: 4, UP: 8, FIRE: 16 });

const LETTERS = 'abcdefghijklmnopqrstuvwxyz';
const DIGITS = [K.N0, K.N1, K.N2, K.N3, K.N4, K.N5, K.N6, K.N7, K.N8, K.N9];

/** Spectrum key for a letter a-z. */
export function letterKey(c) {
  return K[c.toUpperCase()];
}

/** Spectrum key for a digit 0-9. */
export function digitKey(c) {
  return DIGITS[c.charCodeAt(0) - 48];
}

const SYM_CHARS = {
  '!': K.N1, '@': K.N2, '#': K.N3, '$': K.N4, '%': K.N5, '&': K.N6, "'": K.N7, '(': K.N8, ')': K.N9, '_': K.N0,
  '<': K.R, '>': K.T, ';': K.O, '"': K.P, '^': K.H, '↑': K.H, '-': K.J, '+': K.K, '=': K.L,
  ':': K.Z, '£': K.X, '?': K.C, '/': K.V, '*': K.B, ',': K.N, '.': K.M,
};

/** The Spectrum key combination that types character `c`: {keys, kind} or null. */
export function charCombo(c) {
  if (c.length !== 1 && c !== '↑') return null;
  if (c >= 'a' && c <= 'z') return { keys: [letterKey(c)], kind: 'plain' };
  if (c >= 'A' && c <= 'Z') return { keys: [K.CAPS, letterKey(c)], kind: 'combo' };
  if (c >= '0' && c <= '9') return { keys: [digitKey(c)], kind: 'plain' };
  if (c === ' ') return { keys: [K.SPACE], kind: 'plain' };
  if (c === '\r' || c === '\n') return { keys: [K.ENTER], kind: 'plain' };
  const s = SYM_CHARS[c];
  return s === undefined ? null : { keys: [K.SYM, s], kind: 'combo' };
}

// Editing and cursor keys, the same in both modes.
function special(code) {
  const combo = (k) => ({ keys: [K.CAPS, k], kind: 'combo' });
  switch (code) {
    case 'Backspace': case 'Delete': return combo(K.N0);
    case 'ArrowLeft': return combo(K.N5);
    case 'ArrowDown': return combo(K.N6);
    case 'ArrowUp': return combo(K.N7);
    case 'ArrowRight': return combo(K.N8);
    case 'Escape': return combo(K.SPACE); // BREAK
    case 'Tab': return { keys: [K.CAPS, K.SYM], kind: 'combo' }; // EXTENDED MODE
    case 'Enter': case 'NumpadEnter': return { keys: [K.ENTER], kind: 'plain' };
    default: return null;
  }
}

function positional(code) {
  let m = /^Key([A-Z])$/.exec(code);
  if (m) return { keys: [K[m[1]]], kind: 'plain' };
  m = /^Digit([0-9])$/.exec(code);
  if (m) return { keys: [digitKey(m[1])], kind: 'plain' };
  switch (code) {
    case 'Space': return { keys: [K.SPACE], kind: 'plain' };
    case 'ShiftLeft': return { keys: [K.CAPS], kind: 'mod' };
    case 'ShiftRight': case 'ControlLeft': case 'ControlRight': return { keys: [K.SYM], kind: 'mod' };
    case 'CapsLock': return { keys: [K.CAPS, K.N2], kind: 'combo' }; // CAPS LOCK
    default: return null;
  }
}

/** Fire key choices for the cursor-key joystick (KeyboardEvent.code). */
export const FIRE_KEYS = ['AltRight', 'AltLeft', 'ControlRight', 'Space', 'Tab', 'ShiftRight', 'Insert', 'Numpad0'];

export class Keyboard {
  constructor() {
    this.mode = 'symbolic'; // or 'positional'
    this.joystick = false; // cursor keys + fire key drive the joystick
    this.fire = 'AltRight';
    this.held = []; // {code, keys, kind, joy}
  }

  /** Handle a key event; returns true if the key belongs to the Spectrum. */
  event(code, key, pressed) {
    this.held = this.held.filter((h) => h.code !== code);
    if (!pressed) return true;
    const m = this.map(code, key);
    if (!m) return false;
    this.held.push({ code, ...m });
    return true;
  }

  releaseAll() {
    this.held = [];
  }

  /** Spectrum keys held now (array of indices) and keyboard-joystick bits. */
  state() {
    const combo = this.held.some((h) => h.kind === 'combo');
    const keys = new Set();
    let joy = 0;
    for (const h of this.held) {
      if (h.kind === 'joy') joy |= h.joy;
      else if (h.kind === 'mod' && combo && this.mode === 'symbolic') continue;
      else for (const k of h.keys) keys.add(k);
    }
    return { keys, joy };
  }

  map(code, key) {
    if (this.joystick) {
      const b = { ArrowRight: JOY.RIGHT, ArrowLeft: JOY.LEFT, ArrowDown: JOY.DOWN, ArrowUp: JOY.UP }[code]
        ?? (code === this.fire ? JOY.FIRE : 0);
      if (b) return { keys: [], kind: 'joy', joy: b };
    }
    const s = special(code);
    if (s) return s;
    if (this.mode === 'positional') return positional(code);
    switch (code) {
      case 'ShiftLeft': case 'ShiftRight': return { keys: [K.CAPS], kind: 'mod' };
      case 'ControlLeft': case 'ControlRight': return { keys: [K.SYM], kind: 'mod' };
    }
    if (key && [...key].length === 1) {
      const c = charCombo(key);
      if (c) return c;
    }
    if (key === ' ' || code === 'Space') return { keys: [K.SPACE], kind: 'plain' };
    // Characters the Spectrum cannot type, dead keys, etc.: the key's position.
    const p = positional(code);
    return p && p.kind === 'plain' ? p : null;
  }
}

/** Keys for typing `text` in BASIC: an array of key-index arrays (one per character). */
export function textToCombos(text) {
  const out = [];
  for (const ch of text) {
    const c = charCombo(ch);
    if (c) out.push(c.keys);
  }
  return out;
}
