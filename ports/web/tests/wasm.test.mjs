// Headless tests of the web build (dist/) in Node:
//
// * boots 48K, 128K, +3, Pentagon and TC2048 machines in WebAssembly;
// * types a BASIC program through the key API with the app's own keyboard
//   mapping (web/js/keys.js) and checks the screen;
// * loads crates/zx/tests/data/hello.tap (ROM traps and the real tape
//   signal) and bench.tap;
// * loads the built-in demo game (dist/games/glimmerwood.tzx, as the app
//   fetches it) on the 128K to its title screen, and checks that the
//   service worker precaches it;
// * save/load state round trip;
// * records every operation as a script, replays it natively on
//   zx::Machine (examples/replay.rs) and requires the framebuffers to be
//   bit-identical (and reports how close the sound is);
// * measures frames per second in wasm;
// * unit-tests the JavaScript input mapping, input hub and layout maths.
//
// Run: ./build.sh && node tests/wasm.test.mjs

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { charCombo, K, Keyboard, letterKey, digitKey } from '../web/js/keys.js';
import { InputHub } from '../web/js/input.js';
import { borderCrop, letterbox, palPixelAspect } from '../web/js/video.js';
import { Runner } from '../web/js/runner.js';
import { DEMO } from '../web/js/demo.js';
import { DIST, loadWasm, ROOT, screenContains, screenText, TEST_DATA, WEB } from './util.mjs';

const results = [];
let failed = 0;

async function test(name, fn) {
  const t0 = performance.now();
  try {
    await fn();
    results.push(`ok   ${name} (${(performance.now() - t0).toFixed(0)} ms)`);
  } catch (e) {
    failed++;
    results.push(`FAIL ${name}: ${e.stack || e}`);
  }
  console.log(results[results.length - 1]);
}

const { Emu, wasm, wasmSize, models, version } = await loadWasm();

// Work files (under target/: build output, not sources).
const WORK = path.join(WEB, 'target', 'wasm-test');
const INPUTS = path.join(WORK, 'inputs');
fs.rmSync(WORK, { recursive: true, force: true });
fs.mkdirSync(INPUTS, { recursive: true });
const report = { wasmSize, version: version() };

// ------------------------------------------------------------------ driver

/** Runs operations on a wasm Emu and records them for the native replay. */
class Driver {
  constructor() {
    this.script = [];
    this.dumps = new Map();
    this.emu = null;
    this.state = null;
  }

  op(line) {
    this.script.push(line);
  }

  model(id) {
    if (this.emu) this.emu.free();
    this.emu = new Emu(id);
    this.audio = [];
    this.tapeLoadingFrames = 0;
    this.op(`model ${id}`);
  }

  rate(hz) {
    this.emu.set_sample_rate(hz);
    this.op(`rate ${hz}`);
  }

  runOne() {
    // Frames flagged "tape loading" are the ones the app fast-forwards.
    if (this.emu.run_frame() & 2) this.tapeLoadingFrames++;
    const n = this.emu.take_audio();
    this.audio.push(new Float32Array(wasm.memory.buffer, this.emu.audio_ptr(), n).slice());
  }

  frames(n) {
    for (let i = 0; i < n; i++) this.runOne();
    this.op(`frames ${n}`);
  }

  /** Run until `pred`, at most `max` frames; returns the frame count or -1. */
  runUntil(pred, max) {
    let n = 0;
    while (n < max && !pred(this.emu)) {
      this.runOne();
      n++;
    }
    if (n) this.op(`frames ${n}`);
    return pred(this.emu) ? n : -1;
  }

  key(i, down) {
    this.emu.key(i, down);
    this.op(`key ${i} ${down ? 1 : 0}`);
  }

  /** Press a combination for 3 frames, release for 6 (the ROM's repeat delay). */
  tap(keys) {
    for (const k of keys) this.key(k, true);
    this.frames(3);
    for (const k of keys) this.key(k, false);
    this.frames(6);
  }

  /** Type characters with the app's symbolic mapping (letters come out in L mode). */
  type(text) {
    for (const ch of text) {
      const c = charCombo(ch);
      assert.ok(c, `no key for ${JSON.stringify(ch)}`);
      this.tap(c.keys);
    }
  }

  load(name, file) {
    // The replay reads a private copy: the very bytes loaded here, even if
    // the original is rebuilt meanwhile (games/ is built by other tools).
    const data = fs.readFileSync(file);
    const copy = path.join(INPUTS, `${this.script.length}-${name}`);
    fs.writeFileSync(copy, data);
    const info = JSON.parse(this.emu.load_file(name, data));
    this.op(`load ${name} ${copy}`);
    return info;
  }

  option(name, v) {
    assert.ok(this.emu.set_option(name, v));
    this.op(`option ${name} ${v}`);
  }

  speed(n) {
    this.emu.set_cpu_speed(n);
    this.op(`speed ${n}`);
  }

  saveState() {
    this.state = this.emu.save_state();
    this.op('save_state');
  }

  loadState() {
    this.emu.load_state(this.state);
    this.op('load_state');
  }

  fb() {
    const w = this.emu.width();
    const h = this.emu.height();
    return new Uint8Array(wasm.memory.buffer, this.emu.framebuffer_ptr(), w * h * 4).slice();
  }

  dump(name) {
    const total = this.audio.reduce((a, b) => a + b.length, 0);
    const audio = new Float32Array(total);
    let o = 0;
    for (const a of this.audio) {
      audio.set(a, o);
      o += a.length;
    }
    this.dumps.set(name, { fb: this.fb(), audio, width: this.emu.width() });
    this.op(`dump ${name}`);
  }
}

const d = new Driver();
const text = (emu) => screenText(emu).join('\n');

// ------------------------------------------------------------------ scenarios

await test('48K boots to the copyright message', () => {
  d.model('48k');
  d.rate(48000);
  d.frames(200);
  assert.ok(screenContains(d.emu, '© 1982 Sinclair Research Ltd'), text(d.emu));
  d.dump('boot48');
});

await test('48K: type and RUN a BASIC program through the key API', () => {
  // 10 PRINT "hello from wasm"   (P in K mode is PRINT)
  d.type('10');
  d.tap([letterKey('p')]);
  d.type('"hello from wasm"\n');
  // 20 BORDER 2                   (B in K mode is BORDER)
  d.type('20');
  d.tap([letterKey('b')]);
  d.type('2\n');
  // RUN
  d.tap([letterKey('r')]);
  d.type('\n');
  d.frames(10);
  const t = screenText(d.emu);
  assert.equal(t[0], 'hello from wasm', text(d.emu));
  assert.ok(t[23].startsWith('0 OK, 20:1'), text(d.emu));
  // The border is red: top-left framebuffer pixel (bytes B, G, R, A).
  const fb = d.fb();
  assert.ok(fb[2] > 0xa0 && fb[1] < 0x40 && fb[0] < 0x40, `border pixel ${[...fb.subarray(0, 4)]}`);
  d.dump('basic48');
});

await test('48K: save/load state round trip is exact', () => {
  d.saveState();
  d.tap([K.CAPS, digitKey('7')]); // cursor up: does something visible to the editor
  d.frames(40);
  const a = d.fb();
  d.dump('state_a');
  d.loadState();
  d.tap([K.CAPS, digitKey('7')]);
  d.frames(40);
  const b = d.fb();
  d.dump('state_b');
  assert.deepEqual(a, b);
  // Into a machine of another model: the state carries the model.
  const e = new Emu('16k');
  e.load_state(d.state);
  assert.equal(e.model(), '48k');
  e.free();
});

await test('48K: hello.tap loads through the ROM traps', () => {
  d.model('48k');
  d.rate(48000);
  const info = d.load('hello.tap', path.join(TEST_DATA, 'hello.tap'));
  assert.equal(info.kind, 'tape');
  const n = d.runUntil((e) => screenContains(e, 'HELLO'), 600);
  assert.ok(n >= 0, text(d.emu));
  report.hello48Frames = n;
  d.frames(25);
  d.dump('hello48');
});

await test('48K: hello.tap loads from the real tape signal (no traps)', () => {
  d.model('48k');
  d.rate(44100);
  d.option('tape_fast_load', 0);
  d.load('hello.tap', path.join(TEST_DATA, 'hello.tap'));
  const n = d.runUntil((e) => screenContains(e, 'HELLO'), 50 * 120);
  assert.ok(n >= 0, text(d.emu));
  report.helloRealFrames = n;
  d.dump('hello48real');
});

await test('128K boots to the menu and loads hello.tap', () => {
  d.model('128k');
  d.rate(48000);
  const n = d.runUntil((e) => screenContains(e, 'Tape Loader'), 400);
  assert.ok(n >= 0, text(d.emu));
  d.frames(10);
  d.dump('boot128');
  d.load('hello.tap', path.join(TEST_DATA, 'hello.tap'));
  const m = d.runUntil((e) => screenContains(e, 'HELLO'), 800);
  assert.ok(m >= 0, text(d.emu));
  d.frames(25);
  d.dump('hello128');
});

await test('128K: save/load state round trip is exact', () => {
  d.saveState();
  d.frames(60);
  const a = d.fb();
  d.loadState();
  d.frames(60);
  assert.deepEqual(d.fb(), a);
  d.dump('state128');
});

await test('+3, Pentagon and TC2048 boot', () => {
  d.model('plus3');
  d.rate(48000);
  assert.ok(d.runUntil((e) => screenContains(e, 'Loader'), 400) >= 0, text(d.emu));
  d.frames(5);
  d.dump('boot_plus3');
  d.model('pentagon');
  d.rate(48000);
  assert.ok(d.runUntil((e) => screenContains(e, 'Tape Loader'), 400) >= 0, text(d.emu));
  d.frames(5);
  d.dump('boot_pentagon');
  d.model('tc2048');
  d.rate(48000);
  d.frames(200);
  assert.equal(d.emu.width(), 704);
  d.dump('boot_tc2048');
});

await test('48K: bench.tap (BASIC SQR/SIN loop) runs to DONE at real speed', () => {
  d.model('48k');
  d.rate(48000);
  d.load('bench.tap', path.join(TEST_DATA, 'bench.tap'));
  const t0 = performance.now();
  const n = d.runUntil((e) => screenContains(e, 'DONE'), 50 * 600);
  const ms = performance.now() - t0;
  assert.ok(n >= 0, text(d.emu));
  report.bench = { frames: n, emulatedSeconds: n / 50.08, hostMs: ms, fps: (n / ms) * 1000 };
  d.dump('bench48');
});

await test('48K: turbo x8 gives the same program result', () => {
  d.model('48k');
  d.rate(48000);
  d.load('bench.tap', path.join(TEST_DATA, 'bench.tap'));
  d.frames(100);
  d.speed(8);
  const n = d.runUntil((e) => screenContains(e, 'DONE'), 50 * 600);
  assert.ok(n >= 0, text(d.emu));
  report.benchTurbo8Frames = n;
  d.dump('bench48turbo');
});

await test('48K: Glimmerwood (games/showcase .tzx) loads from tape', () => {
  const tzx = path.join(ROOT, 'games/showcase/build/glimmerwood.tzx');
  if (!fs.existsSync(tzx)) return;
  d.model('48k');
  d.rate(48000);
  const info = d.load('glimmerwood.tzx', tzx);
  assert.equal(info.kind, 'tape');
  d.frames(1500);
  report.glimmerwood = JSON.parse(d.emu.tape_json()).blocks.length + ' blocks';
  d.dump('glimmerwood');
});

/**
 * Glimmerwood's title page is up: its tagline row (attribute row 6, columns
 * 3-27, i.e. 0x5800 + 6*32 + 3 ..= + 27) is all 0x05 in the displayed screen
 * (save_screen: whichever 128K screen is shown). The loading screen and
 * the 128K menu do not match.
 */
function glimmerwoodTitle(emu) {
  const scr = emu.save_screen();
  for (let i = 0; i < 25; i++) if (scr[6144 + 6 * 32 + 3 + i] !== 0x05) return false;
  return true;
}

await test('128K: the built-in demo (dist/games/glimmerwood.tzx) loads to the title screen', () => {
  // The very bytes the app fetches (build.sh's copy), on the model it uses,
  // with the default options (fast loading on), as the app opens a file.
  const tzx = path.join(DIST, DEMO.url);
  assert.ok(fs.existsSync(tzx), `${tzx} is missing: run ./build.sh`);
  d.model(DEMO.model);
  d.rate(48000);
  const info = d.load(DEMO.name, tzx);
  assert.equal(info.kind, 'tape');
  assert.equal(d.emu.model(), '128k');
  assert.ok(!glimmerwoodTitle(d.emu));
  const n = d.runUntil(glimmerwoodTitle, 50 * 180);
  assert.ok(n >= 0, `no title screen after 180 s:\n${text(d.emu)}`);
  // The turbo blocks play in real time; the app runs the frames flagged as
  // loading fast-forwarded, which must be most of them.
  const ff = d.tapeLoadingFrames;
  assert.ok(ff > n / 2, `only ${ff} of ${n} frames flagged as tape loading`);
  // The title runs at real speed (no longer flagged) and plays music (AY on
  // the 128K).
  const before = d.audio.length;
  d.frames(150);
  assert.equal(d.tapeLoadingFrames, ff, 'the title would be fast-forwarded');
  let peak = 0;
  for (const a of d.audio.slice(before)) for (const v of a) peak = Math.max(peak, Math.abs(v));
  assert.ok(peak > 0.01, `title is silent (peak ${peak})`);
  report.demo128 = {
    framesToTitle: n,
    emulatedSeconds: +(n / d.emu.frame_hz()).toFixed(1),
    tapeLoadingFrames: ff,
    realSpeedFrames: n - ff,
    titleSoundPeak: +peak.toFixed(3),
  };
  d.dump('demo128');
});

await test('dist: the service worker precaches the demo tape and its hash covers it', () => {
  const sw = fs.readFileSync(path.join(DIST, 'sw.js'), 'utf8');
  const files = JSON.parse(sw.match(/^const FILES = (\[[\s\S]*?\]);$/m)[1]);
  const version = JSON.parse(sw.match(/^const VERSION = ("[0-9a-f]+");$/m)[1]);
  assert.ok(files.includes(`./${DEMO.url}`), `./${DEMO.url} not in the precache list`);
  // Every file of the build is listed (and exists), and VERSION is build.sh's
  // hash over their names and contents, so a new tape means a new cache.
  const onDisk = [];
  const walk = (dir) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) walk(p);
      else if (p !== path.join(DIST, 'sw.js')) onDisk.push('./' + path.relative(DIST, p).split(path.sep).join('/'));
    }
  };
  walk(DIST);
  assert.deepEqual(files.slice(1).sort(), onDisk.sort());
  assert.equal(files[0], './');
  const h = crypto.createHash('sha256');
  for (const f of files.slice(1)) {
    h.update(f.slice(2));
    h.update(crypto.createHash('sha256').update(fs.readFileSync(path.join(DIST, f))).digest());
  }
  assert.equal(h.digest('hex').slice(0, 16), version);
  // Not an error (the game is rebuilt independently), but worth knowing.
  const src = path.join(ROOT, 'games/showcase/glimmerwood.tzx');
  report.demoTape = fs.existsSync(src) && fs.readFileSync(src).equals(fs.readFileSync(path.join(DIST, DEMO.url)))
    ? 'dist copy = games/showcase/glimmerwood.tzx'
    : 'dist copy differs from games/showcase/glimmerwood.tzx (./build.sh updates it)';
});

/** A .zip (stored, no compression) holding one file. */
function zipStored(name, data) {
  const n = Buffer.from(name);
  const crc = zlib.crc32(data);
  const local = Buffer.alloc(30);
  local.writeUInt32LE(0x04034b50, 0);
  local.writeUInt16LE(20, 4);
  local.writeUInt32LE(crc, 14);
  local.writeUInt32LE(data.length, 18);
  local.writeUInt32LE(data.length, 22);
  local.writeUInt16LE(n.length, 26);
  const central = Buffer.alloc(46);
  central.writeUInt32LE(0x02014b50, 0);
  central.writeUInt16LE(20, 4);
  central.writeUInt16LE(20, 6);
  central.writeUInt32LE(crc, 16);
  central.writeUInt32LE(data.length, 20);
  central.writeUInt32LE(data.length, 24);
  central.writeUInt16LE(n.length, 28);
  const cdOffset = local.length + n.length + data.length;
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(1, 8);
  end.writeUInt16LE(1, 10);
  end.writeUInt32LE(central.length + n.length, 12);
  end.writeUInt32LE(cdOffset, 16);
  return Buffer.concat([local, n, data, central, n, end]);
}

await test('file formats through the wasm API: .szx .z80 .sna .scr .zip .rzx .z80 (128K)', () => {
  const src = new Emu('48k');
  src.load_file('hello.tap', fs.readFileSync(path.join(TEST_DATA, 'hello.tap')));
  for (let i = 0; i < 300; i++) src.run_frame();
  assert.ok(screenContains(src, 'HELLO'));
  const loaded = [];
  for (const fmt of ['szx', 'z80', 'sna']) {
    const e = new Emu('128k');
    const info = JSON.parse(e.load_file(`x.${fmt}`, src.save_snapshot(fmt)));
    assert.equal(info.kind, 'snapshot');
    assert.equal(e.model(), '48k');
    for (let i = 0; i < 5; i++) e.run_frame();
    assert.ok(screenContains(e, 'HELLO'), `${fmt}:\n${text(e)}`);
    loaded.push(fmt);
    e.free();
  }
  // .scr into a fresh machine.
  const e = new Emu('48k');
  for (let i = 0; i < 200; i++) e.run_frame();
  assert.equal(JSON.parse(e.load_file('x.scr', src.save_screen())).kind, 'screen');
  assert.ok(screenContains(e, 'HELLO'));
  loaded.push('scr');
  e.free();
  // .zip holding the tape.
  const z = new Emu('48k');
  const zi = JSON.parse(z.load_file('hello.zip', zipStored('HELLO.TAP', fs.readFileSync(path.join(TEST_DATA, 'hello.tap')))));
  assert.equal(zi.kind, 'tape');
  for (let i = 0; i < 400; i++) z.run_frame();
  assert.ok(screenContains(z, 'HELLO'), text(z));
  loaded.push('zip');
  z.free();
  // RZX: record 150 frames with key presses, play back, same screen.
  src.rzx_start_recording();
  for (let i = 0; i < 150; i++) {
    if (i === 20) src.key(K.SPACE, true);
    if (i === 25) src.key(K.SPACE, false);
    src.run_frame();
  }
  const rzx = src.rzx_stop_recording();
  assert.ok(rzx && rzx.length > 100);
  const p = new Emu('16k');
  assert.equal(JSON.parse(p.load_file('x.rzx', rzx)).kind, 'recording');
  for (let i = 0; i < 150; i++) p.run_frame();
  assert.deepEqual(screenText(p), screenText(src));
  loaded.push('rzx');
  p.free();
  // A 128K .z80 from the ESP32 port's tests.
  const t128 = path.join(ROOT, 'ports/esp32/qemu/test128.z80');
  if (fs.existsSync(t128)) {
    const q = new Emu('48k');
    const qi = JSON.parse(q.load_file('test128.z80', fs.readFileSync(t128)));
    assert.equal(qi.kind, 'snapshot');
    assert.ok(qi.model_changed && q.model() !== '48k', JSON.stringify(qi));
    for (let i = 0; i < 50; i++) q.run_frame();
    loaded.push(`z80 (${q.model()})`);
    q.free();
  }
  // Unknown data is an error, not a crash; TR-DOS needs a Beta 128.
  const u = new Emu('48k');
  assert.throws(() => u.load_file('x.bin', new Uint8Array([1, 2, 3])));
  assert.throws(() => u.load_file('x.trd', new Uint8Array(655360)), /Beta 128/);
  u.attach_beta128(new Uint8Array(16384));
  assert.ok(u.has_beta128());
  u.free();
  src.free();
  report.formats = loaded.join(', ');
});

// ------------------------------------------------------------------ native comparison

/** Newest modification time of the emulation crates' sources. */
function newestCoreSource() {
  let newest = 0;
  const walk = (dir) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) walk(p);
      else if (e.name.endsWith('.rs') || e.name === 'Cargo.toml' || e.name.endsWith('.rom')) newest = Math.max(newest, fs.statSync(p).mtimeMs);
    }
  };
  for (const c of ['z80', 'zx', 'zx-sound', 'zx-tape', 'zx-fdc', 'zx-beta', 'zx-divmmc', 'zx-peripherals']) walk(path.join(ROOT, 'crates', c, 'src'));
  walk(path.join(ROOT, 'roms'));
  walk(path.join(WEB, 'src'));
  return newest;
}

await test('wasm and native zx::Machine are bit-identical (framebuffers)', () => {
  // The native replay is compiled from the sources as they are now: they must
  // be the ones dist/ was built from.
  const built = fs.statSync(path.join(WEB, 'dist/pkg/ferrite_web_bg.wasm')).mtimeMs;
  const changed = newestCoreSource();
  assert.ok(changed <= built, `the emulation sources changed after dist/ was built (${new Date(changed).toISOString()}): run ./build.sh again`);
  const dir = WORK;
  const script = path.join(dir, 'script.txt');
  fs.writeFileSync(script, d.script.join('\n') + '\n');
  execFileSync('cargo', ['+stable', 'run', '--quiet', '--release', '--example', 'replay', '--', script, dir], {
    cwd: WEB,
    stdio: ['ignore', 'inherit', 'inherit'],
  });
  const audioReport = [];
  for (const [name, w] of d.dumps) {
    const fb = fs.readFileSync(path.join(dir, `${name}.fb`));
    assert.equal(fb.length, w.fb.length, `${name}: framebuffer size`);
    assert.ok(Buffer.compare(fb, Buffer.from(w.fb)) === 0, `${name}: framebuffers differ`);
    const raw = fs.readFileSync(path.join(dir, `${name}.audio`));
    const na = new Float32Array(raw.buffer, raw.byteOffset, raw.length / 4);
    assert.equal(na.length, w.audio.length, `${name}: sample count`);
    let maxDiff = 0;
    let differing = 0;
    for (let i = 0; i < na.length; i++) {
      const df = Math.abs(na[i] - w.audio[i]);
      if (df > 0) differing++;
      if (df > maxDiff) maxDiff = df;
    }
    audioReport.push(`${name}: ${w.audio.length} samples, ${differing} differ, max |diff| ${maxDiff.toExponential(2)}`);
    assert.ok(maxDiff < 1e-4, `${name}: sound differs by ${maxDiff}`);
  }
  report.compared = d.dumps.size;
  report.audio = audioReport;
  report.scriptLines = d.script.length;
  // Keep the (large) dumps only when something differed.
  fs.rmSync(WORK, { recursive: true, force: true });
});

// ------------------------------------------------------------------ performance

await test('performance: frames per second in wasm', () => {
  const perf = {};
  const measure = (label, emu, frames, fn = () => emu.run_frame()) => {
    for (let i = 0; i < 50; i++) fn();
    const t0 = performance.now();
    for (let i = 0; i < frames; i++) {
      fn();
      emu.discard_audio();
    }
    const ms = performance.now() - t0;
    perf[label] = `${((frames / ms) * 1000).toFixed(0)} fps (${((frames / ms) * 1000 / 50).toFixed(0)}x real time, ${(ms / frames).toFixed(3)} ms/frame)`;
  };
  let e = new Emu('48k');
  for (let i = 0; i < 200; i++) e.run_frame();
  measure('48K BASIC idle', e, 3000);
  e.free();
  e = new Emu('48k');
  e.load_file('bench.tap', fs.readFileSync(path.join(TEST_DATA, 'bench.tap')));
  for (let i = 0; i < 150; i++) e.run_frame();
  measure('48K BASIC busy (bench.tap)', e, 3000);
  e.set_frame_skip(true);
  measure('48K busy, picture skipped (fast-forward)', e, 3000);
  e.set_frame_skip(false);
  e.set_cpu_speed(64);
  measure('48K busy, turbo x64', e, 100);
  e.free();
  e = new Emu('128k');
  e.load_file('hello.tap', fs.readFileSync(path.join(TEST_DATA, 'hello.tap')));
  for (let i = 0; i < 400; i++) e.run_frame();
  measure('128K (hello.tap running)', e, 3000);
  e.free();
  report.perf = perf;
});

// ------------------------------------------------------------------ JavaScript input and layout

await test('keys.js: symbolic mapping like the desktop', () => {
  const kb = new Keyboard();
  const keys = () => [...kb.state().keys].sort((a, b) => a - b);
  // Shift then the quote key gives '"' = SYM+P, the Shift is masked.
  kb.event('ShiftLeft', 'Shift', true);
  assert.deepEqual(keys(), [K.CAPS]);
  kb.event('Quote', '"', true);
  assert.deepEqual(keys(), [K.P, K.SYM].sort((a, b) => a - b));
  kb.event('ShiftLeft', 'Shift', false);
  assert.deepEqual(keys(), [K.P, K.SYM].sort((a, b) => a - b));
  kb.event('Quote', "'", false);
  assert.deepEqual(keys(), []);
  // Capital letter = CAPS + letter; Ctrl (SYM) + a = STOP.
  kb.event('KeyA', 'A', true);
  assert.deepEqual(keys(), [K.CAPS, K.A]);
  kb.releaseAll();
  kb.event('ControlLeft', 'Control', true);
  kb.event('KeyA', 'a', true);
  assert.deepEqual(keys(), [K.A, K.SYM]);
  kb.releaseAll();
  // German layout: Shift+0 types '=' -> SYM+L; French 'é' on Digit2 -> 2.
  kb.event('ShiftLeft', 'Shift', true);
  kb.event('Digit0', '=', true);
  assert.deepEqual(keys(), [K.L, K.SYM]);
  kb.releaseAll();
  kb.event('Digit2', 'é', true);
  assert.deepEqual(keys(), [K.N2]);
  kb.releaseAll();
  // Backspace = CAPS+0, cursor left = CAPS+5, Esc = BREAK.
  kb.event('Backspace', 'Backspace', true);
  assert.deepEqual(keys(), [K.CAPS, K.N0]);
  kb.releaseAll();
  kb.event('ArrowLeft', 'ArrowLeft', true);
  assert.deepEqual(keys(), [K.CAPS, K.N5]);
  kb.releaseAll();
  // Cursor joystick.
  kb.joystick = true;
  kb.event('ArrowLeft', 'ArrowLeft', true);
  kb.event('AltRight', 'AltGraph', true);
  assert.equal(kb.state().joy, 2 | 16);
  assert.deepEqual(keys(), []);
  // Positional: Right Shift is SYMBOL SHIFT.
  const pk = new Keyboard();
  pk.mode = 'positional';
  pk.event('ShiftRight', 'Shift', true);
  pk.event('KeyP', 'P', true);
  assert.deepEqual([...pk.state().keys].sort((a, b) => a - b), [K.P, K.SYM]);
});

await test('input.js: hub merges sources and holds touch taps for 3 frames', () => {
  const calls = [];
  const fake = { key: (i, dn) => calls.push(['key', i, dn]), joystick: (k, b) => calls.push(['joy', k, b]), release_all_keys() {} };
  const hub = new InputHub();
  hub.attach(fake);
  hub.setKeys('kbd', [K.A]);
  hub.press('osk', K.A); // same key from another source: no second event
  assert.deepEqual(calls, [['key', K.A, true]]);
  hub.setKeys('kbd', []);
  assert.equal(calls.length, 1, 'still held by the touch source');
  hub.release('osk', K.A, 3); // released at once: deferred
  assert.equal(calls.length, 1);
  hub.tick();
  hub.tick();
  assert.equal(calls.length, 1);
  hub.tick();
  assert.deepEqual(calls[1], ['key', K.A, false]);
  hub.setJoy('pad', 16);
  hub.setJoy('touch', 1);
  assert.deepEqual(calls.at(-1), ['joy', 0, 17]);
  hub.setJoyKind(3);
  assert.deepEqual(calls.slice(-2), [['joy', 0, 0], ['joy', 3, 17]]);
});

await test('video.js: border crops, PAL aspect and letterbox match the desktop', () => {
  assert.deepEqual(borderCrop('full'), [0, 0, 352, 296]);
  assert.deepEqual(borderCrop('normal'), [16, 16, 320, 256]);
  assert.deepEqual(borderCrop('none'), [48, 48, 256, 192]);
  assert.ok(Math.abs(palPixelAspect(3500000) - 1.0536) < 1e-3);
  // 3x integer scaling of the full frame with square pixels in 1920x1080.
  assert.deepEqual(letterbox(1920, 1080, 352, 296, 1, true), [432, 96, 1056, 888]);
  // Fit: the height fills, the width follows the aspect.
  const [, , w, h] = letterbox(1000, 500, 352, 296, 1, false);
  assert.equal(h, 500);
  assert.equal(w, Math.round((352 * 500) / 296));
});

await test('runner.js: 50.08 Hz machine frames on 30/60/75/144 Hz displays, locked on 50 Hz', () => {
  globalThis.requestAnimationFrame = () => 0;
  const run = (displayHz, jitterMs, seconds = 30) => {
    let frames = 0;
    const perTick = [];
    const emu = {
      frame_hz: () => 3500000 / 69888,
      run_frame: () => {
        frames++;
        return 0;
      },
      set_frame_skip() {}, discard_audio() {}, take_audio: () => 0, set_sample_rate() {}, cpu_speed: () => 1, rzx_status: () => [],
    };
    const app = {
      emu, audio: { running: false }, hub: { tick() {} }, gamepads: { poll() {} },
      settings: { get: () => false }, draw() {},
    };
    const r = new Runner(app);
    let seed = 1;
    const rnd = () => ((seed = (seed * 1103515245 + 12345) & 0x7fffffff) / 0x7fffffff) - 0.5;
    let t = 1000;
    for (let i = 0; i < displayHz * seconds; i++) {
      const before = frames;
      r.tick(t + rnd() * 2 * jitterMs);
      perTick.push(frames - before);
      t += 1000 / displayHz;
    }
    const warm = perTick.slice(displayHz * 2);
    return { rate: frames / seconds, locked: r.locked, uneven: warm.filter((n) => n !== 1).length };
  };
  const out = {};
  for (const [hz, jit] of [[60, 1], [144, 0.5], [30, 2], [75, 1]]) {
    const x = run(hz, jit);
    out[`${hz} Hz`] = x.rate.toFixed(3);
    assert.ok(Math.abs(x.rate - 50.08) < 0.1, `${hz} Hz display: ${x.rate} frames/s`);
  }
  const p50 = run(50, 1);
  out['50 Hz (locked)'] = `${p50.rate.toFixed(3)}, ${p50.uneven} uneven ticks`;
  assert.ok(p50.locked && p50.uneven === 0, JSON.stringify(p50));
  report.pacing = out;
});

// ------------------------------------------------------------------ report

console.log('\n' + results.join('\n'));
console.log('\nmodels:', JSON.parse(models()).map((m) => `${m.id} ${m.hz.toFixed(3)} Hz`).join(', '));
console.log(JSON.stringify(report, null, 2));
console.log(failed ? `\n${failed} FAILED` : '\nall passed');
process.exit(failed ? 1 : 0);
