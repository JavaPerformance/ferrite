// A small LSP client over a child process's stdio: JSON-RPC 2.0 with
// LSP's Content-Length framing. It does not use the VS Code API, so
// node can run it alone (test/smoke.js).
'use strict';

const { spawn } = require('child_process');

class Client {
  /**
   * @param {string} command the server (zx-lang-server)
   * @param {string[]} args
   * @param {{env?: object, cwd?: string}} [opts]
   */
  constructor(command, args, opts = {}) {
    this.nextId = 1;
    this.pending = new Map();
    this.buf = Buffer.alloc(0);
    this.onNotification = () => {};
    this.onRequest = () => null;
    this.onLog = () => {};
    this.onExit = () => {};
    this.exited = false;
    this.proc = spawn(command, args, { stdio: ['pipe', 'pipe', 'pipe'], env: opts.env || process.env, cwd: opts.cwd });
    this.proc.stdout.on('data', (d) => this._data(d));
    this.proc.stderr.on('data', (d) => this.onLog(d.toString()));
    this.proc.stdin.on('error', () => {});
    this.proc.on('error', (e) => this._gone(e));
    this.proc.on('exit', (code) => this._gone(new Error(`zx-lang-server exited (${code})`), code));
  }

  _gone(err, code) {
    if (this.exited) return;
    this.exited = true;
    for (const p of this.pending.values()) p.reject(err);
    this.pending.clear();
    this.onExit(err, code);
  }

  _data(chunk) {
    this.buf = Buffer.concat([this.buf, chunk]);
    for (;;) {
      const sep = this.buf.indexOf('\r\n\r\n');
      if (sep < 0) return;
      const m = /Content-Length:\s*(\d+)/i.exec(this.buf.subarray(0, sep).toString('ascii'));
      const len = m ? Number(m[1]) : 0;
      if (this.buf.length < sep + 4 + len) return;
      const body = this.buf.subarray(sep + 4, sep + 4 + len).toString('utf8');
      this.buf = this.buf.subarray(sep + 4 + len);
      let msg;
      try {
        msg = JSON.parse(body);
      } catch (e) {
        this.onLog(`not JSON from the server: ${e}\n`);
        continue;
      }
      this._message(msg);
    }
  }

  _message(m) {
    if (m.method !== undefined && m.id !== undefined) {
      // A request from the server (workspace/inlayHint/refresh).
      Promise.resolve()
        .then(() => this.onRequest(m.method, m.params))
        .then(
          (r) => this._send({ jsonrpc: '2.0', id: m.id, result: r === undefined ? null : r }),
          (e) => this._send({ jsonrpc: '2.0', id: m.id, error: { code: -32603, message: String(e) } }),
        );
    } else if (m.method !== undefined) {
      this.onNotification(m.method, m.params);
    } else {
      const p = this.pending.get(m.id);
      if (!p) return;
      this.pending.delete(m.id);
      if (m.error) {
        const e = new Error(m.error.message);
        e.code = m.error.code;
        p.reject(e);
      } else {
        p.resolve(m.result);
      }
    }
  }

  _send(m) {
    if (this.exited) return;
    const body = Buffer.from(JSON.stringify(m), 'utf8');
    this.proc.stdin.write(Buffer.concat([Buffer.from(`Content-Length: ${body.length}\r\n\r\n`, 'ascii'), body]));
  }

  /**
   * A request; `token` (a VS Code CancellationToken) sends $/cancelRequest.
   * Rejects with the server's error (`code` -32800 when cancelled).
   */
  request(method, params, token) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      if (this.exited) {
        reject(new Error('zx-lang-server is not running'));
        return;
      }
      let sub;
      const done = (f) => (v) => {
        if (sub) sub.dispose();
        f(v);
      };
      this.pending.set(id, { resolve: done(resolve), reject: done(reject) });
      this._send({ jsonrpc: '2.0', id, method, params });
      if (token) {
        sub = token.onCancellationRequested(() => {
          if (this.pending.has(id)) this.notify('$/cancelRequest', { id });
        });
      }
    });
  }

  notify(method, params) {
    this._send({ jsonrpc: '2.0', method, params });
  }

  /** shutdown, then exit; the process is killed if it lingers. */
  async stop() {
    if (this.exited) return;
    try {
      await Promise.race([this.request('shutdown', null), new Promise((_, r) => setTimeout(() => r(new Error('timeout')), 2000))]);
    } catch (_) {
      // Exit anyway.
    }
    this.notify('exit', null);
    await new Promise((resolve) => {
      if (this.exited) return resolve();
      const t = setTimeout(() => {
        this.proc.kill();
        resolve();
      }, 2000);
      this.proc.once('exit', () => {
        clearTimeout(t);
        resolve();
      });
    });
  }
}

module.exports = { Client };
