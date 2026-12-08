// Persistence: settings in localStorage, save states and user-supplied
// firmware in IndexedDB. Everything stays in this browser; storage that is
// unavailable (private mode, blocked site data) degrades to "not saved".

export const DEFAULTS = Object.freeze({
  model: '48k',
  // display
  filter: 'smooth', border: 'full', aspect: 'pal', integer: false,
  scanlines: 0.75, mask: 'grille', maskStrength: 0.3, glow: 0.1, curvature: false, vignette: false,
  bleed: 1.0, rf: 0.0, stats: false,
  // sound
  sound: true, volume: 0.8, latency: 60, beeperVolume: 0.8, ayVolume: 0.8, ayStereo: 1, ayChip: 0,
  // input
  keyboardMode: 'symbolic', cursorJoystick: false, fireKey: 'AltRight', joystick: 0,
  showKeyboard: null, showJoystick: false, vibrate: true,
  // machine
  turboSpeed: 0, issue2: false, lateTimings: false, ulaplus: false, kempstonMouse: false,
  turbosound: false, ayOn48k: false, specdrum: false, covox: false,
  // tape
  tapeFastLoad: true, tapeAccelerate: true, tapeAutoPlay: true, tapeSound: true, autoFastForward: true,
  // session
  resume: true,
  demoHint: true, // the first-run "Play Glimmerwood" hint (until played or dismissed)
});

const KEY = 'ferrite.settings.v1';

export class Settings {
  constructor() {
    this.values = { ...DEFAULTS };
    this.listeners = [];
    try {
      const raw = localStorage.getItem(KEY);
      if (raw) {
        const saved = JSON.parse(raw);
        for (const k of Object.keys(DEFAULTS)) {
          if (k in saved && (typeof saved[k] === typeof DEFAULTS[k] || DEFAULTS[k] === null)) this.values[k] = saved[k];
        }
      }
    } catch {
      /* storage unavailable or corrupt: defaults */
    }
  }

  get(k) {
    return this.values[k];
  }

  set(k, v) {
    if (this.values[k] === v) return;
    this.values[k] = v;
    try {
      localStorage.setItem(KEY, JSON.stringify(this.values));
    } catch {
      /* not persisted */
    }
    for (const fn of this.listeners) fn(k, v);
  }

  onChange(fn) {
    this.listeners.push(fn);
  }
}

let dbPromise = null;

function openDb() {
  if (dbPromise) return dbPromise;
  dbPromise = new Promise((resolve, reject) => {
    if (typeof indexedDB === 'undefined') {
      reject(new Error('IndexedDB is not available'));
      return;
    }
    const req = indexedDB.open('ferrite', 1);
    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains('states')) db.createObjectStore('states');
      if (!db.objectStoreNames.contains('files')) db.createObjectStore('files');
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
    req.onblocked = () => reject(new Error('IndexedDB is blocked'));
  });
  dbPromise.catch(() => {
    dbPromise = null;
  });
  return dbPromise;
}

async function tx(store, mode, fn) {
  const db = await openDb();
  return new Promise((resolve, reject) => {
    const t = db.transaction(store, mode);
    const s = t.objectStore(store);
    const req = fn(s);
    t.oncomplete = () => resolve(req ? req.result : undefined);
    t.onerror = () => reject(t.error);
    t.onabort = () => reject(t.error || new Error('transaction aborted'));
  });
}

export const db = {
  get: (store, key) => tx(store, 'readonly', (s) => s.get(key)),
  put: (store, key, value) => tx(store, 'readwrite', (s) => s.put(value, key)),
  del: (store, key) => tx(store, 'readwrite', (s) => s.delete(key)),
  keys: (store) => tx(store, 'readonly', (s) => s.getAllKeys()),
};

/** Ask the browser not to evict our data (best effort). */
export function persistStorage() {
  if (navigator.storage && navigator.storage.persist) navigator.storage.persist().catch(() => {});
}
