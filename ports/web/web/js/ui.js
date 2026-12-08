// The menu drawer: the built-in demo game, machine, tape, disks, display,
// sound, controls, save states and the About section, built from small
// declarative helpers.

import { DEMO } from './demo.js';
import { FIRE_KEYS } from './keys.js';
import { db } from './storage.js';

function h(tag, attrs = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === 'class') e.className = v;
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (v === true) e.setAttribute(k, '');
    else if (v !== false && v != null) e.setAttribute(k, v);
  }
  for (const c of children.flat()) if (c != null) e.append(c instanceof Node ? c : document.createTextNode(String(c)));
  return e;
}

/** One of the page's SVG icons (`<symbol id="i-...">` in index.html). */
function icon(id) {
  const NS = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(NS, 'svg');
  svg.setAttribute('aria-hidden', 'true');
  const use = document.createElementNS(NS, 'use');
  use.setAttribute('href', `#${id}`);
  svg.append(use);
  return svg;
}

const ROM_NOTICE = `The ROMs of the 16K, 48K, 128K, +2, +2A, +3, Pentagon (128K ROMs) and the TC2048 are copyright Amstrad, who allow distribution of the ROMs but retain the copyright. You may not sell the ROMs or embed the ROMs in hardware, although it is allowed to sell a product which contains the ROMs, so long as the charge is being made for the product, not for the ROMs themselves. (From roms/README.copyright; see README.copyright next to this app for the full text.)`;

const SHORTCUTS = [
  ['F1', 'Menu'], ['F2 / F3', 'Quick save / load (slot 1)'], ['F4', 'Tape'], ['F5', 'Tape play / stop'],
  ['Shift+F6', 'NMI'], ['F7 (hold)', 'Fast-forward'], ['Shift+F7', 'Fast-forward on/off'], ['F9', 'Pause'],
  ['Shift+F9', 'Turbo CPU'], ['F10 / Shift+F10', 'Reset / power cycle'], ['F11', 'Full screen'],
  ['F12', 'Screenshot'], ['Shift+F12', 'Statistics'],
  ['Shift / Ctrl', 'CAPS SHIFT / SYMBOL SHIFT'], ['Backspace', 'DELETE (CAPS+0)'], ['Cursor keys', 'CAPS+5/6/7/8'],
  ['Esc', 'BREAK (CAPS+SPACE)'], ['Tab', 'Extended mode (CAPS+SYM)'],
];

export function buildMenu(app, drawer, body, scrim) {
  const s = app.settings;
  const refreshers = [];

  // -------------------------------------------------------------- helpers

  const field = (label, control, hint) =>
    h('label', { class: 'field' }, h('span', {}, label, hint ? h('small', {}, hint) : null), control);

  const select = (label, key, options, hint) => {
    const num = typeof s.get(key) === 'number';
    const sel = h('select', {
      onchange: (e) => s.set(key, num ? Number(e.target.value) : e.target.value),
    }, options.map(([v, t]) => h('option', { value: String(v) }, t)));
    const sync = () => {
      sel.value = String(s.get(key));
    };
    sync();
    refreshers.push(sync);
    return field(label, sel, hint);
  };

  const check = (label, key, hint) => {
    const c = h('input', { type: 'checkbox', onchange: (e) => s.set(key, e.target.checked) });
    const sync = () => {
      c.checked = !!(key === 'showKeyboard' ? s.get(key) ?? app.coarse : s.get(key));
    };
    sync();
    refreshers.push(sync);
    return field(label, c, hint);
  };

  const range = (label, key, min, max, step) => {
    const r = h('input', { type: 'range', min, max, step, oninput: (e) => s.set(key, Number(e.target.value)) });
    const sync = () => {
      r.value = String(s.get(key));
    };
    sync();
    refreshers.push(sync);
    return field(label, r);
  };

  const button = (text, onclick, cls = '') => h('button', { class: `btn ${cls}`, type: 'button', onclick }, text);

  const section = (id, title, ...content) =>
    h('details', { 'data-id': id }, h('summary', {}, title), h('div', { class: 'sec' }, ...content));

  // -------------------------------------------------------------- demo game

  // On a release's playable page (js/release.js) this starts that game.
  const rel = app.release;
  const demo = h('div', { class: 'demo' },
    h('button', { class: 'btn primary', type: 'button', id: 'menu-demo', onclick: () => { close(); rel ? app.playRelease() : app.playDemo(); } },
      icon('i-play'), `Play ${rel ? rel.title : DEMO.title}`),
    h('p', { class: 'note' }, rel ? `Loads ${rel.name} again, on the ${rel.model.toUpperCase()}.` : DEMO.description));

  // -------------------------------------------------------------- machine

  const modelSel = h('select', { onchange: (e) => app.setModel(e.target.value) },
    app.models.map((m) => h('option', { value: m.id }, m.name)));
  refreshers.push(() => {
    modelSel.value = app.emu.model();
  });

  const machine = section('machine', 'Machine',
    field('Model', modelSel),
    h('div', { class: 'btns' },
      button('Reset', () => app.reset(false)),
      button('Power cycle', () => app.reset(true)),
      button('NMI', () => app.nmi())),
    select('Turbo CPU speed', 'turboSpeed', [[0, 'Maximum (adaptive)'], [2, '2×'], [4, '4×'], [8, '8×'], [16, '16×'], [64, '64×'], [256, '256×']],
      'Used by the turbo button'),
    select('Joystick interface', 'joystick', [[0, 'Kempston'], [1, 'Sinclair 1 (keys 6-0)'], [2, 'Sinclair 2 (keys 1-5)'], [3, 'Cursor (5-8, 0)'], [4, 'Fuller']],
      'For gamepads and the touch joystick'));

  const hardware = section('hardware', 'Hardware',
    select('AY stereo', 'ayStereo', [[0, 'Mono'], [1, 'ABC'], [2, 'ACB']]),
    select('AY chip', 'ayChip', [[0, 'AY-3-8912'], [1, 'YM2149']]),
    check('Issue 2 keyboard', 'issue2', 'Some early games need it'),
    check('Late ULA timings', 'lateTimings'),
    check('ULAplus', 'ulaplus'),
    check('Kempston mouse', 'kempstonMouse', 'Click the picture to capture the mouse'),
    check('TurboSound (second AY)', 'turbosound'),
    check('AY on the 16K/48K', 'ayOn48k'),
    check('Specdrum', 'specdrum'),
    check('Covox', 'covox'),
    h('div', { class: 'btns' },
      (() => {
        const b = button('Remove custom ROM', () => {
          app.emu.remove_custom_rom();
          app.afterMachineChange();
        });
        refreshers.push(() => {
          b.hidden = !app.emu.has_custom_rom();
        });
        return b;
      })()));

  // -------------------------------------------------------------- tape

  const tapeList = h('div', { class: 'tape-list' });
  const tapeInfo = h('p', { class: 'note' });
  const savedBtn = button('Download saved .tap', () => app.downloadSavedTape());
  const refreshTape = () => {
    const t = JSON.parse(app.emu.tape_json());
    tapeList.textContent = '';
    if (!t) {
      tapeInfo.textContent = 'No tape inserted. Open a .tap, .tzx, .pzx, .csw or .wav file.';
      tapeList.hidden = true;
    } else {
      tapeInfo.textContent = `${t.blocks.length} blocks, ${t.playing ? 'playing' : 'stopped'}`;
      tapeList.hidden = false;
      t.blocks.forEach((b, i) => {
        tapeList.append(h('div', { class: i === t.current ? 'cur' : '', onclick: () => {
          app.emu.tape_seek(i);
          refreshTape();
        } }, h('span', { class: 'k' }, b.kind), h('span', {}, b.desc)));
      });
    }
    savedBtn.disabled = !app.savedTape;
  };
  refreshers.push(refreshTape);
  const tape = section('tape', 'Tape',
    tapeInfo,
    tapeList,
    h('div', { class: 'btns' },
      button('Play', () => { app.emu.tape_play(); refreshTape(); }),
      button('Stop', () => { app.emu.tape_stop(); refreshTape(); }),
      button('Rewind', () => { app.emu.tape_rewind(); refreshTape(); }),
      button('Eject', () => { app.emu.tape_eject(); refreshTape(); app.updateStatus(); }),
      savedBtn),
    check('Fast loading', 'tapeFastLoad', 'Standard blocks load instantly through the ROM'),
    check('Accelerate loaders', 'tapeAccelerate', 'Turbo loaders skip ahead (exact result)'),
    check('Fast-forward while loading', 'autoFastForward'),
    check('Auto play / stop', 'tapeAutoPlay'),
    check('Tape sound', 'tapeSound'));

  // -------------------------------------------------------------- disks

  const diskBox = h('div', { class: 'sec', style: 'padding:0' });
  const refreshDisks = () => {
    diskBox.textContent = '';
    const d = JSON.parse(app.emu.disk_json());
    if (d) {
      d.forEach((st, i) => {
        const name = st.inserted ? `${st.name || 'disk'}${st.modified ? ' (changed)' : ''}` : 'empty';
        diskBox.append(h('div', { class: 'field' }, h('span', {}, `Drive ${'AB'[i]}: `, h('small', {}, name)),
          h('div', { class: 'btns' },
            button('Save', () => {
              const img = app.emu.disk_image(i);
              if (img) {
                app.download(img, st.name || `disk-${'ab'[i]}.dsk`);
                app.emu.disk_saved(i);
                refreshDisks();
              }
            }),
            button('Eject', () => {
              const img = app.emu.disk_eject(i);
              if (img) app.download(img, st.name || `disk-${'ab'[i]}.dsk`);
              refreshDisks();
            }))));
      });
    } else {
      diskBox.append(h('p', { class: 'note' }, 'Opening a .dsk image switches to the +3 and boots it.'));
    }
    const beta = app.emu.has_beta128();
    diskBox.append(h('p', { class: 'note' }, beta
      ? 'Beta 128 (TR-DOS) attached: open a .trd or .scl image to boot it.'
      : 'TR-DOS (.trd, .scl) needs a Beta 128 with a TR-DOS ROM, which is not included: add your own 16 KB ROM file. It stays in this browser only.'));
    diskBox.append(h('div', { class: 'btns' },
      button(beta ? 'Replace TR-DOS ROM…' : 'Add TR-DOS ROM…', () => document.getElementById('rom-input').click()),
      beta ? button('Remove Beta 128', () => app.removeTrdos(), 'danger') : null));
  };
  refreshers.push(refreshDisks);
  document.getElementById('rom-input').addEventListener('change', (e) => {
    const f = e.target.files[0];
    e.target.value = '';
    if (f) app.setTrdosRom(f).then(refreshDisks);
  });
  const disks = section('disks', 'Disks', diskBox);

  // -------------------------------------------------------------- display

  const crtOnly = [];
  const palOnly = [];
  const display = section('display', 'Display',
    select('Filter', 'filter', [['sharp', 'Sharp (nearest)'], ['smooth', 'Smooth (sharp bilinear)'], ['crt', 'CRT'], ['pal', 'PAL TV (composite)']]),
    select('Border', 'border', [['full', 'Full (48 px)'], ['normal', 'Normal (32 px)'], ['small', 'Small (16 px)'], ['none', 'None']]),
    select('Pixel aspect', 'aspect', [['pal', 'PAL TV'], ['square', 'Square']]),
    check('Integer scaling', 'integer'),
    ...[
      range('Scanlines', 'scanlines', 0, 1, 0.05),
      select('Phosphor mask', 'mask', [['none', 'None'], ['grille', 'Aperture grille'], ['slot', 'Slot mask'], ['shadow', 'Shadow mask']]),
      range('Mask strength', 'maskStrength', 0, 1, 0.05),
      range('Glow', 'glow', 0, 1, 0.05),
      check('Curvature', 'curvature'),
      check('Vignette', 'vignette'),
    ].map((e) => (crtOnly.push(e), e)),
    ...[
      range('Colour bleed', 'bleed', 0, 2, 0.05),
      range('RF noise', 'rf', 0, 1, 0.05),
    ].map((e) => (palOnly.push(e), e)),
    check('Statistics overlay', 'stats', 'Shift+F12'));
  const syncFilter = () => {
    const f = s.get('filter');
    for (const e of crtOnly) e.hidden = !(f === 'crt' || f === 'pal');
    for (const e of palOnly) e.hidden = f !== 'pal';
  };
  refreshers.push(syncFilter);

  // -------------------------------------------------------------- sound

  const sound = section('sound', 'Sound',
    check('Sound', 'sound'),
    range('Volume', 'volume', 0, 1, 0.02),
    range('Beeper', 'beeperVolume', 0, 1, 0.02),
    range('AY', 'ayVolume', 0, 1, 0.02),
    select('Latency', 'latency', [[40, '40 ms'], [60, '60 ms'], [80, '80 ms'], [120, '120 ms'], [200, '200 ms']], 'Raise it if the sound crackles'));

  // -------------------------------------------------------------- controls

  const controls = section('controls', 'Controls',
    select('PC keyboard', 'keyboardMode', [['symbolic', 'Symbolic (type characters)'], ['positional', 'Positional (key layout)']]),
    check('Cursor keys as joystick', 'cursorJoystick'),
    select('Joystick fire key', 'fireKey', FIRE_KEYS.map((k) => [k, k])),
    check('On-screen keyboard', 'showKeyboard'),
    check('Touch joystick', 'showJoystick'),
    check('Vibrate on touch', 'vibrate'),
    h('p', { class: 'note' }, 'Gamepads drive the joystick interface chosen under Machine; Start is ENTER and Back/Select is SPACE. On the on-screen keyboard, tap CAPS or SYM and then a key, or hold them with a second finger; tap CAPS then SYM for extended mode.'));

  // -------------------------------------------------------------- states

  const slotsBox = h('div', { class: 'slots' });
  const thumbs = [];
  let generation = 0;
  const refreshSlots = async () => {
    const gen = ++generation;
    const items = [];
    const urls = [];
    for (let i = 1; i <= 8; i++) {
      let rec = null;
      try {
        rec = await db.get('states', String(i));
      } catch {
        /* storage unavailable */
      }
      const th = h('div', { class: 'thumb' }, rec ? '' : 'empty');
      if (rec && rec.thumb) {
        const u = URL.createObjectURL(new Blob([rec.thumb], { type: 'image/png' }));
        urls.push(u);
        th.style.backgroundImage = `url(${u})`;
      }
      const model = rec ? (app.models.find((m) => m.id === rec.model)?.name ?? rec.model).replace('ZX Spectrum ', '') : '';
      items.push(h('div', { class: 'slot' }, th,
        h('div', { class: 'meta' }, `Slot ${i}${i === 1 ? ' (F2/F3)' : ''}`, rec ? h('br') : null, rec ? `${model}, ${new Date(rec.time).toLocaleString()}` : null),
        h('div', { class: 'btns' },
          button('Save', () => app.saveSlot(i)),
          h('button', { class: 'btn', type: 'button', disabled: !rec, onclick: () => { app.loadSlot(i); close(); } }, 'Load'),
          rec ? h('button', { class: 'btn danger', type: 'button', onclick: () => app.deleteSlot(i), 'aria-label': `Delete slot ${i}` }, '×') : null)));
    }
    if (gen !== generation) {
      // A newer refresh started meanwhile: it wins.
      for (const u of urls) URL.revokeObjectURL(u);
      return;
    }
    for (const u of thumbs.splice(0)) URL.revokeObjectURL(u);
    thumbs.push(...urls);
    slotsBox.replaceChildren(...items);
  };

  const states = section('states', 'Save states',
    slotsBox,
    h('p', { class: 'note' }, 'States are kept in this browser (IndexedDB). Export a snapshot to keep a copy as a file:'),
    h('div', { class: 'btns' },
      button('Export .szx', () => app.exportSnapshot('szx')),
      button('Export .z80', () => app.exportSnapshot('z80')),
      button('Export .sna', () => app.exportSnapshot('sna')),
      button('Screen .scr', () => app.download(app.emu.save_screen(), `ferrite-${app.stamp()}.scr`)),
      button('Screenshot .png', () => app.screenshot())),
    check('Resume the last session', 'resume', 'Saved when the app is hidden or closed'));

  // -------------------------------------------------------------- about

  const about = section('about', 'About',
    h('div', { class: 'about' },
      h('p', {}, h('strong', {}, `Ferrite ${app.version}`), ' — a cycle-exact ZX Spectrum emulator. The emulation is the same Rust code as the desktop version, compiled to WebAssembly.'),
      h('p', {}, 'Everything runs on this device. Files you open are never uploaded, and the app makes no requests to other sites. Once loaded it works offline; install it from the browser menu ("Install app" / "Add to Home Screen").'),
      h('p', {}, 'Files: .tap .tzx .pzx .csw .wav (tape), .sna .z80 .szx (snapshots), .rzx (recordings), .dsk (+3 disks), .trd .scl (TR-DOS, with your own ROM), .scr (screens), .rom, and .zip archives holding any of them.'),
      h('h3', {}, 'Keyboard'),
      h('table', {}, SHORTCUTS.map(([k, v]) => h('tr', {}, h('td', {}, h('kbd', {}, k)), h('td', {}, v)))),
      h('h3', {}, 'ROMs'),
      h('pre', {}, ROM_NOTICE),
      h('p', {}, 'No esxDOS, TR-DOS or Interface 1 firmware is included.'),
      h('p', {}, h('a', { href: 'README.copyright', target: '_blank', rel: 'noopener' }, 'README.copyright'))));

  body.append(demo);
  for (const sec of [machine, hardware, tape, disks, display, sound, controls, states, about]) body.append(sec);
  machine.open = true;
  states.addEventListener('toggle', () => {
    if (states.open) refreshSlots();
  });

  // -------------------------------------------------------------- open/close

  let tapeTimer = null;
  const isOpen = () => !drawer.hidden;
  const refresh = () => {
    if (!isOpen()) return;
    for (const f of refreshers) f();
  };
  const open = (id) => {
    drawer.hidden = false;
    scrim.hidden = false;
    document.getElementById('btn-menu').setAttribute('aria-expanded', 'true');
    app.releaseKeyboard();
    refresh();
    if (id) {
      const d = body.querySelector(`details[data-id="${id}"]`);
      if (d) {
        d.open = true;
        d.scrollIntoView({ block: 'start' });
      }
    }
    if (states.open) refreshSlots();
    clearInterval(tapeTimer);
    tapeTimer = setInterval(() => {
      if (tape.open) refreshTape();
      if (disks.open) refreshDisks();
    }, 1000);
  };
  const close = () => {
    drawer.hidden = true;
    scrim.hidden = true;
    clearInterval(tapeTimer);
    document.getElementById('btn-menu').setAttribute('aria-expanded', 'false');
    document.getElementById('screen').focus({ preventScroll: true });
  };
  const toggle = () => (isOpen() ? close() : open());
  document.getElementById('btn-menu').addEventListener('click', toggle);
  document.getElementById('menu-close').addEventListener('click', close);
  scrim.addEventListener('click', close);
  drawer.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' || e.code === 'F1') {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  });
  s.onChange(() => {
    if (isOpen()) for (const f of refreshers) f();
  });

  return { open, close, toggle, isOpen, refresh, refreshSlots: () => (states.open ? refreshSlots() : null) };
}
