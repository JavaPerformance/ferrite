// The playable release page (U4.1 D15) in headless Chrome, offline:
//
// * from the disk (file://): the page either runs, or shows the advice to
//   start a local web server (Chrome refuses ES modules from files);
// * over a local server (this script's own, on 127.0.0.1, closed at the
//   end): the release page frames play/, the "Play" button starts the
//   game with a real click (sound allowed after it), and the game reaches
//   its entry point; every request goes to the page's own origin.
//
// Screenshots go to OUT (the release page before and after the click, the
// play page on its own, and the file:// case).
//
// Run (no network at all):
//   unshare -n sh -c 'ip link set lo up && node tests/release-browser.mjs RELEASE/web OUT PROFILE'

import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { launch, sleep } from './chrome.mjs';

const [webDir, outDir, profile] = process.argv.slice(2).map((p) => p && path.resolve(p));
if (!webDir || !outDir || !profile) {
  console.error('usage: node tests/release-browser.mjs RELEASE/web OUTDIR PROFILE_DIR');
  process.exit(2);
}
fs.mkdirSync(outDir, { recursive: true });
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

// A static server for the folder, on the loopback only.
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm', '.png': 'image/png', '.json': 'application/json' };
const served = [];
const server = http.createServer((req, res) => {
  const u = decodeURIComponent(new URL(req.url, 'http://127.0.0.1').pathname);
  served.push(u);
  const f = path.join(webDir, u.endsWith('/') ? `${u}index.html` : u);
  if (!f.startsWith(webDir) || !fs.existsSync(f) || !fs.statSync(f).isFile()) {
    res.writeHead(404).end();
    return;
  }
  res.writeHead(200, { 'Content-Type': TYPES[path.extname(f)] || 'application/octet-stream' });
  res.end(fs.readFileSync(f));
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const origin = `http://127.0.0.1:${server.address().port}`;

const meta = /<meta name="ferrite-release" content="([^"]*)">/.exec(fs.readFileSync(path.join(webDir, 'play/index.html'), 'utf8'));
const rel = JSON.parse(meta[1].replace(/&quot;/g, '"').replace(/&amp;/g, '&'));

const b = await launch({ profile, width: 1100, height: 1500 });
try {
  await test('file://: the play page runs, or says to start a local web server', async () => {
    await b.goto(`file://${webDir}/play/index.html`);
    const st = await b.until(
      `(window.ferrite && 'started') || (document.getElementById('splash').classList.contains('error') && document.getElementById('splash-text').textContent)`,
      15000
    );
    assert.ok(st, 'neither started nor advised');
    report.fileUrl = st === 'started' ? 'runs from file://' : 'advises a local server';
    if (st !== 'started') assert.ok(st.includes('python3 -m http.server --bind 127.0.0.1 8000'), st);
    await b.shot(path.join(outDir, 'play-file-url.png'));
  });

  await test('over a local server: the release page frames the game, a click starts it, it reaches its entry point', async () => {
    b.requests.length = 0;
    const t0 = performance.now();
    await b.goto(`${origin}/index.html`);
    const ready = await b.until(`(() => { const w = document.querySelector('iframe').contentWindow; return !!(w.ferrite && w.ferrite.runner); })()`, 20000);
    assert.ok(ready, `the framed app did not start:\n${b.console.join('\n')}`);
    report.pageToReadyMs = Math.round(performance.now() - t0);
    // The overlay is up; hook the entry point in behind loadData (after
    // playRelease's power cycle), counting frames as the runner runs them.
    await b.eval(`(() => {
      const w = document.querySelector('iframe').contentWindow;
      const app = w.ferrite, emu = app.emu, entry = ${rel.entry};
      w.__entry = null;
      const hit = (f) => { if ((f & 1) && emu.pc() === entry && w.__entry === null) w.__entry = performance.now(); return f; };
      const rf = emu.run_frame.bind(emu);
      emu.run_frame = () => hit(rf());
      emu.run_frames_fast = (n) => { let f = 0; for (let i = 0; i < Math.max(1, n); i++) { emu.set_frame_skip(i + 1 < n); f = hit(rf()); emu.discard_audio(); } emu.set_frame_skip(false); return f; };
      const ld = app.loadData.bind(app);
      app.loadData = (name, data) => { const ok = ld(name, data); emu.set_breakpoints(Uint16Array.of(entry)); return ok; };
      return true;
    })()`);
    const overlay = await b.eval(`!document.querySelector('iframe').contentDocument.getElementById('release-play').hidden`);
    assert.ok(overlay, 'no Play overlay before the click');
    const r = await b.eval(`(() => { const f = document.querySelector('iframe'); f.scrollIntoView({ block: 'center' }); const r = f.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; })()`);
    await sleep(300);
    await b.shot(path.join(outDir, 'release-page-before.png'));
    const title = await b.eval(`document.querySelector('iframe').contentDocument.getElementById('release-title').textContent`);
    assert.equal(title, `Play ${rel.title}`);
    const tClick = await b.eval('performance.now()');
    await b.click(r.x + r.w / 2, r.y + r.h / 2);
    const at = await b.until(`document.querySelector('iframe').contentWindow.__entry`, 30000);
    assert.ok(at, `entry ${rel.entry} not reached:\n${b.console.join('\n')}`);
    report.clickToEntryMs = Math.round(at - tClick);
    await sleep(2500);
    const st = await b.eval(`(() => { const w = document.querySelector('iframe').contentWindow; const a = w.ferrite.audio; return { overlay: !w.document.getElementById('release-play').hidden, model: w.ferrite.emu.model(), audio: a.ctx ? a.ctx.state : 'none', running: !!a.running, error: a.error || null }; })()`);
    assert.equal(st.overlay, false, 'the overlay is still up');
    assert.equal(st.model, rel.model);
    report.audio = st;
    await b.shot(path.join(outDir, 'release-page-playing.png'));
    // Changing the machine from the menu loads the game again on it (the
    // user found it reset to the new machine without the game).
    const otherModel = rel.model === '48k' ? '128k' : '48k';
    await b.eval(`(() => { const w = document.querySelector('iframe').contentWindow; w.__entry = null; w.ferrite.setModel('${otherModel}'); return true; })()`);
    const again = await b.until(`document.querySelector('iframe').contentWindow.__entry`, 30000);
    assert.ok(again, `after switching to the ${otherModel}, entry ${rel.entry} not reached:\n${b.console.join('\n')}`);
    assert.equal(await b.eval(`document.querySelector('iframe').contentWindow.ferrite.emu.model()`), otherModel);
    report.modelSwitchReloads = otherModel;
    const other = b.requests.filter((u) => !u.startsWith(origin) && !u.startsWith('data:') && !u.startsWith('blob:'));
    assert.deepEqual(other, [], 'requests to other origins');
    assert.ok(served.some((u) => u.startsWith('/files/')), 'the tape came from files/');
    report.requests = b.requests.length;
  });

  await test('the play page on its own: Play over the picture', async () => {
    await b.goto(`${origin}/play/index.html`);
    assert.ok(await b.until('!!window.ferrite', 15000));
    await sleep(400);
    await b.shot(path.join(outDir, 'play-page.png'), { x: 0, y: 0, width: 1100, height: 800 });
  });
} finally {
  await b.close();
  server.close();
}
console.log(JSON.stringify(report));
console.log(`${results.length - failed} of ${results.length} passed`);
process.exit(failed ? 1 : 0);
