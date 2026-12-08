// Helpers for the headless tests: load the built wasm module in Node, read
// the Spectrum's text screen, type with the same key mapping as the app.

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const HERE = path.dirname(fileURLToPath(import.meta.url));
export const WEB = path.resolve(HERE, '..');
export const ROOT = path.resolve(WEB, '../..');
export const DIST = path.join(WEB, 'dist');
export const TEST_DATA = path.join(ROOT, 'crates/zx/tests/data');

const ROM48 = fs.readFileSync(path.join(ROOT, 'roms/48.rom'));
const FONT = ROM48.subarray(0x3d00, 0x4000);

/** Import the wasm-bindgen output of dist/ and instantiate it synchronously. */
export async function loadWasm() {
  const mod = await import(path.join(DIST, 'pkg/ferrite_web.js'));
  const bytes = fs.readFileSync(path.join(DIST, 'pkg/ferrite_web_bg.wasm'));
  const wasm = mod.initSync({ module: bytes });
  return { ...mod, wasm, wasmSize: bytes.length };
}

/** The 32x24 character screen as text (ROM font, normal or inverse; '?' unknown). */
export function screenText(emu) {
  const lines = [];
  for (let row = 0; row < 24; row++) {
    let s = '';
    for (let col = 0; col < 32; col++) {
      const cell = [];
      for (let i = 0; i < 8; i++) {
        const y = row * 8 + i;
        const addr = 0x4000 | ((y & 0xc0) << 5) | ((y & 7) << 8) | ((y & 0x38) << 2) | col;
        cell.push(emu.peek(addr));
      }
      let found = -1;
      for (let c = 0; c < 96 && found < 0; c++) {
        let same = true;
        let inv = true;
        for (let i = 0; i < 8; i++) {
          const g = FONT[c * 8 + i];
          if (g !== cell[i]) same = false;
          if (g !== (~cell[i] & 0xff)) inv = false;
        }
        if (same || inv) found = c;
      }
      s += found === 95 ? '©' : found >= 0 ? String.fromCharCode(32 + found) : '?';
    }
    lines.push(s.trimEnd());
  }
  return lines;
}

export function screenContains(emu, needle) {
  return screenText(emu).some((l) => l.includes(needle));
}
