// The playable release page (U4.1 D15), headless in Node: the release's
// `web/` folder as Ferrite's Release button made it (index.html with the
// Play section, play/ with this web port and the game in its
// <meta name="ferrite-release">). Loads the page's own copy of the
// WebAssembly module, reads the game as the app does (js/release.js), opens
// its tape on its machine with the app's default options, and runs it until
// the CPU reaches the game's entry point; then a few seconds more, and the
// screen must have changed from the ROM's.
//
// Also: the page and play/ are self-contained (no other site; the CSP's
// connect-src 'self'), and the file:// advice is the same in the classic
// guard script and in release.js.
//
// Run: node tests/release.test.mjs RELEASE/web
// (the studio's test `release::web::tests::playable_page_reaches_its_entry_in_node`
// makes a release and runs this on it).

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const webDir = process.argv[2];
if (!webDir) {
  console.error('usage: node tests/release.test.mjs RELEASE/web');
  process.exit(2);
}
const t0 = performance.now();
const results = [];
let failed = 0;
const report = {};

async function test(name, fn) {
  const t = performance.now();
  try {
    await fn();
    results.push(`ok   ${name} (${(performance.now() - t).toFixed(0)} ms)`);
  } catch (e) {
    failed++;
    results.push(`FAIL ${name}: ${e.stack || e}`);
  }
  console.log(results[results.length - 1]);
}

const play = path.join(webDir, 'play');
const index = fs.readFileSync(path.join(webDir, 'index.html'), 'utf8');
const playIndex = fs.readFileSync(path.join(play, 'index.html'), 'utf8');

/** Decode the HTML entities Ferrite's esc() writes. */
const unesc = (s) => s.replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&');

const { parseRelease, FILE_ADVICE } = await import(pathToFileURL(path.join(play, 'js/release.js')).href);
const meta = /<meta name="ferrite-release" content="([^"]*)">/.exec(playIndex);
const rel = parseRelease(meta && unesc(meta[1]));

function dirSize(d) {
  let n = 0;
  for (const e of fs.readdirSync(d, { withFileTypes: true })) {
    const p = path.join(d, e.name);
    n += e.isDirectory() ? dirSize(p) : fs.statSync(p).size;
  }
  return n;
}

await test('the page embeds play/index.html and play/ names its game', () => {
  assert.ok(index.includes('<iframe src="play/index.html"'), 'no Play iframe in index.html');
  assert.ok(rel, 'no ferrite-release meta in play/index.html');
  assert.ok(rel.tape.startsWith('../files/'), rel.tape);
  assert.ok(Number.isInteger(rel.entry), 'the release names no entry point');
  assert.ok(!/rel="manifest"/.test(playIndex), 'play/ is not the installable app');
  assert.ok(!fs.existsSync(path.join(play, 'sw.js')), 'no service worker in play/');
  assert.ok(!fs.existsSync(path.join(play, 'games')), 'no demo game in play/');
  report.game = { title: rel.title, model: rel.model, tape: rel.tape, entry: rel.entry };
  report.pageBytes = dirSize(webDir);
  report.playBytes = dirSize(play);
});

await test('nothing from other sites: CSP connect-src \'self\', no http(s) in play/', () => {
  const csp = /http-equiv="Content-Security-Policy" content="([^"]*)"/.exec(playIndex);
  assert.ok(csp, 'no CSP');
  const parts = Object.fromEntries(csp[1].split(';').map((x) => x.trim().split(/\s+/)).map(([k, ...v]) => [k, v.join(' ')]));
  assert.equal(parts['connect-src'], "'self'");
  assert.equal(parts['default-src'], "'self'");
  assert.ok(!/(src|href)="(https?:)?\/\//i.test(index + playIndex), 'a link to another site');
  const walk = (d) => fs.readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(path.join(d, e.name)) : [path.join(d, e.name)]));
  for (const f of walk(play).filter((f) => /\.(html|js|css)$/.test(f))) {
    const text = fs.readFileSync(f, 'utf8').replace(/http:\/\/www\.w3\.org\/(2000\/svg|1999\/xlink|1999\/xhtml)/g, '');
    assert.ok(!/https?:/i.test(text), `${path.relative(webDir, f)} names another site`);
  }
});

await test('the file:// advice is the same in guard.js and release.js', () => {
  const guard = fs.readFileSync(path.join(play, 'js/guard.js'), 'utf8');
  assert.ok(playIndex.indexOf('src="js/guard.js"') < playIndex.indexOf('src="js/app.js"'), 'the guard runs before the app');
  // The guard's literal, evaluated as the browser would.
  const lit = /var ADVICE =\s*([\s\S]*?);\n/.exec(guard);
  assert.ok(lit, 'no ADVICE in guard.js');
  assert.equal(new Function(`return ${lit[1]}`)(), FILE_ADVICE);
  assert.ok(FILE_ADVICE.includes('python3 -m http.server'));
});

await test('the page\'s game reaches its entry point (the app\'s defaults, as after the click)', async () => {
  const mod = await import(pathToFileURL(path.join(play, 'pkg/ferrite_web.js')).href);
  const bytes = fs.readFileSync(path.join(play, 'pkg/ferrite_web_bg.wasm'));
  const tLoad = performance.now();
  const wasm = mod.initSync({ module: bytes });
  const { DEFAULTS } = await import(pathToFileURL(path.join(play, 'js/storage.js')).href);
  const tape = fs.readFileSync(path.resolve(play, decodeURIComponent(rel.tape)));
  const emu = new mod.Emu(rel.model);
  assert.equal(emu.model(), rel.model);
  emu.set_sample_rate(48000);
  // The app's machine options (app.js OPTIONS) at their defaults.
  for (const [k, name] of [['tapeFastLoad', 'tape_fast_load'], ['tapeAccelerate', 'tape_accelerate'], ['tapeAutoPlay', 'tape_auto_play'], ['tapeSound', 'tape_sound']]) {
    emu.set_option(name, DEFAULTS[k] ? 1 : 0);
  }
  emu.reset(true); // playRelease(): a power-cycled machine, then the tape
  const romScreen = emu.save_screen();
  emu.set_breakpoints(Uint16Array.of(rel.entry));
  const info = JSON.parse(emu.load_file(rel.name, tape));
  assert.equal(info.kind, 'tape');
  let frames = 0;
  let loading = 0;
  let hit = false;
  while (frames < 50 * 120 && !hit) {
    const f = emu.run_frame();
    emu.take_audio();
    frames++;
    if (f & 2) loading++;
    hit = (f & 1) === 1 && emu.pc() === rel.entry;
  }
  assert.ok(hit, `entry ${rel.entry} not reached in ${frames} frames (pc ${emu.pc()})`);
  const toEntryMs = performance.now() - tLoad;
  emu.set_breakpoints(new Uint16Array(0));
  for (let i = 0; i < 150; i++) {
    emu.run_frame();
    emu.take_audio();
  }
  const scr = emu.save_screen();
  let diff = 0;
  for (let i = 0; i < scr.length; i++) if (scr[i] !== romScreen[i]) diff++;
  assert.ok(diff > 0, 'the screen did not change after the game started');
  report.toEntry = {
    frames,
    emulatedSeconds: +(frames / emu.frame_hz()).toFixed(2),
    tapeLoadingFrames: loading,
    // Node, this machine: module instantiation + loading at full speed.
    wallMs: Math.round(toEntryMs),
  };
  void wasm;
  emu.free();
});

console.log(JSON.stringify(report));
console.log(`${results.length - failed} of ${results.length} passed in ${((performance.now() - t0) / 1000).toFixed(1)} s`);
process.exit(failed ? 1 : 0);
