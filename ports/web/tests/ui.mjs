// Browser check of the built app with Playwright's headless Chromium:
// screenshots (desktop, phone portrait with the on-screen keyboard, phone
// landscape with the touch joystick), WebGL2 filters, touch typing, file
// loading, save states, sound start on a gesture, the built-in demo game
// (first-run hint and menu entry, loaded to its title, also offline), and
// offline start through the service worker. It only talks to the local
// server given as BASE.
//
//   (cd dist && python3 -m http.server --bind 127.0.0.1 8765) &
//   PLAYWRIGHT_DIR=/path/with/node_modules/playwright OUT=/tmp/shots node tests/ui.mjs
//
// Playwright is not a dependency of the app; install it anywhere
// (`npm install playwright && npx playwright install chromium`), or point
// CHROMIUM at an installed Chrome/Chromium binary instead of Playwright's.

import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { TEST_DATA } from './util.mjs';

const BASE = process.env.BASE || 'http://127.0.0.1:8765/';
const OUT = process.env.OUT || path.resolve('ui-shots');
const require = createRequire(path.join(process.env.PLAYWRIGHT_DIR || process.cwd(), 'x.js'));
const { chromium } = require('playwright');

fs.mkdirSync(OUT, { recursive: true });
const shots = [];
const log = [];

let failures = 0;
function check(ok, what) {
  log.push(`${ok ? 'ok  ' : 'FAIL'} ${what}`);
  if (!ok) failures++;
}

const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM || undefined,
  args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'],
});

function watch(page, label) {
  page.on('console', (m) => {
    if (m.type() === 'error' || m.type() === 'warning') log.push(`[${label}] console.${m.type()}: ${m.text()}`);
  });
  page.on('pageerror', (e) => log.push(`[${label}] pageerror: ${e.message}`));
  page.on('request', (r) => {
    if (!r.url().startsWith(BASE) && !r.url().startsWith('blob:') && !r.url().startsWith('data:')) {
      log.push(`[${label}] EXTERNAL REQUEST: ${r.url()}`);
    }
  });
}

async function ready(page) {
  await page.waitForFunction(() => window.ferrite && window.ferrite.emu && document.getElementById('splash').hidden, null, { timeout: 20000 });
}

/** Glimmerwood's title page (as tests/wasm.test.mjs): tagline row attributes all 0x05. */
async function waitForDemoTitle(page, timeout) {
  return page.waitForFunction(() => {
    const s = window.ferrite.emu.save_screen();
    for (let i = 0; i < 25; i++) if (s[6144 + 6 * 32 + 3 + i] !== 5) return false;
    return true;
  }, null, { timeout, polling: 50 }).then(() => true, () => false);
}

const errorToasts = (page) => page.evaluate(() => [...document.querySelectorAll('.toast.error')].map((t) => t.textContent));

async function shot(page, name) {
  const file = path.join(OUT, `${name}.png`);
  await page.screenshot({ path: file });
  shots.push(file);
}

// ------------------------------------------------------------------ desktop

{
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
  const page = await ctx.newPage();
  watch(page, 'desktop');
  await page.goto(BASE);
  await ready(page);
  const info = await page.evaluate(() => ({ video: window.ferrite.video.kind, model: window.ferrite.emu.model(), coarse: window.ferrite.coarse }));
  log.push(`desktop: video ${info.video}, model ${info.model}`);
  check(info.video === 'WebGL2', 'WebGL2 renderer');
  check(await page.isVisible('#demo-play'), 'first start: the Play Glimmerwood hint is shown');
  await page.waitForTimeout(3500); // boot to the copyright message
  await shot(page, 'desktop-48k-boot');

  // Raw emulation speed in this browser (48K BASIC idle), then fast-forward.
  const perf = await page.evaluate(() => {
    const app = window.ferrite;
    app.setPaused(true);
    const st = app.emu.save_state();
    for (let i = 0; i < 50; i++) app.emu.run_frame();
    const t0 = performance.now();
    for (let i = 0; i < 3000; i++) {
      app.emu.run_frame();
      app.emu.discard_audio();
    }
    const fps = (3000 / (performance.now() - t0)) * 1000;
    app.emu.load_state(st);
    app.setPaused(false);
    return fps;
  });
  log.push(`browser wasm speed, 48K BASIC idle: ${perf.toFixed(0)} frames/s (${(perf / 50).toFixed(0)}x real time)`);
  await page.evaluate(() => window.ferrite.setFastForward(true));
  await page.waitForTimeout(2200);
  const ff = await page.evaluate(() => window.ferrite.runner.fps);
  await page.evaluate(() => window.ferrite.setFastForward(false));
  log.push(`fast-forward in the page: ${ff.toFixed(0)} emulated frames/s`);
  check(ff > 300, 'fast-forward runs far above real time');

  // A gesture starts the sound.
  await page.mouse.click(640, 400);
  await page.waitForFunction(() => window.ferrite.audio.running, null, { timeout: 5000 }).catch(() => {});
  await page.waitForTimeout(1500);
  const audio = await page.evaluate(() => ({ running: window.ferrite.audio.running, err: window.ferrite.audio.error, q: window.ferrite.audio.queuedMs, rate: window.ferrite.audio.deviceRate, st: window.ferrite.audio.stats }));
  log.push(`audio after click: ${JSON.stringify(audio)}`);

  // Type with the PC keyboard: PRINT "hi" (P is PRINT in K mode).
  // Instantaneous key events (press = down+up at once) must still reach the
  // ROM. Double letters need the ROM's repeat gap, as on a real Spectrum.
  await page.keyboard.press('p');
  await page.waitForTimeout(150);
  for (const ch of '"hello web"') {
    await page.keyboard.type(ch);
    await page.waitForTimeout(140);
  }
  await page.keyboard.press('Enter');
  await page.waitForTimeout(600);
  const top = await page.evaluate(() => {
    const e = window.ferrite.emu;
    // First character cell row of the screen as raw bytes (non-zero = text).
    let n = 0;
    for (let col = 0; col < 32; col++) for (let i = 0; i < 8; i++) if (e.peek(0x4000 + (i << 8) + col)) n++;
    return n;
  });
  log.push(`desktop typed PRINT: ${top} non-zero bytes on the top text row`);
  await shot(page, 'desktop-typed');
  check(top > 20, 'PRINT output visible');

  // Statistics overlay, CRT filter.
  await page.keyboard.press('Shift+F12');
  await page.evaluate(() => window.ferrite.settings.set('filter', 'crt'));
  await page.waitForTimeout(1200);
  await shot(page, 'desktop-crt-stats');
  const stats = await page.evaluate(() => document.getElementById('stats').textContent);
  log.push(`stats overlay:\n${stats}`);

  // PAL filter.
  await page.evaluate(() => window.ferrite.settings.set('filter', 'pal'));
  await page.waitForTimeout(500);
  await shot(page, 'desktop-pal');
  await page.evaluate(() => {
    window.ferrite.settings.set('filter', 'smooth');
    window.ferrite.settings.set('stats', false);
  });

  // Open hello.tap through the file picker.
  await page.setInputFiles('#file-input', path.join(TEST_DATA, 'hello.tap'));
  await page.waitForTimeout(4000);
  await shot(page, 'desktop-hello-tap');
  check(!(await page.isVisible('#demo-hint')), 'opening a file hides the Play Glimmerwood hint');
  await page.click('#btn-keyboard');
  await page.waitForTimeout(400);
  await shot(page, 'desktop-keyboard');
  await page.click('#btn-keyboard');

  // Save state to slot 2, change the machine, load it back.
  await page.evaluate(() => window.ferrite.saveSlot(2));
  await page.waitForTimeout(500);
  await page.evaluate(() => window.ferrite.setModel('128k'));
  await page.waitForTimeout(300);
  await page.evaluate(() => window.ferrite.loadSlot(2));
  await page.waitForTimeout(300);
  const after = await page.evaluate(() => window.ferrite.emu.model());
  log.push(`state slot 2 restored model: ${after}`);
  check(after === '48k', 'state slot restores the 48K');

  // Menu with the save states open.
  await page.click('#btn-menu');
  await page.evaluate(() => window.ferrite.menu.open('states'));
  await page.waitForTimeout(700);
  await shot(page, 'desktop-menu-states');
  // Every section opens without errors; the tape deck lists the blocks.
  for (const id of ['machine', 'hardware', 'tape', 'disks', 'display', 'sound', 'controls', 'about']) {
    await page.evaluate((x) => window.ferrite.menu.open(x), id);
    await page.waitForTimeout(150);
  }
  const blocks = await page.evaluate(() => document.querySelectorAll('.tape-list div').length);
  check(blocks === 2, `tape deck lists the blocks (${blocks})`);
  await page.evaluate(() => window.ferrite.menu.open('tape'));
  await page.waitForTimeout(300);
  await shot(page, 'desktop-menu-tape');
  await page.keyboard.press('Escape');
  check(await page.evaluate(() => !window.ferrite.menu.isOpen()), 'Escape closes the menu');

  // The built-in demo game from the menu: the bundled tape fetched from the
  // app's origin, on the 128K, opened like a file, fast-forwarded while its
  // turbo blocks play, up to the title screen.
  await page.evaluate(() => {
    const r = window.ferrite.runner;
    window.demoRun = { ffTicks: 0, frames0: r.frames };
    r.onFrames(() => {
      if (r.fastForward) window.demoRun.ffTicks++;
    });
  });
  await page.click('#btn-menu');
  await page.evaluate(() => {
    document.getElementById('menu-body').scrollTop = 0;
  });
  await page.waitForTimeout(300);
  check(await page.isVisible('#menu-demo'), 'the menu has a Play Glimmerwood entry');
  await shot(page, 'desktop-menu-demo');
  const t0 = Date.now();
  await page.click('#menu-demo');
  const titleUp = await waitForDemoTitle(page, 120000);
  const secs = (Date.now() - t0) / 1000;
  const demo = await page.evaluate(() => ({
    model: window.ferrite.emu.model(), menuOpen: window.ferrite.menu.isOpen(), ff: window.ferrite.runner.fastForward,
    ffTicks: window.demoRun.ffTicks, frames: window.ferrite.runner.frames - window.demoRun.frames0,
  }));
  const demoErrors = await errorToasts(page);
  log.push(`Play Glimmerwood: title after ${secs.toFixed(1)} s, ${demo.frames} emulated frames, fast-forward in ${demo.ffTicks} display frames, model ${demo.model}${demoErrors.length ? ', errors: ' + demoErrors.join('; ') : ''}`);
  check(titleUp && demo.model === '128k' && !demo.menuOpen && !demoErrors.length, 'Menu > Play Glimmerwood loads the bundled tape on the 128K to the title');
  check(demo.ffTicks > 0 && !demo.ff, 'its turbo blocks ran fast-forwarded, the title runs at real speed');
  await page.waitForTimeout(800);
  await shot(page, 'desktop-glimmerwood-title');

  // Timex hi-res framebuffer and full screen layout with integer scaling.
  await page.evaluate(() => {
    window.ferrite.settings.set('integer', true);
    window.ferrite.setModel('tc2048');
  });
  await page.waitForTimeout(3000);
  await shot(page, 'desktop-tc2048-integer');
  await page.evaluate(() => window.ferrite.settings.set('integer', false));

  // Offline: the service worker serves the app shell and the wasm.
  await page.evaluate(() => navigator.serviceWorker.ready);
  await page.reload();
  await ready(page);
  const controlled = await page.evaluate(() => !!navigator.serviceWorker.controller);
  await ctx.setOffline(true);
  await page.reload();
  await ready(page);
  const offlineOk = await page.evaluate(() => !!window.ferrite.emu && window.ferrite.emu.frame_count() >= 0);
  log.push(`service worker controls page: ${controlled}; offline reload ok: ${offlineOk}`);
  check(controlled && offlineOk, 'offline start through the service worker');
  // The demo tape is precached too.
  await page.click('#btn-menu');
  await page.waitForTimeout(300);
  await page.click('#menu-demo');
  const offlineDemo = await page.waitForFunction(() => window.ferrite.emu.model() === '128k' && window.ferrite.emu.tape_summary().length > 0,
    null, { timeout: 10000 }).then(() => true, () => false);
  const offlineErrors = await errorToasts(page);
  check(offlineDemo && !offlineErrors.length, `Play Glimmerwood works offline${offlineErrors.length ? ': ' + offlineErrors.join('; ') : ''}`);
  await ctx.setOffline(false);
  await ctx.close();
}

// ------------------------------------------------------------------ phone portrait

{
  const ctx = await browser.newContext({
    viewport: { width: 390, height: 844 }, deviceScaleFactor: 3, isMobile: true, hasTouch: true,
    userAgent: 'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Mobile Safari/537.36',
  });
  const page = await ctx.newPage();
  watch(page, 'phone');
  await page.goto(BASE);
  await ready(page);
  const coarse = await page.evaluate(() => window.ferrite.coarse);
  log.push(`phone: coarse pointer ${coarse}`);
  check(await page.isVisible('#demo-play'), 'phone: the Play Glimmerwood hint is shown');
  await page.evaluate(() => window.ferrite.reset(true));
  await page.waitForTimeout(3500);
  // Tap keys on the on-screen keyboard: P (PRINT), then SYM latched + P ("), 7, SYM + P, ENTER.
  const tapKey = async (label) => {
    const b = page.locator('#zxkb button', { has: page.locator('.main', { hasText: new RegExp(`^${label}$`) }) }).first();
    await b.tap();
    await page.waitForTimeout(160);
  };
  await tapKey('P');
  await tapKey('SYM');
  await tapKey('P');
  await tapKey('7');
  await tapKey('SYM');
  await tapKey('P');
  await tapKey('ENTER');
  await page.waitForTimeout(500);
  const typed = await page.evaluate(() => {
    const e = window.ferrite.emu;
    let n = 0;
    for (let col = 0; col < 32; col++) for (let i = 0; i < 8; i++) if (e.peek(0x4000 + (i << 8) + col)) n++;
    return n;
  });
  log.push(`phone typed PRINT "7": ${typed} non-zero bytes on the top text row`);
  check(typed > 4, 'touch typing printed something');
  await shot(page, 'phone-portrait-keyboard');
  // Joystick panel as well.
  await page.click('#btn-joystick');
  await page.waitForTimeout(500);
  await shot(page, 'phone-portrait-keyboard-joystick');
  // Tap the hint: Glimmerwood to its title.
  await page.tap('#demo-play');
  const phoneTitle = await waitForDemoTitle(page, 120000);
  check(phoneTitle && !(await page.isVisible('#demo-hint')), 'phone: tapping Play Glimmerwood loads it to the title');
  await page.waitForTimeout(800);
  await shot(page, 'phone-portrait-glimmerwood');
  await page.click('#btn-menu');
  await page.waitForTimeout(400);
  await shot(page, 'phone-portrait-menu');
  await ctx.close();
}

// ------------------------------------------------------------------ phone landscape

{
  const ctx = await browser.newContext({
    viewport: { width: 844, height: 390 }, deviceScaleFactor: 3, isMobile: true, hasTouch: true,
  });
  const page = await ctx.newPage();
  watch(page, 'landscape');
  await page.goto(BASE);
  await ready(page);
  await page.evaluate(() => {
    window.ferrite.settings.set('showJoystick', true);
    window.ferrite.settings.set('showKeyboard', false);
  });
  await page.setInputFiles('#file-input', path.join(TEST_DATA, 'hello.tap'));
  await page.waitForTimeout(3500);
  await shot(page, 'phone-landscape-joystick');
  // The side d-pad drives the Kempston joystick.
  const pad = page.locator('#joy-left .dpad');
  const box = await pad.boundingBox();
  await page.evaluate(({ x, y }) => {
    const el = document.querySelector('#joy-left .dpad');
    el.dispatchEvent(new PointerEvent('pointerdown', { pointerId: 7, clientX: x, clientY: y, bubbles: true, pointerType: 'touch' }));
  }, { x: box.x + box.width * 0.95, y: box.y + box.height / 2 });
  const joy = await page.evaluate(() => window.ferrite.hub.joySent);
  log.push(`landscape d-pad right -> joystick bits ${joy}`);
  check(joy === 1, 'd-pad right = Kempston right');
  await page.evaluate(() => {
    const el = document.querySelector('#joy-left .dpad');
    el.dispatchEvent(new PointerEvent('pointerup', { pointerId: 7, bubbles: true, pointerType: 'touch' }));
  });
  await page.evaluate(() => window.ferrite.settings.set('showKeyboard', true));
  await page.waitForTimeout(400);
  await shot(page, 'phone-landscape-keyboard');
  await ctx.close();
}

await browser.close();
check(!log.some((l) => l.includes('EXTERNAL REQUEST')), 'no requests to other origins');
check(!log.some((l) => l.includes('pageerror')), 'no uncaught page errors');
console.log(log.join('\n'));
console.log('\nscreenshots:\n' + shots.join('\n'));
console.log(failures ? `\n${failures} FAILED` : '\nall checks passed');
process.exit(failures ? 1 : 0);
