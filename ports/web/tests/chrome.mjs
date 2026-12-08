// A small headless-Chrome driver for the browser tests (no dependencies):
// the DevTools protocol over a pipe (--remote-debugging-pipe), so no port
// is opened. Run the tests inside `unshare -n` (no network at all; the
// loopback is brought up for the tests' own local server):
//
//   unshare -n sh -c 'ip link set lo up && node tests/release-browser.mjs ...'
//
// The browser gets a throwaway profile, no sound (--mute-audio) and no
// sandbox (this machine's Chrome needs --no-sandbox). CHROME=path picks the
// binary (default /usr/bin/google-chrome-beta).

import { spawn } from 'node:child_process';
import fs from 'node:fs';

export const CHROME = process.env.CHROME || '/usr/bin/google-chrome-beta';

export async function launch({ profile, width = 1280, height = 1400 }) {
  fs.rmSync(profile, { recursive: true, force: true });
  fs.mkdirSync(profile, { recursive: true });
  const args = [
    '--headless=new',
    '--no-sandbox',
    '--mute-audio',
    `--user-data-dir=${profile}`,
    '--remote-debugging-pipe',
    '--no-first-run',
    '--no-default-browser-check',
    '--disable-background-networking',
    '--disable-component-update',
    '--disable-sync',
    '--disable-extensions',
    '--disable-default-apps',
    '--metrics-recording-only',
    '--disable-features=Translate,MediaRouter,OptimizationHints',
    '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1',
    '--use-angle=swiftshader',
    '--enable-unsafe-swiftshader',
    `--window-size=${width},${height}`,
    'about:blank',
  ];
  const child = spawn(CHROME, args, { stdio: ['ignore', 'ignore', 'pipe', 'pipe', 'pipe'] });
  let stderr = '';
  child.stderr.on('data', (d) => (stderr += d));
  const out = child.stdio[3];
  const inp = child.stdio[4];
  let buf = '';
  let id = 0;
  const pending = new Map();
  const listeners = [];
  inp.on('data', (d) => {
    buf += d.toString('utf8');
    let i;
    while ((i = buf.indexOf('\0')) >= 0) {
      const msg = JSON.parse(buf.slice(0, i));
      buf = buf.slice(i + 1);
      if (msg.id && pending.has(msg.id)) {
        const { resolve, reject } = pending.get(msg.id);
        pending.delete(msg.id);
        if (msg.error) reject(new Error(`${msg.error.message} ${msg.error.data || ''}`));
        else resolve(msg.result);
      } else if (msg.method) {
        for (const l of listeners) l(msg);
      }
    }
  });
  const exited = new Promise((r) => child.on('exit', r));
  const send = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const m = { id: ++id, method, params };
      if (sessionId) m.sessionId = sessionId;
      pending.set(m.id, { resolve, reject });
      out.write(JSON.stringify(m) + '\0');
    });
  const { targetInfos } = await send('Target.getTargets');
  const page = targetInfos.find((t) => t.type === 'page');
  const { sessionId } = await send('Target.attachToTarget', { targetId: page.targetId, flatten: true });
  const s = (method, params) => send(method, params, sessionId);
  await s('Page.enable');
  await s('Runtime.enable');
  await s('Network.enable');
  const requests = [];
  const console_ = [];
  listeners.push((m) => {
    if (m.method === 'Network.requestWillBeSent') requests.push(m.params.request.url);
    if (m.method === 'Runtime.consoleAPICalled') console_.push(m.params.args.map((a) => a.value ?? a.description).join(' '));
    if (m.method === 'Runtime.exceptionThrown') console_.push(`exception: ${m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text}`);
  });
  const b = {
    child,
    requests,
    console: console_,
    stderr: () => stderr,
    send: s,
    async goto(url, waitMs = 0) {
      const loaded = new Promise((r) => {
        const l = (m) => {
          if (m.method === 'Page.loadEventFired') {
            listeners.splice(listeners.indexOf(l), 1);
            r();
          }
        };
        listeners.push(l);
      });
      await s('Page.navigate', { url });
      await Promise.race([loaded, sleep(15000)]);
      if (waitMs) await sleep(waitMs);
    },
    async eval(expr) {
      const r = await s('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true });
      if (r.exceptionDetails) throw new Error(`${expr}: ${r.exceptionDetails.exception?.description || r.exceptionDetails.text}`);
      return r.result.value;
    },
    /** Wait until `expr` is truthy (polled), at most `ms`; its value or null. */
    async until(expr, ms) {
      const t = performance.now();
      while (performance.now() - t < ms) {
        const v = await b.eval(expr).catch(() => null);
        if (v) return v;
        await sleep(50);
      }
      return null;
    },
    async click(x, y) {
      for (const type of ['mouseMoved', 'mousePressed', 'mouseReleased']) {
        await s('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 });
      }
    },
    async shot(file, clip) {
      const r = await s('Page.captureScreenshot', { format: 'png', ...(clip ? { clip: { ...clip, scale: 1 } } : {}) });
      fs.writeFileSync(file, Buffer.from(r.data, 'base64'));
    },
    async close() {
      try {
        await send('Browser.close');
      } catch {
        /* already gone */
      }
      const t = setTimeout(() => child.kill('SIGKILL'), 5000);
      await exited;
      clearTimeout(t);
      fs.rmSync(profile, { recursive: true, force: true });
    },
  };
  return b;
}

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
