# Ferrite for the web (and Android / iOS)

The Ferrite ZX Spectrum emulator in the browser: the same cycle-exact Rust
emulation crates as the desktop application (`crates/zx` and friends),
compiled to WebAssembly, with a small plain-JavaScript front end. It is an
installable Progressive Web App, so it is also the Android and iOS version:
it works offline, on touch screens, in portrait and landscape.

Machines: 16K, 48K, 128K, +2, +2A, +3, Pentagon 128, Timex TC2048 (Amstrad
ROMs included; distribution permitted, see `roms/README.copyright`, shown
in the app's About section).

Everything is served from the app's own origin: no CDN, no fonts or scripts
from elsewhere, no analytics, no network requests at all after loading
(the page's Content-Security-Policy enforces `connect-src 'self'`). Files you
open stay in the browser.

## Build

Needs rustup's `stable` toolchain with the wasm target, the `wasm-bindgen`
CLI of exactly the version pinned in `Cargo.toml` (0.2.126), and python3.
No npm build chain.

```sh
rustup +stable target add wasm32-unknown-unknown       # once
cargo install wasm-bindgen-cli --version 0.2.126       # once, if missing
./build.sh                                             # -> dist/
```

`build.sh` builds `ferrite-web` (a `cdylib` crate in its own Cargo workspace,
path dependency on `../../crates/zx`), runs `wasm-bindgen --target web`,
runs `wasm-opt -O3` if binaryen is installed (optional; not used for the
numbers below), copies the static files and icons and the demo game's tape
(`games/showcase/glimmerwood.tzx` -> `dist/games/`; the build stops if it is
missing), and writes the service worker with the build's file list and a
content hash (a new build replaces the offline cache; the page offers
"Reload" when an update is ready).

`dist/` is a static site (about 1.2 MB; the `.wasm` is 1.0 MB, 330 KB
gzipped, of which 160 KB are the ROMs).

## Run locally

```sh
python3 -m http.server --bind 127.0.0.1 8080 -d dist
# open http://127.0.0.1:8080/
```

Service workers, the AudioWorklet and installation need a *secure context*:
`http://127.0.0.1` / `http://localhost` count as secure, any other plain
`http://` address does not (the app then still runs, without offline
support and possibly without sound).

To try it on an Android phone without putting it on a server, use USB
debugging and port forwarding, so the phone also sees it as `localhost`:

```sh
adb reverse tcp:8080 tcp:8080     # then open http://localhost:8080 in Chrome on the phone
```

For real use it has to be served over HTTPS by a web server you control
(any static hosting works; nothing here deploys it anywhere).

## Install as an app

* **Android (Chrome, Edge, Samsung Internet)**: open the page, then the
  menu ⋮ > *Install app* (or *Add to Home screen*). It starts full screen
  with its own icon (an adaptive/maskable icon is included), works offline,
  and opens `.tap/.tzx/.z80/...` files on desktop Chrome through the
  manifest's file handlers.
* **iOS / iPadOS (Safari)**: Share > *Add to Home Screen*. It runs
  standalone (status bar overlay, safe areas respected) and offline.
* **Desktop Chrome / Edge**: the install icon in the address bar.

## Using it

* **Demo game**: Menu > *Play Glimmerwood* (on a fresh start, until it is
  played or dismissed, also a small hint over the picture). Glimmerwood is
  an original game made with Ferrite's Game Kit (48K/128K, AY music on the
  128K; `games/showcase`). Its `.tzx` is part of the build, so it comes
  from the app's own origin and plays offline; the app switches to the
  128K and opens it like any tape. The ROM-speed blocks load instantly,
  the turbo blocks (about 40 s of tape) run fast-forwarded: in Chromium the
  title is up about 4 s after the click (about 45 s of emulated time).
* **Open files** with the folder button, by drag and drop, or (installed
  desktop app) from the file manager: `.tap .tzx .pzx .csw .wav` (tape),
  `.sna .z80 .szx` (snapshots), `.rzx` (recordings, played back), `.dsk`
  (+3 disk, switches to the +3 and boots it), `.trd .scl` (TR-DOS, needs a
  Beta 128 ROM, see below), `.scr` (screens), `.rom` (custom ROM /
  Interface 2 cartridge), and `.zip` archives holding any of them. Tapes
  load instantly through the ROM where possible (fast loading is on by
  default); other loaders run fast-forwarded while the tape plays.
* **Toolbar**: open, pause, reset, turbo CPU, fast-forward, screenshot
  (PNG download), on-screen keyboard, touch joystick, full screen, menu.
* **Menu**: machine model, reset / power cycle / NMI, turbo speed, joystick
  interface (Kempston, Sinclair 1/2, Cursor, Fuller); hardware options
  (AY stereo/chip, Issue 2, late timings, ULAplus, Kempston mouse,
  TurboSound, Specdrum, Covox); tape deck with block list, play/stop/rewind/
  eject, and a download of what programs `SAVE`d to tape (`.tap`); +3
  drives (save/eject changed disks as `.dsk`); display; sound; controls;
  8 save-state slots with thumbnails (IndexedDB) plus snapshot export
  (`.szx`, `.z80`, `.sna`, `.scr`); "resume the last session" (the state is
  saved when the app is hidden or closed and restored on start).
* **TR-DOS**: no firmware is bundled (nor esxDOS or Interface 1 ROMs).
  Menu > Disks > *Add TR-DOS ROM…* takes your own 16 KB ROM file; it is kept
  in this browser's IndexedDB only. `.trd/.scl` disks then boot.

### Keyboard

As on the desktop: by default the characters you type are translated
(*symbolic* mode, any host layout): `"` is SYMBOL SHIFT+P, `A` is CAPS
SHIFT+A. Shift is CAPS SHIFT and Ctrl is SYMBOL SHIFT for key combinations;
Backspace is DELETE (CAPS+0), the cursor keys are CAPS+5/6/7/8, Esc is
BREAK, Tab is extended mode. *Positional* mode maps keys by position (Left
Shift = CAPS, Right Shift/Ctrl = SYM). Cursor keys can drive the joystick
instead, with a choice of fire key. Even an instantaneous key event is held
for two emulated frames so the ROM sees it.

Shortcuts: F1 menu, F2/F3 quick save/load (slot 1), F4 tape, F5 tape
play/stop, Shift+F6 NMI, F7 (hold) fast-forward, Shift+F7 fast-forward on/off,
F9 pause, Shift+F9 turbo CPU, F10 reset, Shift+F10 power cycle, F11 full
screen, F12 screenshot, Shift+F12 statistics overlay.

### Touch

* **On-screen keyboard** (shown by default on touch devices): an original
  flat design, each key with its legend, its BASIC keyword (K mode) and its
  SYMBOL SHIFT character. Tap CAPS or SYM and then a key (the shift stays
  down until the key is released), or hold it with a second finger; tap CAPS
  then SYM for extended mode. Keys light up whatever pressed them, and give
  a short vibration where supported.
* **Touch joystick**: a d-pad (8 directions) and FIRE, plus keys games
  often ask for (1-5, 0, SPACE, ENTER). In portrait they sit below the
  picture; in landscape the d-pad and FIRE float at the sides of the picture
  and the keyboard slides over its lower part.
* **Gamepads** (Gamepad API): stick and d-pad for directions, face buttons
  and triggers fire, Start = ENTER, Back/Select = SPACE, on the joystick
  interface chosen in the menu.

## A release's playable page

Ferrite's Release button (the studio's Project tab; `ferrite --release DIR
--release-outputs web,play`) copies this `dist/` into the release's
`web/play/` when the *Web page* and *Playable* options are on, without the
demo game, the service worker and the app manifest, and names the game in
`play/index.html`:

```html
<meta name="ferrite-release" content="{&quot;title&quot;:…,&quot;tape&quot;:&quot;../files/game.tap&quot;,&quot;model&quot;:&quot;48k&quot;,&quot;entry&quot;:32768}">
```

`web/js/release.js` reads it; the app then shows *Play <title>* over the
picture, and the click (browsers start sound only after one) power-cycles
the machine on that model and opens the tape from the release's `files/`
(same origin; the CSP's `connect-src 'self'` stays). It never resumes or
saves the app's session. The release's `index.html` frames `play/` in its
Play section. Ferrite finds the port at `FERRITE_WEB_PORT`, `web-port/` next
to its program (or `../share/ferrite/web-port`), or this tree's
`ports/web/dist`; without it the page is not playable and the release says
so.

Opened from the disk (`file://`), Chrome refuses ES modules and WebAssembly
from files: `web/js/guard.js`, a classic script that runs first, then
replaces "Loading…" with the advice to start a local web server in the
folder (`python3 -m http.server --bind 127.0.0.1 8000`). Publishing the
page anywhere is the author's decision; Ferrite never uploads it.

Tests: `node tests/release.test.mjs RELEASE/web` (Node: the page's own
WebAssembly and game config, its tape on its model to the game's entry
point, nothing from other sites; the studio's test
`release::web::tests::playable_page_reaches_its_entry_in_node` makes a
release and runs it), and `tests/release-browser.mjs` (headless Chrome,
offline inside `unshare -n`; see `docs/studio/ux/u41/scripts/run-u41.sh`).

## How it works

| File | What |
|---|---|
| `src/lib.rs` | `Emu`: the wasm-bindgen wrapper around `zx::Machine` (frames, framebuffer and sound pointers into the wasm memory, keys, joystick, files, states, tape, disks, options). |
| `web/js/runner.js` | The frame loop: `requestAnimationFrame` with an accumulator on the machine's own clock (69888 T @ 3.5 MHz = 50.08 Hz on the 48K, 70908 T @ 3.5469 MHz = 50.02 Hz on the 128K), independent of the display rate; locks to the display (one frame per refresh, no judder) when it runs within 0.6 % of the machine's rate; fast-forward runs as many frames as fit in ~65 % of a display frame and draws only the last; adaptive turbo CPU. Paused while the page is hidden. |
| `web/js/video.js` | WebGL2 with the desktop's filters (`crates/ferrite/shaders`) ported to GLSL ES 3.00: sharp, smooth (sharp bilinear), CRT (beam profile, phosphor masks, glow, curvature, vignette) and PAL TV (composite chroma bleed, delay line, RF noise). The framebuffer is uploaded straight from the wasm memory. Border full/32/16/none, PAL or square pixels, fit or integer scaling. Canvas 2D fallback (nearest). |
| `web/js/audio.js`, `audio-worklet.js` | AudioWorklet fed one chunk per frame. Dynamic rate control as in the desktop's `pacing.rs`: the emulator's sample rate is nudged by at most ±0.5 % to keep the queue at the target (60 ms default, 40-200 selectable); the worklet refills with silence after an underrun and skips back to the target above 1.5x it. Starts on the first tap/key (autoplay rules). |
| `web/js/keys.js`, `input.js`, `touch.js` | PC keyboard mapping (a port of `crates/ferrite/src/input/keyboard.rs`), an input hub that merges all sources and holds taps for 3 frames, gamepads, on-screen keyboard and joystick. |
| `web/js/app.js`, `ui.js`, `storage.js` | Start-up, actions, menu, settings (localStorage), states and firmware (IndexedDB). |
| `web/js/release.js`, `guard.js` | A release's playable page (above): its game from `<meta name="ferrite-release">`; the file:// advice. |
| `web/js/demo.js` | The built-in demo game: URL of the bundled tape (`games/glimmerwood.tzx`, relative: same origin), model, description. |
| `web/sw.js`, `web/manifest.webmanifest` | Offline cache (cache-first, same origin only) and the PWA manifest (icons from `tools/package/assets`, maskable/Apple icons made by `tools/make-icons.py`). |

## Tests

```sh
./build.sh && node tests/wasm.test.mjs
```

Runs the built `dist/` module in Node (v26): boots 48K, 128K, +3, Pentagon
and TC2048; types and runs a BASIC program through the key API using the
app's own keyboard mapping; loads `crates/zx/tests/data/hello.tap` through
the ROM traps and from the real tape signal, `bench.tap` at 1x and turbo x8,
and a `.tzx`; the demo game exactly as the app gets it (`dist/games/`, on
the 128K) to its title screen, with most of the frames flagged as tape
loading (fast-forwarded in the app) and the title at real speed with
sound, and the service worker's precache list and version hash covering
it; loads `.szx/.z80/.sna/.scr/.zip/.rzx` made by the emulator;
save/load state round trips (also into a machine of another model); unit
tests for the keyboard mapping, input hub, letterbox maths and the frame
pacer (simulated 30/60/75/144 Hz displays with jitter run within one frame
of 50.08 frames/s over 30 s; a 50 Hz display locks with exactly one frame
per refresh). Every machine operation
is recorded and replayed natively on `zx::Machine` (`examples/replay.rs`):
all 16 checkpoints have **bit-identical framebuffers, and the sound samples
are identical too** (0 of 68 million samples differ). The test refuses to
compare if the emulation sources changed after `dist/` was built.

`tests/ui.mjs` drives the app in Playwright's headless Chromium (not a
dependency; install it anywhere and point `PLAYWRIGHT_DIR` at it) against a
local server (`CHROMIUM=/path/to/chrome` uses an installed Chrome or
Chromium instead of Playwright's download): WebGL2 filters, PC and touch
typing, file loading, the demo game (first-run hint, menu entry, loaded to
its title on desktop and phone, and offline), save states, the sound start and its queue, d-pad, offline reload through the
service worker, no external requests, and screenshots at desktop and phone
sizes.

## Performance

Measured on the build machine (x86-64, under load; `node tests/wasm.test.mjs`,
`cargo run --release --example bench` for native):

| Case | wasm (Node 26 / Chromium 156) | native |
|---|---|---|
| 48K, BASIC idle | 12 900 frames/s (258x real time) | 19 500 frames/s |
| 48K, BASIC busy (`bench.tap`) | 9 200 frames/s (184x) | 12 500 frames/s |
| same, picture skipped (fast-forward) | 10 400 frames/s (208x) | 13 600 frames/s |
| 48K, turbo x64 | 200 frames/s (= CPU at ~900 MHz) | 335 frames/s |
| 128K, program running | 9 700 frames/s (195x) | 13 700 frames/s |

So a frame costs about 0.1 ms on a desktop and the wasm build runs at 65-75 %
of native speed; phones are typically 3-6x slower, which still leaves the
emulation a few percent of each frame. In the page, fast-forward reached
~9 000 frames/s; at real speed the statistics overlay showed the audio
queue settling at 56-63 ms (target 60) with no underruns.

## Browser support

Chrome/Edge 97+, Firefox 102+, Safari / iOS 16.4+ (WebAssembly with
`wasm-unsafe-eval` CSP, ES modules, AudioWorklet, WebGL2; Canvas 2D is used
if WebGL2 is unavailable). Tested here only in headless Chromium and Node;
no real phone or Safari was available.

## Limitations

* Not in the web version: the game library (ZXInfo; network), debugger,
  rewind, assembler/studio tools, RZX *recording* UI (the core supports it;
  playback of `.rzx` files works), DivMMC/esxDOS, Interface 1, ZX Printer,
  light guns, netplay, and the LLVM recompiler / BASIC compiler (LLVM does
  not run in the browser; turbo uses the interpreter).
* "Resume last session" restores the machine state, not the tape or disk
  that was inserted: reopen it for multi-load games.
* Without AudioWorklet (very old browsers) the emulator runs silently.
* Browsers keep some shortcuts: with Ctrl as SYMBOL SHIFT, Ctrl+W/T/N close
  or open tabs and cannot be intercepted; use the character itself
  (symbolic mode) or Right Shift in positional mode.
* As on a real Spectrum, pressing the same key again within a few frames is
  ignored by the ROM (fast double letters).
* On a 60 Hz display, 50 Hz scrolling shows the usual 50-on-60 judder;
  only ~50 Hz displays get the locked, judder-free mode.
* iOS: the ring/silent switch mutes web audio; no vibration; full screen is
  only available as an installed app on iPhone. Browsers may evict
  IndexedDB data of sites that are not installed and not used for weeks
  (the app asks for persistent storage).
* No `wasm-opt` was available on the build machine; it is applied
  automatically when installed.
