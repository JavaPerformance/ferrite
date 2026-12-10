# Scrolling routines and frame timings

## The spike (T-states an update, contention included; flat Z80 first)

| Mode | Flat | 48K median | 128K median |
|---|---|---|---|
| char by LDI | 67,837 | 75,049 | 74,937 |
| char by POP/PUSH | 68,329 | 70,009 | 70,777 |
| 2 px by `RL (HL)` | 125,644 | 135,913 | 136,297 |
| 2 px from pre-shifted tile pairs | 180,056 | 182,777 | 182,493 |
| **2 px from four phase rings** | 67,834 | 75,049 (max 84,196) | 74,937 |
| vertical ring | 62,227 | 69,177 | 69,077 |
| vertical copy-up | 68,593 | 77,609 | 78,377 |
| strip 32x8, two LDI runs a line | 45,419 | 50,957 | 50,684 |
| strip 32x8 by POP/PUSH | 37,778 | 39,571 | 39,529 |
| strip 32x8, 64-byte lines | 40,055 | 45,089 | 44,657 |

Revised targets (PLAN §4.11): 2 px at 25 fps on the 128K and 16.7 fps
on the 48K kept; 50 fps for a 32x5 strip (not 32x8), 25 fps for 32x8;
the 2-pixel method is four pre-shifted rings.

## The full-window test (`scl_` on the machines)

`scrolling_window.rs` runs `window.asm`'s seven modes for 60 updates each,
times every `scl_draw`, checks every picture against the model
(`ferrite_games::scrolling::LayerDef`) and, on the 48K, every frame the beam
drew for tears. Medians (T, waits included on the 48K):

| Mode | 48K | fps | 128K | fps |
|---|---|---|---|---|
| fine (2 px) 24x16 window | 107,080 | 16.7 | 91,467 | 25 |
| char 24x16 | 114,597 | 16.7 | 102,732 | 25 |
| vertical 24x16 | 99,736 | 16.7 | 82,698 | 25 |
| strip 32x8 | 49,668 | 25 | 56,153 | 25 |
| strip 32x5 | 31,165 | 50 | 34,185 | 50 |
| band: 3 layers (Low Orbit's kind) | 21,625 | 50 | 38,143 | 50 |
| strip 32x5, 32-byte lines | 33,414 | 50 | 37,278 | 50 |

Tears 0; at most one late update a mode (its first draw composes
everything). A 48K at 4x: `scl_guard` counts 7,977 spins (1,909 at the
normal speed, 1,588 on the 128K), sets `scl_turbo`, and the pictures are
still right with no waits.

## The modules

* `scroll.asm` (`scl_`): up to SCL_MAX layers, each a band or window
  copied from a ring every update (the full-redraw model).
  * Horizontal layers step 8 px, or 2 px (`SCL_FINE`: four phase rings).
  * `SCL_WIDE` gives 64-byte ring lines: one copy run a line for a
    pattern, and 64 ring columns for a map, so a 2-px map layer can be
    32 columns wide.
  * Map layers (`SCL_MAP`) compose columns as the camera moves, and
    wrap round a map of any width.
  * `scl_retile` redraws a changed map column (*Low Orbit*'s pods wither
    this way).
  * Vertical layers (`SCL_VERT`) and 48K beam chasing (`SCL_CHASE`) are
    built and tested in `scrolling.rs` and the window test, but *Low Orbit*
    uses neither.
* `stamp.asm` (`scl_stamp`): an animated sprite drawn into the layers
  with no erase.
* `camera.asm` (`cam_`): follow with a dead zone, look-ahead, shake,
  wrapping worlds, and `cam_sprites`.
* `script.asm` (`scr_`): bullets fired in patterns (aimed, fan, ring,
  spiral) and waves scripted as data on K3's actors.
  * Since *Low Orbit* it has its own quarter sine table and an octant
    atan (in 32nds), so it no longer needs maths.asm (3.7 KB with its
    tables).
  * `scr_fire` now costs 1,200-2,500 T (it was 900-1,700).

Cost lines, from the contracts:

* `scl_layer` 900..1100 + ~315 per byte.
* `scl_stamp` 3500..4000 + 36 per byte + 64..65 per line.
* `cam_follow` 1100..3100; `cam_sprites` 480..540 + 640..800 per actor.
* `scr_fire` 1200..2500; `scr_pattern` 300..2400 + 1400..2400 per bullet.
* `scr_update` 230..300 + ~600 per bullet.
* `scl_draw` is per mode (above). `scl_retile` measures 361..8975 T
  (median 5,413) in `scrolling.rs`; it has no cost line yet.

## *Low Orbit* (`games/loworbit`)

* **The world:** 2,048 px wide and wrapping round.
* **The band** is three layers drawn by `scl_draw` first thing in an
  update:
  * hills (8 lines, ¼ speed, a pattern);
  * a city (8 lines, ½ speed, a pattern);
  * the ground (8 lines, full speed, a 256-column map).
* **The sky:** the ship and three raiders are animated sprites; bolts
  and bullets are XOR objects. A harvester down in the band is drawn
  there with `scl_stamp`. The stars are background glyphs moved four an
  update at 1/16 of the camera's speed, so a sprite's erase restores
  them.
* **The scanner** (lines 8-23) shows the whole world at 1/8. A raider
  shows on it only within 256 px of a live pod: the pods are the radar.
* **The waves:** harvesters home on the nearest live pod and drain it
  (three drains and it withers: `scl_retile`). Lancers fire aimed shots
  and spinners fire rings and spirals. The waves are an `scr_script`,
  run again each round.
* **The art** is original:
  * `gfx/orbit.zxa`, the band as a scroll map, which the map studio
    edits and exports;
  * `gfx/sprites.anim`.
* **Kit's front end** is in `cold.asm`, as in *Swarm*.

**Memory.** The game needs all of the 48K's RAM, so it draws on the
shown screen on both machines (no 128K flip). With the flip, $C000-$FFFF
would page between banks 0 and 7, and the ground's ring, written as the
camera moves, would have to sit below $C000, where there is no room. The
blocks:

| Block | Size (bytes) |
|---|---|
| front end at $65C0 | 3,646 |
| C and Kit core at $7600 | 13,717 |
| save, scroll, stamp, camera, script, export, rings, sprites at $C400 | 11,294 |
| glyphs at $F800 | 2,048 |

The recording has 2,018 bytes. The tape holds 18,033 bytes (packed).

**Measured** (`tests/loworbit.rs`, the attract pilot's game, 3,000
frames):

| | 48K | 128K |
|---|---|---|
| work an update: median | 78,421 T | 79,081 T |
| work an update: 90 % | 98,463 T | 99,057 T |
| rate | 25 fps | 25 fps |
| overruns | 0 | 0 |

Both machines wrap the camera round the world, and the pilot shoots 16
raiders. 50 fps would need the band (about 22 kT) plus everything else
inside 70 kT. The C logic alone is about 26 kT an update.

## Tests

* **`scrolling.rs`**, 11 tests: layers against the model, `scl_retile`,
  stamps, the camera against its model, bullets, patterns and scripts.
* **`scrolling_window.rs`** and **`scrolling_spike.rs`**: the full-window test
  and the spike, run on the machines.
* **`kit_contracts`**: the `scrolling_*` checks. Every routine has a
  contract, and the contracts hold statically.
* **`kit_c`, `kit_basic`**: the K6 bindings compile.
* **`unit.rs` `scrolling_routines`**: `games/kit/tests/scrolling.toml`, eight
  zx-unit tests with `max_cost`, run on *Low Orbit*.
* **`loworbit.rs`**: the soak on both machines and the goldens
  (`games/loworbit/tests/golden-*.png`).
* **`front_end_demos.rs`**, `front_end_full_loop_in_low_orbit`.
* **zx-assets `map::scroll`**: the scroll export, checks and pictures.
* **The studio's `ui::gfx::scrollmap` tests**: the layer panel, the
  parallax preview and the cost bar.

The replay comparison in `front_end_demos.rs` now also skips `isr_sp` (where
the interrupt struck) and zxc's static frames (dead C locals). Both are
clock state, like `kit_isr.ret`.
