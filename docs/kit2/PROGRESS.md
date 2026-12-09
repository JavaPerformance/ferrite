# Kit 2: progress

## K1 (2026-12-06)

Done: the five K1 modules, `REPT` in z80-asm, *Gauges*, and their tests.
The `[kit] modules` driver and layout step are M4's; the modules already
carry the `;@ module` / `config` / `reserve` / `struct` lines it reads.

### Files

| File | What |
|---|---|
| games/kit/maths.asm, pixel.asm, frame.asm, sched.asm, bank.asm | the modules (README sections: *Maths*, *Pixels*, *Frame pace*, *Task scheduler*, *Banks*) |
| games/kit/tests/kit2.toml | zx-unit: 62 tests, every routine, with `max_cost` (run on Gauges) |
| games/gauges/ | the demo; tests/golden-48k.png, golden-128k.png |
| crates/z80-asm | `REPT` / `DUP` ... `ENDR` / `EDUP` / `ENDM`, optional counter (README) |
| crates/ferrite-games/src/kit2.rs | test support: assemble with the Kit, a flat Z80, test programs, machines started without a tape |
| crates/ferrite-games/tests/ | maths.rs, pixel.rs, frame.rs, sched.rs, bank.rs, gauges.rs; kit2 cases in kit_contracts.rs and unit.rs |

### Measured

* Maths, exact against Rust models (every one- and two-byte input; 100k
  random for words): see the README table. Approximations: `mx_sin16`
  worst 1.9/16384, `mx_atan2` 0.65/256 of a turn, `mx_atan2_16` 0.87,
  `mx_atan_oct` 0.65, `mx_dist` -9 % to +7 %.
* Pixels: byte-for-byte equal to Rust models (all points, 20k random
  lines and lines to every border pixel, spans, circles and discs of
  every radius, clipped lines).
* `fr_detect` on the 16K, 48K, 128K, +2, +2A, +3, Pentagon and TC2048:
  right on all. Margins: frame spins 128K 1,454 / Pentagon 1,486
  (threshold 1,470); bank 4 on the +2A/+3 51 spins slower (threshold 25).
* `fr_page` entered 1-240 T before the frame interrupt, with `fr_isr`
  flipping in that interrupt, on the 48K, 128K, +2, +2A, +3 and
  Pentagon: no interrupt lost, the port always `bank_port | bank_scr`,
  every flip kept, the old bank returned.
* `fr_update`: 50 fps idle leaves 1,895 spins (~66,000 T) on the 48K; 1.5
  frames of work gives elapsed 1, 2, 1, 2 ... with each late update in
  `overruns`; 6 frames of work is capped at 4.
* Scheduler: due selection and staggering over 200 frames, catch-up
  against a model over 500 random updates, overruns named, second-screen
  runs, `fr_dirty`, a full table. `fr_tasks` costs about 100 T a task
  not due.
* `bk_dzx0`: zx-pack's bytes; exact T-states against zx-pack's model;
  22-25 T a byte on text, a screen, random data and runs. `bk_unzx0`,
  `bk_copy` and nested `bk_call` right on the 48K, 128K, +3, Pentagon.

### Gauges

Four dials (speed, altitude with two needles, vertical speed, heading
with an aircraft symbol), an artificial horizon (65 dithered rows, each
redrawn only where its split moved, kept per screen), a clock. Tasks:
horizon every frame; dials period 4, phases 0-3, skipped when unchanged;
clock period 25.

| | 48K | 128K |
|---|---:|---:|
| updates in 500 frames | 500 | 500 |
| main loop, average | 28,357 T | 37,495 T |
| main loop, worst | 44,898 T (64 %) | 60,828 T (86 %) |
| horizon | 15,696-29,744 (17,064 avg) | 15,705-29,774 |
| dial_speed / dial_vs | up to 6,577 / 6,464 | up to 6,649 / 6,460 |
| dial_alt | 10,715-11,338 | 10,851-11,443 |
| dial_head | up to 18,145 | up to 18,212 |
| clock | up to 5,403 | up to 5,447 |
| a task with nothing to do | 119 | 147 |
| task overruns | 0 | 0 |

### Not done in K1 (moved)

* `mx_recip`, `mx_sqrt32`, `gx_clear_view`, `gx_copy_view`, `gx_flood`, a
  fast (Cohen-Sutherland) clipper: K2, with the wireframes.
* `bk_load` and banked resources: K4 (zx-pack bank blocks).
* An idle-time chunk queue for the scheduler: later.
* Cost targets missed (PLAN.md, *K1 decisions* 2).

### Found on the way

* Kit 1's `kit_detect` takes a 16K for a 128K (`machine` = 1): both
  "banks" read $FF at $C000. Harmless (its OUTs go nowhere) and Kit 1 is
  not edited here; `fr_detect` tests RAM at $FFFF first.

## K2 (done, 2026-12-06)

Wireframe 3D: `wire.asm`, the reference renderer, `make_model`, the
studio's model preview and *Vector*. The targets missed are measured
and listed in "K2 results" below. Checks:

* `cargo test --release -p ferrite-games` (wire.rs, vector.rs,
  kit_contracts.rs, pixel.rs and the rest), `-p zx-gfx`, `-p z80-asm`,
  `-p zx-unit`; crates/ferrite (its own workspace) `cargo test`.
* `cargo test --release -p ferrite-games --test vector -- --nocapture`
  prints the frame rates and the options table (reports in the shots
  directory: vector-report.txt, vector-options.txt);
  `--test wire -- --nocapture draw_profile` the costs by phase.
* `FERRITE_UPDATE_SNAPSHOTS=1` rewrites games/vector/tests/*.png and
  games/vector/gen/models.asm.

### Done

* maths.asm: `mx_mul8s` 149 T (was 160), `mx_mul8u` 183 T (was 194):
  the table index with ADC instead of a branch. `mx_sqrt32` (1,894-2,132
  T, exact: 100k random + squares and neighbours), `mx_recip` (127-294
  T; 1/z as a 16-bit mantissa and a shift, within 2^-9; every z against
  the model; `MX_RECIP` config, 512-byte table assembled). tests/maths.rs
  `square_root`, `reciprocal`; kit2.toml cases.
* pixel.asm: `gx_line_clip` rewritten: Cohen-Sutherland, exact rounded
  intersections from the original ends, any i16 coordinates (was
  -16384..16383 and halving). `gx_clear_view` (PUSH, `sp guarded
  GX_GUARD`), `gx_copy_view` (LDI), `gx_flood` (scanline, 64 seeds in
  GX_TAB's spare bytes). Models: zx_gfx::raster (new). tests/pixel.rs
  `clipped_lines` (30k, i16 range), `view_clear_and_copy`, `flood`.
* zxc-contract (cleared by the coordinator): `;@ sp guarded N` (DESIGN.md
  §4); tests/clear_isr.rs proves gx_clear_view against the frame
  interrupt on the 48K and 128K (ISR exactly GX_GUARD deep: all right;
  32 bytes deeper: caught).
* kit_c.rs: two programs (Kit 1's modules; core + Kit 2's), as all of the
  Kit no longer fits below the fast blocks.
* zx_gfx::model (new): the object format, the text model format (a TOML
  subset, `hull = true` for convex hulls), OBJ import, `make_model`
  (normals, plane distances, edge/face lists, limits 32/24/64, radius,
  convexity and flatness warnings, asm and binary output). Unit tests.
* zx_gfx::wire (new): the reference renderer, bit-exact with wire.asm
  (16-bit wrapping sums where the Z80 has them), plus matrix, turn,
  orthonormalise, project and stars models.
* games/kit/wire.asm (new, module `w3_`): w3_init, w3_begin/w3_end
  (W3_ERASE 0 CLEAR, 1 REDRAW, 2 XOR, 3 SHADOW), w3_camera, w3_draw,
  w3_line, w3_project, w3_matrix, w3_turn, w3_orthonormalise,
  w3_stars_init, w3_stars. Asserts on W3_ERASE/W3_LINES/W3_STARS;
  nothing writes through a zero-size reserve (coordinator's request).
  tests/wire.rs: 1,200 random scenes (3,053 instances) equal the
  reference byte for byte with the same w3_stat and w3_t; matrix, turn,
  orthonormalise, project, stars equal; erase modes; guarded reserves.
  kit_contracts.rs: `wire_*` checks on flat builds per erase mode.

### Vector: measured before tuning

`cargo test -p ferrite-games --test vector -- --nocapture frame_rates`
(1,500 frames of the autopilot's flight, three ships, 20 stars):

| Build | fps | update average | update worst | budget |
|---|---|---|---|---|
| 48K SHADOW, RATE 3, first run | 7.7 | 428,862 T | 533,141 T | 209,664 T |
| 48K SHADOW, RATE 3, demo fixed (below) | 12.3 | 275,819 T | 403,487 T | 209,664 T |
| 128K CLEAR, RATE 2, demo fixed | 16.8 | 208,735 T | 394,450 T | 141,816 T |

The first run's demo moved everything once per elapsed frame (up to 4
w3_turn x 7 a update); fixed: one move per update, rates times the
elapsed frames, and w3_orthonormalise only with a frame to spare (or
every 16 updates). With that, w3_turn's products became mx_mul8s on the
rounded high bytes (4,930 -> 2,752 T worst), and gx_line_clip got a
fast path when all four coordinates are within the view (470 -> 300 T).

Where a ship in view goes (tests/wire.rs `draw_profile`, Vector's
models 900-5,000 units ahead: 8.1 vertices, 11 faces, 12 edges, 207
pixels; 94,575 T a ship): vertices 33.8 kT (4.2 kT each: kernel 1.4,
projection 1.0, the rest bookkeeping), edges and lines 31.4 kT (gx_line
about 20 kT), setup 19.3 kT, faces 10.0 kT (0.9 kT each).

### Done since (tuning, Vector, tools)

* games/vector: `main.asm` (flight, autopilot, scanner, speed bar),
  `config.asm` (W3_ERASE, RATE, NSHIPS), models/kestrel, quill, tortoise
  (flown) and lantern (spare), all our own shapes and names.
  `ferrite_games::vector`: make_model at build time into
  `gen/models.asm`; `Config`, `SHADOW` (48K: erase 3, RATE 4, 2 ships),
  `CLEAR_128` (erase 0, RATE 3, 3 ships), `project_with`.
* tests/vector.rs: `frame_rates` (the defaults, fps floors 11.5 and
  13.5), `options_report` (every erase/rate/ship choice, a report),
  `golden_flight`, `clipping_scene` and `culling_scene` (golden PNGs in
  games/vector/tests, and the view equal to zx_gfx::wire byte for
  byte, both 128K screens equal), `profile_report`.
* tests/wire.rs `draw_profile`: T-states by phase and label for
  Vector's ships in view.
* `make_model` CLI (crates/zx-gfx/src/bin/make_model.rs).
* Studio: crates/ferrite/src/ui/model_preview.rs (a window: the model
  turning, drawn by zx_gfx::wire; sizes, the view's counts, warnings,
  cost; reloads on change); opened from the Files tree (`.obj` click,
  "Preview 3D model" on a model's `.toml`): Action::ModelPreview in
  ui/mod.rs and app.rs.
* Tuning (each checked against the reference): Vector moves once per
  update (rates x elapsed frames), w3_orthonormalise in spare time
  (forced every 48 updates), respawned ships copy the camera's axes
  (no w3_matrix); w3_turn on mx_mul8s (4,930 -> 2,752 T);
  gx_line_clip's fast path (all coordinates within the view: 300 T);
  w3_draw sends edges with both ends in the view straight to gx_line
  (no log, no clipper: about 450 T an edge less); w3_stars tests the
  view with patched bounds (no 16-bit screen sums): 53,629 -> 48,287 T
  worst for 24 stars; Vector flies 16 stars; its speed bar is redrawn
  only when it changes (per screen).

### K2 results against the targets (§4.5)

| | Target | Measured |
|---|---:|---:|
| a vertex | ~1.1 kT | 4.2 kT (kernel 1.4, projection 1.0, the rest bookkeeping) |
| a face | ~0.3 kT | 0.9 kT |
| an edge | ~0.4 kT + 40 T/px | ~1.1 kT + ~95 T/px |
| a 12-vertex, 18-edge ship | 35-45 kT | ~95 kT (Vector's ships in view: 8.1 vertices, 11 faces, 12 edges, 207 px) |
| w3_matrix | ~2 kT | 16.3 kT |
| w3_stars | ~300 T a star | ~1 kT |
| clear | 5.5 T/byte | 5.9 T/byte |
| copy | 16 T/byte | 16.3 T/byte |
| clip | +~400 T | 300 T when inside; 1.1-2 kT a cut |
| 128K: 3 ships, stars, clear | 25 fps | 14.5 fps at RATE 3 (17-18 fps at RATE 2 with overruns) |
| 48K SHADOW 256x128: 1-2 ships | 12.5-16.7 fps | 1 ship 12.5 fps (RATE 4, no overrun) or 16.1 (RATE 3, overruns); 2 ships 12.2 fps (RATE 4) |

K1's missed targets: `mx_mul8s` 149 T (was 160; target ~80) and the
`gx_line` inner loop (74-110 T a pixel; target ~40) were not closed: an
unrolled line (16 x-major blocks for the masks, 8 row phases for y-major)
measures out at about 50 T a pixel on paper for 500 more bytes; on a
ship in view that is about 4 kT of 95, so it waits for K2.5's
priorities.

Vector's choices (`options_report`, 1,500 frames of the autopilot's
flight each; overruns = updates that came late):

| Build | Ships | RATE | fps | overruns | average T | worst T | budget T |
|---|---|---|---|---|---|---|---|
| 48K SHADOW | 1 | 3 | 16.1 | 51 | 179,255 | 257,968 | 209,664 |
| 48K SHADOW | 2 | 3 | 14.5 | 127 | 234,705 | 348,309 | 209,664 |
| 48K SHADOW | 3 | 3 | 12.6 | 157 | 275,192 | 433,369 | 209,664 |
| 48K SHADOW | 1 | 4 | 12.5 | 0 | 198,427 | 255,755 | 279,552 |
| **48K SHADOW (default)** | 2 | 4 | 12.2 | 40 | 241,547 | 352,355 | 279,552 |
| 48K SHADOW | 3 | 4 | 11.2 | 87 | 285,773 | 468,001 | 279,552 |
| 128K CLEAR | 1 | 2 | 22.4 | 156 | 135,094 | 218,813 | 141,816 |
| 128K CLEAR | 2 | 2 | 20.6 | 185 | 175,709 | 334,833 | 141,816 |
| 128K CLEAR | 3 | 2 | 18.0 | 227 | 196,829 | 393,301 | 141,816 |
| 128K CLEAR | 1 | 3 | 16.7 | 2 | 132,257 | 180,921 | 212,724 |
| 128K CLEAR | 2 | 3 | 15.6 | 87 | 167,341 | 352,116 | 212,724 |
| **128K CLEAR (default)** | 3 | 3 | 14.5 | 122 | 192,916 | 360,402 | 212,724 |

Each row is its own flight (the ships' paths differ), so the averages
are not strictly comparable across ship counts. The fixed part of an
update on the 48K is about 130 kT (copy 65, clear 22.5, 16 stars 16,
flying 12, the scanner and speed bar 7, the rest 5); each ship adds 40
kT (far) to 100 kT (near, many lines).

Options for the 128K's 25 fps: one ship at RATE 2 (22.4 fps, overruns);
two ships at RATE 3; a smaller view (256 x 96: 3 KB to clear); simpler
ships (fewer faces and vertices); or K2.5's per-object update rates.

### For K2.5 (per-object update rates)

* Instance: +26 flags bits 1-7 are reserved for the Kit (documented in
  wire.asm and the README): room for a period/phase byte's worth, or
  the period/phase can take one of the five user bytes (+27..+31; Vector
  uses +27..+29). Nothing in K2 depends on them.
* The REDRAW log is one list per screen (W3_LOG, two logs), not per
  instance: K2.5's cached edge lists per instance per buffer need their
  own blocks (each instance's lines are logged in draw order, so a
  per-instance start index per log would be the cheap first step).
* `w3_t` after each w3_draw is the instance's camera-space position (the
  scanner uses it): K2.5's apparent-motion estimate can start there.

### Next

* Nothing open in K2's scope beyond the measured misses above (see
  "K2 results"); the unrolled gx_line and the 8-bit-precision pipeline
  are the candidates if K2.5 or the user want more speed.

## K2.5: 3D speed

### Part 1: raw engine tuning (measured on its own)

Measured with `tests/wire.rs` `draw_profile` (200 scenes of Vector's
four ships in view, 900-5000 units away: per ship 8.1 vertices, 11
faces, 12 edges, 206 pixels), `detail_profile` (the same scenes with
Heron, an original 28-vertex, 13-face, 38-edge model in
`games/vector/models/heron.toml`, about the detail of the larger 8-bit
space-game ships), `stars_equal_the_reference`, `matrix_turn_*`, and
`tests/vector.rs` `frame_rates` / `profile_report` (Ferrite's profiler,
contention included). Every change is exact against `zx_gfx::wire`
(1,200 scenes byte for byte, stars, matrix, turn).

| Change | Before (K2) | After |
|---|---:|---:|
| 1. w3_draw bookkeeping and setup: vertex cache as arrays (SoA, page-indexed), the kernel's third operand in IYL instead of six patched immediates, inline r7, shifts by patched calls into suffix chains, one unsigned projection with a 7-step division when \|c\| < z, edges by index | per ship 94,575 T (setup 19,335; vertices 33,791 = 4.2 kT each; edges 30,785; faces 10,016) | 88,277 T (setup 17,972; vertices 29,491 = 3.6 kT each; edges 30,362; faces 9,837): -6.7 % |
| Heron (28 vertices, 38 edges) | 147,141 T a ship (16.8 vertices computed, 21 edges drawn, 268 px) | 135,772 T: -7.7 % |
| 2. w3_matrix: byte sines (mx_sin) and 14 quarter-square products, fx14 directly (1 = 127 x 127: within about 1 %; the Rust model changed in step) | up to 16,300 T | up to 4,789 T |
| 3. w3_turn: products inline (quarter squares, e + 128 patched in), pointers in registers | up to 2,752 T | up to 2,122 T |
| 3. mx_mul8s | 149 T | 149 T (unchanged: the quarter-square lookup is already the bulk; ~80 T would need an 8-bit result) |
| 4. projection | 2 restoring divisions of 8 or 16 steps | 7 steps when \|c\| < z (most vertices); a reciprocal + multiply is not cheaper here: x and y each still need a 16 x 16 product (about 400 T) against about 370 T for the exact 7-step division |
| 8. w3_stars (same model): HL-walked records, shifts and speed/roll multiples as patched entries into unrolled chains | 1,573 T a star (test: full view, speed 0-4, roll and pitch +-3) | 1,431 T a star (-9 %); Vector 128K 7,575 -> 6,935 T a frame |
| 7. contention: MX_QSQ moved into bank 2 ($AE00) on the 128K | 2,058 T a frame contended (2.9 % of busy) | 2,004 T (-54 T a frame, 0.1 %): not adopted; the rest is screen writes and bank-5 variables, which a double buffer cannot avoid |

Vector (1,500 frames of the autopilot's flight):

| Build | K2 | K2.5 Part 1 |
|---|---|---|
| 48K SHADOW, 2 ships, RATE 4 | 12.2 fps, 40 overruns, avg 241,547 T, worst 352,355 T | 12.3 fps, 26 overruns, avg 232,659 T, worst 332,287 T |
| 128K CLEAR, 3 ships, RATE 3 | 14.5 fps, 122 overruns, avg 192,916 T, worst 360,402 T | 14.9 fps, 110 overruns, avg 186,484 T, worst 330,014 T |

Where an update's time goes now (128K, `vector-profile.txt`, per
update): w3_draw about 72 kT for three ships, gx_clear_view 28 kT,
stars 24 kT, w3_turn 11 kT, lines (gx_line + clipping) 18 kT, the
frame wait 36 kT. 48K: gx_copy_view 76 kT (a third of the update),
w3_draw 42 kT, stars 25 kT, clear 25 kT.

Evaluated, not done:

* 5. gx_line unrolled per octant / run-length: lines are 10 % of
  Vector's update (18 kT on the 128K); the estimated 30-40 % saving is
  4-7 kT an update for about 500 bytes, which kit_c's code space and
  the Gauges build would have to carry. Deferred; Part 2's cached
  redraws keep the line cost and drop the rest.
* 6. 8-bit-precision vertices (s0.7 axes x i8 vertices, high bytes
  only): saves about 1/3 of the kernel (about 400 T a vertex, 11 %) at
  +-3 model units of error (+-12 world units at shift 2: about 1.5 px at
  z = 1,000, visible as jitter on near ships). Only useful as a far LOD.
* Zero-skipping in the kernel: 14 % of Vector's coordinates are 0
  (Heron 10 %): about 140 T a vertex net. Not done.
* w3_orthonormalise by a Newton step (no square root or division):
  37 kT -> about 22 kT, but it runs in spare frames (mend), so no fps.

Model format: `marks = [[a, b], ...]` (zx_gfx::model): lines lying on a
face, drawn when that face is seen (Heron's engines and hatches).

### Part 2: per-object update rates (measured against Part 1)

What the Kit does now (wire.asm, exact model `zx_gfx::wire`):

* Instance flags: bits 1-2 the update period's log (0: every update;
  1-3: every 2nd, 4th, 8th), bits 3-5 the cache slot (`W3_SLOT` = 8;
  the slot is also the phase: slots stagger), bits 6-7 still reserved.
* `W3_CACHES` slots (config, default 0: none of this is assembled) of
  16 + 8 x `W3_CLINES` bytes in the `W3_CACHE` reserve: owner (instance
  and object addresses), lines ($FF: none), the update recorded, the
  centre on the screen, the radius on the screen. A full draw records
  the lines it gives w3_line (i16 ends, before clipping) — its own
  block per instance, so the REDRAW log stays one list per screen.
* Between full draws w3_draw redraws the slot's lines shifted by the
  centre's move on the screen (tcalc and the centre's projection only,
  then w3_line: clipped and logged like any line), when the slot is the
  instance's and object's, within the period, not due, and the radius
  on the screen is within `w3_lag` pixels of the recorded one (scale
  error); otherwise it draws in full and records. `w3_cached` says
  which; `w3_stat`'s edges are then the lines redrawn.
* `w3_period(IX, A=turn)`: the period from the apparent turn (256ths of
  a radian an update): the longest of 1, 2, 4, 8 updates for which turn
  x the slot's radius on the screen stays within `w3_lag` (default 2).
  Translation is the shift's; scale is checked; rotation (the object's
  own, and the camera's roll, which turns every outline) is what the
  period bounds.
* `w3_frame` counts updates (w3_begin); `w3_lag` is the game's to adapt:
  Vector raises it to 4 when an update was late (fr_spare 0) and lowers
  it back to 2 with half a frame to spare.
* Planets (`W3_PLANETS`, object flag 2): a circle of the object's
  radius, 16 lines through w3_line (any size, clipped, logged, cached);
  far away (z / 64 > radius) one dot like any object.
* Distance LOD: the object pointer (+0) may change per update (the slot
  owner check then draws in full); Vector does not use it.

`tests/wire.rs` `cached_flights_equal_the_reference`: 60 flights of a
turning, moving camera past turning instances with slots and
w3_period's periods, the screens equal to the reference every update
(1,464 full draws, 3,144 shifted redraws, 480 planets). A redraw cost
47.5 kT against 154 kT for a full draw of the same objects there (big,
near objects: the pixels are in both); w3_period 723 T.

Vector (`RATES` on by default, the variable `rates` switches them; the
mothership and planet with `EXTRAS`, `vector::EXTRAS_128`;
`tests/vector.rs` `frame_rates`, `rates_report`, 1,500 frames):

| Build | Autopilot | Rates off | Rates on |
|---|---|---|---|
| 48K SHADOW, 2 ships, RATE 4 | rolling | 12.3 fps, avg 236,407 T, worst 334,703 T | 12.4 fps, avg 237,514 T, worst 346,720 T |
| 48K SHADOW, 2 ships | calm (no roll) | 12.3 fps | 12.4 fps |
| 128K CLEAR, 3 ships, RATE 3 | rolling | 14.8 fps, avg 187,290 T, worst 334,207 T | 15.4 fps, avg 179,514 T, worst 361,206 T |
| 128K CLEAR, 3 ships | calm | 14.4 fps | 15.4 fps |
| 128K CLEAR, 3 ships + mothership (Heron at shift 4) + planet | rolling | 11.2 fps, avg 268,532 T | 12.1 fps, avg 266,742 T |
| 128K + mothership + planet | calm | 10.6 fps | 11.9 fps |

Why the gain is small in Vector: its ships turn fast (yaw and roll
rates of 9-14 / 1024 radian a frame) and the autopilot rolls the camera
all the time, so at 2-4 pixels of allowed lag only small (far) ships
get periods of 2 or more; the mothership turns slowly but is big on the
screen. The redraw saves the transform, not the pixels: for near
objects the lines are most of the cost. A game with slower, more
distant objects gains much more (the flights above: about 3 in 4
draws redrawn).

### K2.5 outcome against the targets

* 128K, 3 ships, stars, CLEAR: 25 fps not reached. Best: 15.4 fps (rates
  on; K2 14.5). An update averages 180 kT against 142 kT for 25 fps
  (RATE 2), and close passes reach 330-360 kT.
* 48K, 2 ships: 12.4 fps (17 overruns in 1,500 frames; RATE 4's ceiling
  is 12.5). Not every update fits: the worst are 335-347 kT of 280 kT.
* Elite-level detail: Heron (28 vertices, 38 edges) 147,141 T a ship
  at K2, 135,772 T after Part 1 (16.8 vertices computed, 21 edges, 268
  px a ship in view): 1.9 frames of a 48K (69,888 T) for one such ship
  alone; with a clear or copy, stars and two or three of them an update
  takes 6-8 frames: 6-8 fps, the Spectrum Elite's order.

Options for the 128K's 25 fps (not done, for the user to choose):

1. A smaller view (256 x 96: clear 3 KB instead of 4 KB, fewer pixels):
   about -7 kT clear and fewer/shorter lines.
2. Clear only the rows drawn (a dirty band per screen) with stars erased
   one by one: the clear is 28 kT an update.
3. Slower ship turn rates or fewer ships at once (each near ship is
   30-90 kT).
4. Unrolled gx_line (4-7 kT an update in Vector, about 500 bytes).
5. Cached redraws rotated as well as shifted (the camera's roll applied
   to the cached points): then the camera's roll would not shorten the
   periods; 4 products a point.
6. 8-bit vertices for far ships (a far LOD): about 11 % of their cost.
7. Fewer stars, or stars updated every other update (24 kT for 16).

### Changed interfaces (K2.5)

* `w3_matrix` now returns byte-product axes (1 = 16,129); `zx_gfx::wire::matrix`
  changed in step (Vector's goldens re-recorded: a few pixels).
* `w3_camera` clobbers C too; `w3_turn` uses 10 bytes of stack and no
  longer calls mx_mul8s; `w3_project` keeps IY.
* New: `w3_period`, `w3_frame`, `w3_lag`, `w3_cached`, `W3_SLOT`; config
  `W3_CACHES` (0), `W3_CLINES` (40), `W3_PLANETS` (0); reserve
  `W3_CACHE`. With the defaults none of the caching or planet code is
  assembled (w3_period is a RET); kit_c and kit_basic still build all
  of Kit 2 and pass.
* `zx_gfx`: `Wire::with_caches`, `next_update`, `period`, `draw_at`,
  `Drawn::cached`, `model::PLANET`, `wire::sin8`, models' `marks`.
* `kit_contracts`: patch sites assembled out (IF) are skipped; the
  wire builds with stars also enable caches and planets.

### What remains (K2.5)

* Not reached: the 128K's 25 fps (best 15.4), stars at about 300 T
  (1,430: needs a cheaper star model), mx_mul8s at about 80 T, w3_matrix
  at about 2,000 T (4,789).
* Not done: unrolled gx_line, 8-bit far LOD, rotating cached lines by the
  camera's roll, a distance-LOD helper (the object pointer can be
  switched by the game), dirty-band clearing. See the options above.

## K3 (done, 2026-12-07)

The status, numbers, tests and what remains are in [K3.md](K3.md). In
short: Sprites 2, collision and actors; *Swarm* at 50 fps on the 48K and
the 128K (0 of 6,000 frames over; worst loop 58.0 / 60.5 kT); the
animation editor on `zx_gfx::anim`; Kit 1 byte-identical; 39 zx-unit
tests with `max_cost` (games/kit/tests/kit3.toml). `;@ inline` on
`spr_move`, `spr_move_xor` and `spr_hide_xor` saves Swarm 58 T an update
on the 48K. A SPR_EXT build does not cure Glimmerwood's rare overrun.

## K4 (done, 2026-12-07)

The status, numbers, tests and what remains are in [K4.md](K4.md). In
short: maps and rooms (`map.asm`), resources by number (`bankres.asm`,
`bk_load`), platform physics (`plat.asm`, the same as
`zx_assets::map::phys` frame for frame), zx-pack bank blocks, and the
map studio (U5.4). *Rooms* has 24 rooms on the 128K (12 in bank 1) and
12 on the 48K, with no frame over in either soak. A 48K room change takes
at most 4 frames; on the 128K each one is shown at one flip. Kit 1, Gauges,
Swarm and Glimmerwood's tapes are unchanged.

## K8 (done, 2026-12-07)

Isometric rooms (`games/kit/iso.asm`, `iso_`), *Cogwhistle* (the
"Iso room" game, games/cogwhistle, C) and the graphics studio's
isometric editor (U5.5). Built under a 3-hour time box; leftovers below.

### The spike: frame rate and go/no-go

One room (8 x 8 cells, two walls with doorways, 7 blocks), movers
bouncing with `iso_move` and drawn by `iso_frame`, 400 updates on each
machine, every update's screen compared with the Rust reference
(`zx_assets::iso::Scene::render`): 0 wrong lines on both. T-states an
update (tests/iso.rs, `iso_spike_frame_rate`):

| Movers | 48K mean | 90% | worst | rate at the worst (48K / 128K) |
|---|---:|---:|---:|---|
| 6 of 24 x 24 px (12 x 12 x 12) | 250,207 | 292,868 | 351,058 | 8.3 / 10.0 fps (10.0 at 90%) |
| 4 of 24 x 24 px | 162,972 | 200,169 | 248,859 | 12.5 / 12.5 fps |
| 3 of 24 x 24 px | 118,601 | 151,200 | 179,149 | 16.7 / 16.7 fps |
| 6 of 16 x 20 px (8 x 8 x 12) | 198,778 | 234,368 | 277,709 | **12.5 / 12.5 fps** |
| 5 of 16 x 20 px | 163,682 | 193,752 | 231,534 | 12.5 / 12.5 fps |
| 4 of 16 x 20 px | 126,856 | 152,998 | 180,423 | 16.7 / 16.7 fps |

The 128K is the same speed (all of it is CPU work in uncontended RAM).
Where the time goes (6 big movers, T an update): the masked blit 17.2k,
the copy to the screen 7.4k, the restore from the background 5.8k, the
sort 5.7k, the collision candidates 4.9k, rectangle tests 3.9k.

**Go**, with a size limit: 6 movers of figure size (16 x 20 px pictures,
8 x 8 footprints) hold 12.5 fps at the worst update on the 48K (3.97 of
4 frames: very little margin); 6 movers of block size (24 x 24 px) do
not (8.3 fps at the worst, 10 at 90%). The options for bigger movers:
fewer of them (4 hold 12.5), smaller pictures, a smaller play area, or
10 fps. The two rounds of tuning that got here: rectangles joined only
when the join is no bigger than the two (a pusher and its crate), and
collision against a per-move candidate list (`iso2_cands`: only the
solids the move's swept box meets).

### The module (`iso.asm`)

Configs `ISO_MAX` 16 objects, `ISO_W` x `ISO_H` 24 bytes x 160 lines at
`ISO_COL` 4, `ISO_ROW` 16; `ISO_BUF` (the background and work buffers,
7,688 bytes, $C000 by default); `ISO_LMAX` 16 (objects sorted in one
rectangle, 16-bit masks). 3,370 bytes in Cogwhistle's stripped build.
Routines (costs from the contracts):

| Routine | What | Cost |
|---|---|---|
| `iso_init` | no objects, the line table | 22,000-24,000 T |
| `iso_room(room)` | floor, walls with doorways, blocks into the top free slots, drawn into the background and onto the screen | 300,000-900,000 T (Cogwhistle's rooms: about 600 kT) |
| `iso_new(slot, init)`, `iso_mark`, `iso_hide`, `iso_gfx`, `iso_obj` | objects from 10-byte records; moved, hidden, a new frame | 41-440 T |
| `iso_move(slot, dx, dy)` | x then y, stopped by solids and the room's edge, crates (`ISO_PUSH`) pushed by pushers (`ISO_PUSHER`), recursively | 200 + 900-2,000 an axis + 180 an object |
| `iso_fall(slot, dz)` | up or down, onto tops, under undersides, onto the floor | about 250 an object |
| `iso_touch(slot, first)` | the next object touching (inclusive) | 200 + 250 an object |
| `iso_frame()` | each moved object's old and new rectangle: restore, list (movers meeting it and the blocks in front of them), Filmation sort, masked draw clipped to it, copy to the screen | 600 + 40 an object + 1,200-60,000 a rectangle |

Frames are the studio's export (`zx_assets::iso::Frame`): (mask, ink)
byte pairs at shifts 0, 2, 4, 6 (2 for grid-only frames). Movement
results: `ISO_BLOCK_X/Y`, `ISO_EDGE_X/Y`, `ISO_PUSHED`. The `;@`
contracts generate the C and BASIC bindings (kit_c.rs and kit_basic.rs
run iso's 70 routines from C and from BASIC as their own group, KIT8).

### Cogwhistle (games/cogwhistle)

The original game for K8 (design: its README.md): a brass porter finds
four cogs in four storerooms, pushing and climbing crates, avoiding
dust mites; Kit 5's front end (title, menu, hi-scores, attract mode).
C, 48K and 128K, 19.4 KB of code and data (11.4 KB on tape). An update
every 4 frames (12.5 fps):

* the cellar with six objects moving (the porter pushing a crate, three
  mites, the cog turning): mean 105,635 T, at most 154,170 T an update
  (55% of the 279,552 T budget), 0 overruns, 48K and 128K alike;
* the pilot's soak, 15,000 frames on the 48K (6,000 on the 128K): 0
  overruns, 11.7 fps over all (room entries included: each draws the room
  whole, about 1.1 M T, then restarts the frame clock), update median
  69 kT, 90% 93 kT, most in play 125 kT; 8 games, 48 rooms entered;
* the robot playtester (zx-playtest, 2 runs x 2 machines x all
  policies): no finding above info (Kit 5's `rec_state` read before its
  first write; scene's self-modifying fade, deliberate);
* golden screenshots (games/cogwhistle/tests): the title, the landing,
  the crate yard after a scripted walk through a doorway.

### The isometric editor (U5.5)

`crates/ferrite/src/ui/gfx/iso.rs`, a plug-in of the graphics studio on
the U5.0 core, for `iso` items (`zx_assets::iso::room`, a stub kind of
the asset format, so its lines round-trip): the room as the Kit draws it
in its projection with the 3D grid over it (cells, each stack's key and
height on its top, the objects' marks); click to stack a block of the
palette's type (right click or Shift takes one off), Object mode places
crates and things on the stacks; the rooms, title, colour and doorways;
the depth-sort and mask checks (interpenetrating boxes, more than
`ISO_LMAX` pictures meeting one, pictures off the play area, frames over
6 bytes, images without masks); the cost bar (iso_room's T-states, an
update's against 12.5 fps); Export (gen/iso.asm, as
`ferrite_games::cogwhistle` makes it). The AI part: `make_iso_room` in
ferrite-ai (the model writes the room in the room grammar from the
description; Ferrite checks it and proposes the write for approval, one
undo step), and the editor's "Room from a description" (copy the
prompt, paste the reply, checked before it is added). No model is called
by Ferrite; the tests use canned replies.

Screenshots: docs/studio/ux/iso/ (iso-wide.png, iso-wide-edit.png (a
click stacks a block), iso-wide-cellar.png at 1600 px; iso-narrow.png
at 760 px), made by
docs/studio/ux/iso/scripts/run-iso.sh (UI scripts, headless).

### Tests

* games/kit/tests/kit8.toml (zx-unit, on Cogwhistle; tests/unit.rs
  `kit8_routines`): 16 tests, every public routine of iso, each with
  `max_cost`. They corrected six contract costs that were too low
  (iso_init, iso_new, iso_mark, iso_hide, iso_gfx, and iso_frame's base).
* tests/iso.rs: the spike (both machines, against the reference);
  `iso_moves_stop_at_walls_and_blocks`, `iso_pushes_crates_and_crates_stop`,
  `iso_falls_onto_blocks_and_the_floor` (flat Z80).
* tests/cogwhistle.rs: generated sources current, builds from the disk,
  the studio's checks pass, the soak, the cellar's six movers, the
  attract mode, the robot playtest, goldens.
* zx-assets `iso::room` (stub round trip, export, checks, a canned AI
  reply); ferrite-ai tests/iso.rs (`make_iso_room` with a canned room,
  its approval, refusals); the studio's `ui::gfx::iso` (pick, stack and
  place, the projection's inverse).
* kit_c, kit_basic, kit_contracts: green, iso as its own group (KIT8). Unchanged: kit1_identity,
  showcase (Glimmerwood's tapes), Swarm, Rooms, Low Orbit, Gauges,
  Vector, Saltglass, kit_strip.

### Leftovers

* Movers of block size: 6 of them reach 8.3 fps at the worst on the 48K.
  Next costs to cut: the masked blit (a 2-byte-wide path for 16 px
  frames), the copy (only the lines a rectangle's objects cover), a
  grid height map for block collision instead of boxes.
* `iso_move`'s `ISO_PUSHED` is set when a crate was pushed at, even if it
  could not move.
* The studio: no drag-painting of stacks, no object dragging (click to
  place, Shift to take); the Export path is fixed (gen/iso.asm under the
  project); the "path checks" (can every cog be reached) are not done.
* `zx_assets::iso::update_cost` (the studio's cost bar) is an estimate:
  calibrated on the spike and on kit8.toml's iso_room and iso_frame, it
  gives the cellar 99 kT with everything moving, against a measured mean
  of 106 kT and a worst of 154 kT.

## K9 (done, 2026-12-07)

Trick add-ons, each opt-in (its own file and module; nothing in Kit 1 or
in the earlier Kit 2 files changed), and the *Tricks gallery*
(games/tricks). Built under a 2.5-hour time box; leftovers below.

### The add-ons (sizes in the gallery's build; costs from the contracts)

| File (module) | Routines | Bytes | Costs, fallbacks |
|---|---|---:|---|
| guard.asm (`guard`, `tg_`) | `tg_check` | 35 | one or two frames; spins of 35 T between interrupts above TG_TURBO (2,400) = a turbo CPU. Measured: 48K/128K/+2A/+3/Pentagon/TC2048 at x1 no, at x2, x4, x8 yes. The Issue 2 rule: every key read keeps bits 0-4 |
| multi.asm (`multi`, `mc_`) | `mc_load`, `mc_on`, `mc_off`, `mc_static`; hook `mc_isr` | 292 | an 8x2 band of 16 columns x MC_ROWS rows (192 bytes of attributes for 3 rows); the ISR is busy from the interrupt to the band's last line (rows 1-3: about 21.5 kT of a 48K frame). Falls back to each cell's first slot (plain 8x8) on a turbo CPU or an unknown model |
| ulaplus.asm (`ulaplus`, `up_`) | `up_detect`, `up_load`, `up_apply`, `up_off`, `up_save`, `up_frame` | 178 | load 1,400-3,300 T (78 T an entry); without ULAplus the standard colours (same attributes). Editor hook for U5.2: write `up_pal`, set `up_dirty`, the frame loop's `up_frame` loads it |
| mouse.asm (`mouse`, `ms_`) | `ms_detect`, `ms_read`, `ms_draw`, `ms_erase`, `ms_update` | 260 | read 34-230 T, pointer 700-900 T; clamped to MS_XMAX/MS_YMAX; without a mouse nothing moves (the gallery moves it with Q A O P) |
| tsound.asm (`tsound`, `ts_`) | `ts_init`, `ts_play`, `ts_stop`; hooks `ts_isr`, `ts_out` | 457 | `have_ay` from `snd_ay48`: a 48K with an AY plays the Kit's AY music; TurboSound voices D-F (about 1,700 T a frame more), three voices on one AY, the beeper lead without an AY; TS_NOTES175 copied over MUS_NOTES on a 1.75 MHz AY (48K add-on, Pentagon) |
| drums.asm (`drums`, `dr_`) | `dr_pick`, `dr_play` | 215 | 448 T a sample (7.8 kHz); Specdrum/Covox (the player's choice: no read-back exists), else AY volume samples on channel C (the top 5 bits through a 32-entry 3 dB table), else a 1-bit beeper click; takes the CPU while it plays (titles, jingles: the 48K sound rule) |
| b2slice.asm (`b2slice`) | `b2_slice_on`, `b2_slice_off`; hooks | 174 | beep2's music in frame_sync's idle time only (from beep_ab.rs's measured animated variant) |

The note table per clock: `ferrite_games::tricks::note_tables_asm_for`
(MUS_NOTES at 1.7734 MHz plus TS_NOTES175 at 1.75 MHz).

### Multicolour: measured

`tests/kit9.rs` checks the band pixel for pixel. MC_AIM (the first
write's T after the beam starts the line above) works from 28 to 96 on
the 48K, 128K and +3, early and late ULA; the Pentagon's window is 26 T
later (built in). Default 62: 34 T of margin each way. mc_isr is entered
at 220 T after the interrupt (Kit ISR without Sprites 2, HALTed main
loop; MC_ENTRY). At 7 and 14 MHz (Ferrite's turbo) `mc_on` returns 0 and
the plain picture shows.

### The Tricks gallery (games/tricks)

Seven pages (keys 1-7): the band, `b2_slice` beeper music with a moving
bar, AY envelope bass, the mouse pointer, the ULAplus palette, the
TurboSound tune, digital drums. Each page names what it found and what
it fell back to. The music (zx-music's demo song as `b2_`, a six-voice
tune written for it), the drums (synthesised in `ferrite_games::tricks`)
and the art are our own.

### Tests

* `tests/kit9.rs` (10): contracts of every K9 routine (static checker);
  `tg_check` on 6 models at x1/x2/x4/x8; every keyboard read in
  games/kit masks bit 6; the key reads on an Issue 2 48K with every
  EAR/MIC output; `mc_` entry time, pixel-exact band and its window on
  48K/128K/+3/Pentagon early and late, the turbo fallback; the C and
  BASIC bindings of every K9 routine generate.
* `tests/tricks.rs` (6): every page on 48K/128K/+3/Pentagon, hardware
  off and on (ULAplus, mouse, TurboSound, Specdrum), against
  games/tricks/tests/golden.txt (framebuffer hashes); the band's turbo
  fallback; TurboSound: voice F's bells only with the second AY (5x+ the
  power of one AY's, 128K, 48K and Pentagon); drum hits counted from the
  rendered audio, left + right (channel C is on the right in ABC
  stereo): 8 of 8 hits on the Specdrum, the AY and the beeper; the
  1.75 MHz table on the Pentagon (A4 = 440 Hz). No audio is played.
* kit_c / kit_basic: K9's modules in two programs of their own (59 + 55
  routines called from C and from BASIC through stubs; kit.bas read back
  against the contracts), run first.
* Unchanged: kit1_identity, kit, showcase, swarm, rooms, loworbit,
  gauges, vector, saltglass.

### Leftovers

* 8x1 multicolour is not built: 16 columns a line need at least 208 T
  of transfers in a 224-T line (POP and LD (nn),HL), and those writes
  fall in the display's contended time, so it needs an engine of its own,
  exact to the contention pattern of each timing (8x2 writes in the
  border, uncontended). Also not built: a band wider than 16 columns,
  and the band with Sprites 2 (SPR_EXT: a longer ISR, MC_ENTRY to
  measure).
* At 16:13 K7's new cells.asm (not yet in kit_c.rs's KIT7 list) falls
  into the Kit 1 group of kit_c / kit_basic, which then overflows the
  fast blocks, and its `sd_cpoly` has a parameter `attr`
  (kit_names_are_not_basic_or_c_words). K9's groups run first and pass.
* An AY envelope bass instrument in the Kit player (the gallery writes
  the envelope registers itself).
* The studio's turbo warning; the hardware test tape's reports.

## K7 (core, 2026-12-07; tools, BASIC and parity left)

Flight simulation, the core part, under a 3-hour time box. The research
and the spikes are in FLIGHT.md (§4.11 has the spike results and what
they changed).

### Done

| File | What |
|---|---|
| games/kit/solid.asm | `sd_`: the pixel view. A banked horizon with ground bands (PUSH rows, per-screen row skipping), and `sd_poly` convex polygons. Exact model: ferrite_games::kit7::solid. It also holds `sd2_poly`'s cell mode, which cells.asm uses |
| games/kit/cells.asm | new, opt-in, no self-modifying code. The view in whole cells: `sd_cells` draws the horizon as attributes, with exact pixels in the cells it crosses (and a wings-level fast path); `sd_cpoly` draws polygons of cells |
| games/kit/flight.asm | `fl_`: a fixed 1/25 s step whatever the frame rate (`fl_run`: a step every 2 frames, the odd frame carried, deterministic for any pattern of elapsed frames). Also `fl_controls` (attitude command; throttle 8 a call), `fl_judge` (a touchdown's score and reason) and `fl_camera` (the basis `fl_m`, the eye `fl_cam`, the `sd_hz`) |
| games/kit/world.asm | `wd_`: ground polygons from the eye. A circle cull (distance, behind, off the side), then the near clip and projection. The projection is one 16 x 8 multiply a coordinate, by an 8-bit mantissa of F/z from `mx_recip`. A corner 128 m or more ahead is taken from the polygon's centre in 8-bit offsets (3.5 px or less). Then pixels or cells by the pattern byte. `wd_runway` gives a point's frame on a runway |
| games/kit/panel.asm | `pn_`: digits, bars, lights and a heading tape, each skipping screens that already show its value |
| games/skerry/ | *Skerry Post* in C on the 128K (main.c, cold.asm front end, mirror.asm: cells, flight, world, panel and data in the mirrored region) |
| crates/ferrite-games/src/kit7.rs, skerry.rs | solid's model; Skerry's world, glyphs and notes |
| crates/ferrite-games/tests/kit7.rs, kit7_flight.rs, skerry.rs | the tests below |

### Skerry Post (C, 128K)

You carry the post between four islands. Each touchdown is judged on its
sink rate, bank and nose; a ditching or a crash costs one of 3 planes. The
title is the Kit 5 front end, and the attract mode is flown by a pilot in
C.

* **Controls:** Q/A nose, O/P bank, SPACE+Q/A throttle, SPACE brakes.
* **View:** sky bright cyan, sea blue, islands green, strips white with a
  red threshold bar. The horizon tilts with exact edge cells.
* **Panel:**
  * row 16: the heading tape;
  * row 17: speed (knots), altitude and heading;
  * row 19: throttle, the target island and the STALL light;
  * row 21: score and planes;
  * row 23: messages (4 s; cleared on lift-off).
* **Size:** main code $7600-$9E5C (limit $A200); mirror $DB00-$F25F (1.4 KB free);
  tape 2:34.
* **Rate:** 4 frames an update (12.5 fps). In 3,000 attract frames there
  were 676 updates and 196 overruns. Update work in the next 1,500 frames
  (cruising and turning at 128 m): median 231 kT, 90 % 346 kT, at most
  379 kT (budget 283 kT).
  * By profile, the take-off run on Ness averages about 420 kT an update,
    and the banked cruise about 320 kT.
  * Level cruise over the sea fits.
  * Scenes with an island near (the Ness strip at the start, the
    approaches) run at 6-8 fps.
  * Physics and replays are unaffected, because `fl_run` steps by elapsed
    frames.

### Tests (all pass)

* **kit7.rs:**
  * `solid_equals_its_model`;
  * `spike_s1_s2_costs`;
  * `cells_equal_their_model`: `sd_cells` against its exact model, 360
    random horizons on 3 views, the whole screen compared;
  * `cpoly_fills_cells`: a rectangle exactly, a sliver, and 200 random
    polygons against the cells' centres.
* **kit7_flight.rs:**
  * S3 against f64;
  * `fl_run` by frames;
  * `fl_camera` and `fl_judge`;
  * `wd_ground` against an f64 camera.
* **skerry.rs:**
  * the attract mode flies (it takes off, climbs to 129 m and turns),
    with the rate report and shots;
  * a player takes off from the title by the keys.
* **Kit bindings:** kit_contracts, kit_c and kit_basic generate and run
  the bindings for the new modules. In kit_c and kit_basic, Kit 7 runs as
  two programs, each calling its own modules' routines.

### Left (for the K7 tools job and a K7 round 2)

* **Tools and U5.6:** the world editor, panel layout tool, aircraft tuner,
  flight recorder view, and the U5.6 vector studio. They can drive the
  module through the data it already reads:
  * `wd_poly` / `wd_rwy` records; patterns as $80 + an attribute;
  * `fl_craft` (18 bytes);
  * `pn_inst` records;
  * the `fl_state` replay (`fe` record buffer).
* **BASIC and parity:** *Skerry Post* in BASIC, and the replay parity test
  (asm/C/BASIC) with frame rates within a few per cent. Not started. The
  bindings exist (kit.bas declares every routine), and the C game uses
  only Kit calls and globals, so a line-for-line port is direct.
* **Speed:** corner projection is the cost now. Planned:
  * `w3_`'s table-multiply kernel and one restoring division per
    coordinate;
  * cached projections, and K2.6's roll-rotate.
  * The rest of K2.6 (dirty-band clear and stars every other frame as
    opt-in `w3_` options) was not done: wire.asm is unchanged.
* **Spikes:** S4-S9 not run. 48K at 12.5 fps (S9) is undecided; Skerry is
  128K only.
* **Acceptance not met:**
  * view and runway costs against Ferrite Flight (FLIGHT §4.11);
  * the 0-overrun soak (196 of 676 at 12.5 fps);
  * the robot playtest (crates/zx-playtest) was not run.
* **Not checked:** zx-playtest, screen goldens for Skerry.


## K10 (core, 2026-12-07; course editor, BASIC and forks left)

2.5D road racing under a 3-hour time box. The research is in ROAD.md.
The spikes ran as the module was built, on the module itself and on
*Tideway*, rather than as separate programs.

### Spikes R1-R9 and the go/no-go

The costs are in T per update, measured in Ferrite: the kit10.rs
`road_profile` (ignored) and the tideway.rs runs.

| # | Pass (ROAD.md §4.10) | Measured | Verdict |
|---|---|---|---|
| R1 | the row writer ≤ 450 T a row | The writers (rd_write / rd_write2 with the LD fill chains) take ~59 kT for 112 rows, about 525 T a row. Building the runs costs ~950 T a row more: rd_row's PUSHes, road_draw's walk, stepping and multiplies. Two measures already cut it: odd rows share the runs of the row above them, which nearly halves the cost, and a pair of rows takes one double step and table-driven byte/mask conversion. In all, ~166 kT for the 112-row view | the writer is close; the run building was not in the estimate. **Missed** |
| R2 | projection ≤ 23 kT; equal to the Rust model | ~54 kT for 21 boundaries (2.6 kT each, half of it 16 x 8 multiplies). The output equals `zx_gfx::road` byte for byte (kit10.rs, random courses) | exact; 2.3x over |
| R3 | sprites within §4.4 | `rsp_draw` costs 400-12,000 T an object (pre-shifted, 4 shifts, masked). A busy update spends ~40 kT on sprites, as estimated. `rsp_spans` and the run-time shift were not built | met (pre-shifted only) |
| R4 | **go/no-go: 25 on the 128K**, ≥ 95% on time, lag ≤ 3 | *Tideway*: median 292 kT, 90th percentile 352 kT, at most 423 kT | **no-go for 25.** **Go at 10 updates a second** (rate 5, none late in the soak). Rate 4 was tried: 11.1 a second with 49% of updates late |
| R5 | **go/no-go: 16.7 on the 48K**, no torn frames | `road_copy` copies the shadow (at $C000) behind the beam, ~650 T a row, about 1.05 frames. No frame shows two pictures: kit10.rs (the road alone, 9.9 updates a second with the copy) and *Tideway* on the 48K (966 copies) | **no-go for 16.7**; no torn frames; *Tideway* runs at 8.1 a second |
| R6 | the user picks the size steps | sizes are area-averaged by `make_scaled` (3-5 a sprite, ratio 1.42-1.6); there was no comparison run | open: the user picks |
| R7 | lag ≤ 3 frames (128K), ≤ 4 (48K) | 5-9 frames over 5 phases on the 128K, 8-13 on the 48K | **revised**: the classics at 10 a second show 5-8 |
| R8 | a 48K build fits with ≥ 1.5 KB free | *Tideway* is one tape for both machines. The shadow takes $C800-$D7FF and $D900-$DABF. Saving moved below $C800, and the 48K's recording (for the attract mode) is 256 bytes at $D800. The main block ends at $A9AE, with ~600 bytes free below the fast blocks | met, tightly |
| R9 | C/BASIC skeletons within 3% | C: the game. BASIC not done | half |

**Decision:** go, with revised targets:

* **128K:** 10 updates a second (rate 5), with a detail ladder.
* **48K:** 8.1 a second (rate 6) with the shadow and `road_copy`.
* **Steering:** 5-9 frames on the 128K, 8-13 on the 48K.

This is the level of the best classics: WEC Le Mans 11.4, Chase H.Q.
10.3, Full Throttle 12.9 (a simpler road). ROAD.md's 25 a second would
need a different row engine; see "Left".

### Done

| File | What |
|---|---|
| games/kit/road.asm | `road_` (4,882 bytes, with the road_scale 1 KB and road_recip 512 B tables, plus the 2.5 KB `ROAD_TAB` block: variables, the boundaries, row addresses and the end-conversion tables). It does the following: <ul><li>walks the course into a 32-slot ring (`road_move`);</li><li>projects up to `road_far` boundaries (`road_project`), with curves, hills, crests, tunnels (`ROAD_TUNNEL`) and the water line, which narrows the road from its low edges and sets the wet style;</li><li>draws the ground rows 64-175 (`road_draw`): verge, kerbs, road and line, as distance stripes from a 4-line pattern set (`road_patterns`). Runs are built by PUSH, odd rows share the row above, and the fills are LD chains;</li><li>draws the sky and skyline (`road_sky`), skipped on a screen that is known clean;</li><li>sets the view's colours (`road_attrs`);</li><li>copies the 48K shadow behind the beam (`road_copy`);</li><li>collects the roadside objects far to near (`road_collect`) and places cars (`road_place`).</li></ul>The model is `zx_gfx::road` |
| games/kit/scale.asm | `rsp_draw` (365 bytes): a scaled, masked, pre-shifted sprite. It picks the size for the distance, clips at the view's sides, its top and the crest in front, and marks the sky as dirty |
| crates/zx-gfx/src/road.rs | the Rust reference (`Road`, `Walker`, `Cam`); `make_scaled` (sizes by area average, the mask dilated by 1 px) and `draw_scaled` |
| games/tideway/ | *Tideway* in C, one tape for the 48K and 128K (main.c, data.asm with a 43-segment lap of NESS, HOLM, SULE and VARDE, mirror.asm, cold.asm with Kit 5's front end). README.md has the rules and the map. cold.asm defines `MX_SIN` so that the unused sine reserve is dropped (see "Left") |
| crates/ferrite-games/src/tideway.rs | the patterns, the skyline, the van, cart, pole and post box masters through `make_scaled`, and the glyphs |
| crates/ferrite-games/tests/kit10.rs | <ul><li>projection and rows equal to the model, on random courses;</li><li>`rsp_draw` equal to `draw_scaled`;</li><li>the 48K whole-picture test;</li><li>`road_profile`</li></ul> |
| crates/ferrite-games/tests/tideway.rs | <ul><li>the generated sources are current;</li><li>the 128K soak (3,000 frames by the pilot);</li><li>the meter on both machines (the classics' method);</li><li>four goldens;</li><li>the 48K soak with the beam check, which asserts that no frame shows two pictures and that road_copy is called within 3,000 T of the interrupt;</li><li>the robot playtest</li></ul> |
| kit_contracts.rs, kit_c.rs, kit_basic.rs | a KIT10 group (road, scale). Every routine has a contract, and the contracts hold statically. The routines with computed jumps or a moved SP are listed as exceptions: rd_row, rd_write(2), rd_fill(2), rd_fend(2), road_draw, road_sky. The C and BASIC bindings generate and run. The BASIC check uses its own program (screen + maths + kit10) |

### Tideway (C, 128K and 48K)

You drive the island post van round the lap before the tide closes the
causeways:

* The water narrows the road from its low edges; deeper than the road is
  wide, and the van is swamped.
* There are post boxes to deliver to (the tide is held back), marker
  poles at the causeways' edges, a brick tunnel under HOLM, slow peat
  carts and two rival couriers.
* The front end, the hi-scores, the attract replay and saving come from
  Kit 5.

**Measured** (tideway.rs, on games/tideway):

| | |
|---|---|
| Soak, 3,000 frames by the pilot | 600 updates (10.0 a second, rate 5), **none late** (the test asserts it). Update work over the next 2,000 frames: median 292 kT, 90th percentile 352 kT, at most 423 kT (budget 354.5 kT). The road is drawn to 16 boundaries (72 m). After a late update the ladder draws 2 fewer, down to 10, and wins them back one every 12 updates |
| Rate 4 (12.5), tried | 667 updates in 3,000 frames (11.1 a second), 325 of them late; the meter 12.4 on the first straight; steering after 6-9 frames. Kept at rate 5: a steady 5 frames rather than 4 and 5 by turns |
| The meter (ROAD.md §2.2 / §2.4 method) | 10.0 updates a second, 10.0 screen changes a second (double buffered), 5 frames between; steering shows after 5, 7, 9, 6 and 8 frames |
| 48K, 3,000 frames by the pilot | 483 updates (8.1 a second, rate 6). 95 were late: the work is median 419 kT, 90th percentile 471 kT, with the copy (budget 419 kT). 0 frames show two pictures. Steering shows after 8-13 frames (the picture is copied at the start of the next update). The 48K draws into uncontended RAM, so all but the copy is cheaper than on the 128K |
| The update's cost, approximately (the per-routine profile) | road rows ~165 kT (rd_row 44, road_draw 31, the writers and fills 62, steps and multiplies ~28), projection ~36 kT, sprites ~33 kT, C ~17 kT, sky ~11 kT |
| Robot playtest | runs; informational findings only (an uninitialised read of rec_state in the front end; deliberate self-modifying code) |

**The classics' table with Tideway added** (ROAD.md §2.2 and §2.4, the
same meter):

| Game | Model | Updates/s | Frames between | kT | Lag (5 phases) |
|---|---|---:|---|---:|---|
| Full Throttle | 48K | 12.9 | 3-4 | 271 | - |
| WEC Le Mans | 128K | 11.4 | 4 (4-6) | 278 | 6-8 |
| Chase H.Q. | 128K | 10.3 | 5 (4-7) | 344 | 5-8 |
| **Tideway** | 128K | **10.0** | 5 | 292 | **5-9** |
| **Tideway** | 48K | **8.1** | 6 (6-7) | 419 | **8-13** |
| Power Drift | 128K | 9.6 | 5 (5-6) | 352 | 8-12 |
| Speed King 2 | 128K | 9.4 | 5-6 | 377 | 5-8 |
| Super Hang-On | 128K | 8.4 | 6 (5-8) | 422 | 7-10 |

**Screens:**

* games/tideway/tests/title-128k.png, start-128k.png, play-128k.png,
  play-48k.png (the goldens);
* the play shots tideway-play-0..7.png, tideway-play-48k.png and the
  reports (tideway-report.txt, tideway-48k-report.txt,
  tideway-meter.txt), written to `FERRITE_SHOTS` when it is set.

**Unchanged:** kit1_identity, showcase, swarm, rooms, loworbit, gauges,
vector, saltglass and tricks all pass.

### Left

* **Speed:** rate 4 (12.5) or 3 (16.7) on the 128K needs a different
  row engine. The ideas:
  * a fixed per-row z / scale table in place of stepping between
    boundaries;
  * rows as byte spans or prebuilt row images keyed by the edges;
  * skipping rows that are the same as that screen's last picture;
  * fewer multiplies in `road_project`, which now does 16 x 8 multiplies
    per boundary.

  The run building (~105 kT) is the target, not the writers (~59 kT).
  The median at rate 5 is 292 kT against rate 4's 283.6 kT budget, but
  the 90th percentile is 352 kT, so rate 4 needs ~70 kT off the busy
  updates.
* **The 48K:** a longer recording for the attract mode (256 bytes now).
  The rate is 8.1 with a fifth of the updates late: rate 7 or a lower
  far end would make it steady.
* **The rest of Tideway:**
  * forks (the high road or the low sands; `road_` has no fork rows yet);
  * a tunnel ceiling (the tunnel is the walls only);
  * sound;
  * golden laps over a whole lap (now three screens and the soak).
* **Tools:** the course editor and the `make_course` panel
  (crates/ferrite/src/ui/), and the `make_scaled` strip editor.
* **BASIC:** Tideway in BASIC and the C/BASIC replay parity (R9).
* **R3 extras and R6:** `rsp_spans` for the largest sizes, the run-time
  shift, and the size-step comparison for the user.
* **A config bug:** `mx_trig = 0` did not drop maths.asm's `MX_SIN`
  reserve (768 bytes). zxc's kit.rs sizes reserves from every EQU,
  apparently including maths.asm's `IFNDEF` default. Tideway works round
  it by defining `MX_SIN` itself.

## K7 second pass (2026-12-07): smooth edges, landmarks, waves

A 2.5-hour pass on the flight module and *Skerry Post* (FLIGHT.md §4.11,
"Second pass").

### Done

* **Smooth edges (cells.asm `sd_cpoly`):** whole attribute cells inside;
  in a cell an edge crosses, exact pixels (ink the polygon's colour, paper
  what was behind). Where three colours meet, the two covering most of
  the cell stay (the cell is left alone if the polygon's is the least).
  The spans come from `sd2_poly`'s mode 2 (solid.asm: XL/XR per row,
  16-bit, biased). Model: `Solid::spans` and `Solid::cpoly` (kit7.rs);
  `cpoly_equals_its_model` draws 753 random polygons in three views, and
  every pixel and attribute equals the model's. `sd_cpoly` needs
  `sd_init`'s masks: Skerry did not call it, so every edge came out as
  whole cells until it did (skerry_scenes now checks the masks).
* **Landmarks (world.asm `wd_post`, record `wd_mark`, 7 bytes: x, y, h,
  w, pattern):** an upright face from the foot to the top. Skerry has
  nine: the Ness lighthouse (red over white), the Holm mast (red), huts
  on Sule and a chapel on Varde. Islands within 800 m get theirs and the
  threshold bars.
* **Waves (`wd_waves`):** a 3 x 3 lattice every 128 m, round a point
  300 m + twice the height ahead (at most 600 m). Each point 20-600 m
  ahead and in the view is a crest of 6, 4 or 2 pixels, drawn into
  plain-sea cells only. Not drawn on the ground.
* **Skerry fixes:**
  * `fe_cap = 8`: it was 3, below the rate of 4, so the flight ran at
    3/4 speed and slower still when late;
  * the hop check counts frames;
  * a stopped plane on a strip shows "FIRE WITH UP: THE THROTTLE" (the
    robot playtester called the still screen a hang);
  * a crash off the strips says "CRASHED INTO THE SEA".
* **Tests:**
  * kit7.rs: `cpoly_equals_its_model`, `cpoly_edges_are_pixels`.
  * skerry.rs:
    * `skerry_scenes`: take-off, climb-out over Ness, banked turn,
      approach and touchdown on Holm (judged), a ditching (costs a
      plane), sea cruise; the cost of each; shots.
    * `skerry_robot_playtest` (zx-playtest, 4 runs x 2 min).
    * `skerry_s9_48k_layout` (ignored).
  * kit_c and kit_basic: Kit 7 in four programs from $6400 (solid with
    flight, cells, world, panel). World with what it uses is the
    largest; the BASIC one has about 300 bytes left.

### Numbers (128K, rate 4, update work in T over 60 frames)

| Scene | First pass: median / most | Now: median / most | Overruns now |
|---|---:|---:|---:|
| take-off on Ness | 374 k / 406 k | 671 k / 682 k | 6 of 6 |
| climb-out (old place: 70 m, sea ahead) | 202 k / 208 k | 298 k / 313 k | 2 |
| climb-out over Ness (45 m, the strip ahead) | - | 610 k / 625 k | 7 of 7 |
| banked turn by Holm | 413 k / 444 k | 791 k / 823 k | 5 of 5 |
| approach to Holm | 199 k / 205 k | 335 k / 361 k | 9 |
| sea cruise | 75 k / 90 k | 119 k / 125 k | 0 |

* **Soak** (3,000 attract frames, then the work over 1,500 frames):
  * first pass: 676 updates, 196 overruns; median 231 kT, 90 % 346 kT,
    at most 379 kT;
  * now: 532 updates, 297 overruns; median 194 kT, 90 % 399 kT, at most
    677 kT.
* **Rate:** neither 12.5 fps without overruns nor an honest 10 fps.
  * Open sea fits 12.5 fps (budget 280 kT).
  * Near an island an update takes 5-12 frames (4-10 fps). Beyond 8
    frames (`fe_cap`) the flight runs slower than real time.
  * RATE stays 4, so the light scenes keep 12.5 fps.
* **Where it goes** (profiles, banked by Holm):
  * the corners' projection (`wd_ground` and its multiplies) about 28 %;
  * the edge cells (`sd3_*`, about 2 kT each, 60-70 an update) about 30 %;
  * the banked horizon 12 % (97 kT);
  * `sd2_edge` 9.5 %.
* **Size:** main block $7600-$A0C1 (318 bytes free); mirror $DB00-$F789
  (119 bytes free); tape 16.6 KB.

### Spikes

* **S9 (48K layout):** Skerry's module set with `model = "48k"` builds,
  boots and flies.
  * About 9.6 KB is free: the largest gaps are $C87C-$DAFF (4.7 KB) and
    $BC00-$C3FF (2 KB). This is Skerry's set, not all of §4.8's.
  * Attract on the 48K: 335 updates and 191 overruns in 1,500 frames;
    median 449 kT, at most 567 kT.
  * So 12.5 fps on the 48K is a no-go.
* **S4-S8:** not run.

### Left

* **Speed** (in payoff order):
  * a cheaper corner projection: `w3_`'s table multiply, cached and
    roll-rotated projections (K2.6);
  * the near-plane clip's 32-bit divides;
  * a per-line writer for edge cells (sd3 is 8 lines x 100-130 T plus
    the merge);
  * the banked horizon (97 kT against Ferrite Flight's 60-62 kT).
* **Not done:** K2.6's opt-in `w3_` options (wire.asm is unchanged).
* **For the BASIC and tools job** (the records are stable):
  * `wd_poly` and `wd_rwy`;
  * `wd_mark` (new);
  * `fl_craft`;
  * `pn_inst`;
  * the pattern byte ($80 + attribute: cells with smooth edges).

## K7 third pass (2026-12-07): *Skerry Post* in BASIC, replay parity, the four flight editors

A 2.5-hour pass (FLIGHT.md §7, K7.5 and K7.6). Speed was not part of it:
the render path and the Kit's flight modules are unchanged.

### *Skerry Post* in BASIC

* **Where:** a project of its own, `games/skerry-bas/` (name `skerryb`,
  `main.bas`, tape `skerryb.tap`).
  * Why a project and not a second source in games/skerry: a manifest
    has one `source` and no variants, and the studio's Build & Run
    builds the open project's manifest. Opening games/skerry-bas builds
    and runs the BASIC game; opening games/skerry, the C one.
  * The assets are Skerry's, through `../skerry/`: data.asm (the
    records, the Tern), mirror.asm, cold.asm and gen/ (world, notes,
    glyphs). gen/ is now written to disk (`SKERRY_GEN=1`;
    `skerry_generated_sources_are_current` checks it), so both projects
    build in the studio.
  * The BASIC globals have C's names (`_plane`, `_lives`, ...), so
    data.asm's references resolve in both.
* **The same game:** a line-for-line port of main.c (355 lines against
  298).
  * The same Kit modules and `[kit]` values, plus `stack_size = 256`
    (C keeps 512). The deepest the BASIC stack goes through the title
    and the attract flight is 78 bytes. `skerry_bas_builds_and_flies`
    paints the stack and checks that 64 bytes stay unused.
  * M6 records and strings: `DIM plane AS kit_fl_state`,
    `DIM inst(5) AS kit_pn_inst => {...}`, with records passed as
    `@plane` and `@runways(i)`. Labels are built with
    `CHR$(KIT_TXT_AT)`. Messages are numbers, each printing a constant
    string; in C they are string pointers.
  * No PEEK or POKE.
  * The K5 front end: `kit_fe_run(@skerry_game)` and the hiscore table.
* **Size:** code2 (the main block) is 11,396 bytes against C's 11,166
  (+230, 2 %), leaving 124 bytes below WD_VARS ($A300). The tape plays
  for 2:43.2 against C's 2:42.4.
  * The first build was 693 bytes over. What fixed it:
    * `target * 6` written as shifts. The multiply linked the 32-bit
      helpers; dropping it saved 366 bytes.
    * `1 << i` replaced by a `near()` array, saving 100 bytes (the
      16-bit shift helper).
    * The stack cut to 256 bytes.
* **Rate:** the BASIC game is as fast as the C one. Figures are under
  "Replay parity".

### Replay parity (crates/ferrite-games/tests/skerry_bas.rs)

* **`skerry_replay_parity_c_basic_asm`:**
  * **The recording:** 700 updates of the C game's attract pilot,
    traced and turned into a `rec_` recording (485 bytes).
  * **The replay:** in C and in BASIC, through the K5 front end's
    attract replay (`fe_rec_mode`, REC_BUF).
  * **What is compared, C against BASIC:**
    * the 48-byte `fl_state` at every `fl_step` return;
    * at every `_frame` entry: `in_now`, `in_new`, the elapsed frames,
      the plane and the game's globals (lives, game_over, target,
      landed_on, last_score, air, msg_t, dirty, score, ticks and leg).
  * **The asm leg:** the same updates through flight.asm alone on
    kit2's flat Z80, with no game language:
    * `fl_init` with the Tern, and the plane placed where `spawn`
      puts it;
    * for each update, `fl_controls`, then `fl_run` one frame at a
      time (`fl_run` gives the same steps for any pattern of elapsed
      frames).

    `fl_state` is compared at every step, except frac (+34), which is
    compared at the ends of updates.
  * **Result:** 1,837 steps, peaking at 129 m, equal in all three.
  * **Mean update work:** C 353,531 T against BASIC 347,092 T
    (−1.82 %). The 700 updates take 3,815 frames in C (9.17 updates a
    second) and 3,771 in BASIC (9.28).
  * **Shots:** the pictures finished before updates 40, 120, 260, 420
    and 600, side by side (C left, BASIC right):
    docs/studio/ux/flight/game/skerry-c-vs-bas-*.png, with
    skerry-parity.txt.
    * The test asserts that the screens' 6,912 bytes are equal.
    * The pictures are read from the double buffer's memory: the
      screen waiting for the flip, or else the one shown.
    * The emulator's picture at a frame's end does not work for this:
      it showed C and BASIC one flip apart (1 m of altitude, or a
      bank's worth of horizon), because the two games' frame timings
      differ.
* **`skerry_replay_parity_crash_and_respawn`:** a hand-written recording
  (throttle, roll, pull up, then dive into the sea). 499 updates and
  1,006 steps, all equal. Lives go from 3 to 2 and the plane respawns.

### The tools (FLIGHT.md §7, K7.5)

* **The code:**
  * The model is `crates/ferrite-games/src/flight.rs`. Records go to
    text and asm and back, byte for byte. The replay and the curves run
    the Kit's own flight.asm on kit2's Z80.
  * The editors are `crates/ferrite/src/ui/gfx/flight.rs`, a graphics
    studio plug-in. It edits items of the new `Kind::Flight`, written
    `flight NAME world|craft|rec|panel` with `~` lines.
  * `games/skerry/gfx/skerry.zxa` holds Skerry's four items, made by
    `skerry::flight_zxa` and checked current. Properties lists the
    file's flight items; clicking one opens its editor.

1. **World editor: done.**
   * A top-down map of the `wd_poly` groups (isles, with the far shapes
     outlined; strips; bars), the `wd_rwy` runways (threshold, heading,
     length, width) and the `wd_mark` landmarks (with their heights).
   * A click selects. It tries the selected polygon's vertices first,
     then landmarks and thresholds, then the smallest polygon under the
     point. A drag moves the record, or the vertex alone.
   * Properties show:
     * the groups with their types and bytes;
     * the record's fields;
     * "Fit the circle";
     * the checks: convex, and every vertex inside the culling circle;
     * Export: gen/world.asm's labels and records.
2. **Aircraft tuner: done.**
   * The 18 `fl_craft` fields.
   * Four curves, the Kit's `fl_step` (Z80) against the f64 model:

     | Curve | Z80 | f64 | Apart |
     |---|---:|---:|---:|
     | cruise | 50.07 m/s | 49.65 m/s | 0.84 % |
     | turn | 6.50 deg/s | 6.62 deg/s | 1.83 % |
     | stall | 25.07 m/s | 24.81 m/s | 1.05 % |
     | take-off run to 10 m | 199.5 m | 205.0 m | 2.69 % |

   * Export.
3. **Flight recorder view: done.**
   * A `rec_` recording replayed through flight.asm with the file's
     craft, from a `start X Y` line.
   * Two views: from above, over the world's islands; and from the
     side, height against distance flown. Touchdowns are marked red and
     lift-offs green.
   * A step slider with ±1 and ±25 buttons, drawn in the view (the
     host's timeline panel is for animation editors only). A click picks
     the nearest step.
   * Properties show the update, its controls and the decoded
     `fl_state`.
   * Export: the recording's bytes.
4. **Panel layout tool: done.**
   * The `pn_inst` records on the 32 × 24 cells.
   * The preview is drawn by the Kit's own `pn_` routines on kit2's Z80
     (`flight::panel_screen`).
     * It uses the item's `glyphs ../gen/glyphs.asm` line (the game's
       glyph planes) and its `strip` line (the tape's strip).
     * A Sample slider sets each instrument's value across its range,
       and Sweep animates it.
     * Without glyphs, the view falls back to drawn samples.
     * `panel_preview_equals_the_games_frame` (skerry_bas.rs) checks the
       preview against the C game's attract mode at 10 updates (climbing
       and turning). For the values main.c's `draw_panel` gives the
       plane, the preview has the frame's bytes in every instrument's
       cells: digits and tape in pixels and attributes, bar and light in
       attributes.
   * A click selects; a drag moves by cells.
   * Properties: the fields, the checks and Export.
   * The cost comes from panel.asm's `;@ cost` lines. Skerry's panel
     costs 11,130 T an update with every instrument changed, and 720 T
     with none.

* **Tests:**
  * flight_tools.rs (5):
    * `world_records_round_trip_byte_exact`: each group's bytes equal
      the assembled gen/world.asm at its label. The text goes through
      the asset format, and the export reassembles to the same 616
      bytes. A vertex edit changes one byte.
    * `craft_record_round_trips_and_its_curves_match_the_f64_model`:
      the four curves are within 5 %.
    * `panel_records_round_trip_byte_exact`: read from the built C
      game's `_p_spd` to `_p_stall`.
    * `recording_and_fl_state_round_trip_and_replay`.
    * `skerry_flight_file_is_current`.
  * The app's `ui::gfx::flight::tests` (2): the file's items, picking
    and moving.
* **Screenshots** are in docs/studio/ux/flight/. The scripts are in
  scripts/: run-flight.sh, flight-wide.txt and flight-narrow.txt.
  * Wide (1600 × 1000): flight-world-wide, -world-selected-wide,
    -world-vertex-wide, -world-export-wide, -tuner-wide,
    -recorder-wide, -recorder-ditch-wide and -panel-wide.
  * Narrow (760 × 900, Properties in the ⚙ popover): flight-world-narrow,
    -world-props-narrow, -tuner-narrow, -recorder-narrow,
    -recorder-props-narrow and -panel-narrow.
* **Shared files, small additive edits:**
  * zx-assets `model.rs`: `Kind::Flight`;
  * ferrite-games `lib.rs`: `pub mod flight`;
  * `skerry.rs`: functions appended;
  * gfx `mod.rs`: the module, and the plug-in after Vector.

### Left

* **World editor:**
  * splitting polygons into convex parts;
  * height painting;
  * the 3D preview;
  * the sector and bank meter;
  * the sparseness check;
  * adding and deleting records (today that is done in the text).
* **Panel layout tool:** sources, ranges and periods from `fl_state`'s
  `;@ field` list. Not possible yet: `pn_inst` has no source field, so
  the game feeds each instrument, and the sweep runs each instrument
  over its whole range.
* **Aircraft tuner:** CL(α), the drag polar and the sink polar. The
  tuner plots S3's four checks instead.
* **AI designer tools:** `make_world`, `make_panel` and `make_craft`.
* **The BASIC game:**
  * the stack depth was measured over the title and attract only, not
    the hiscore entry;
  * the main block has 124 bytes left.
* **From the second pass:** S4-S8 and speed, unchanged.

## K7 speed pass (2026-12-07): *Skerry Post*, 2 hours

The goal was 12.5 fps (an update every 4 frames, 280.6 kT) on the 128K near
the islands as well as over the sea, with no late updates. **It is not
reached.** Near the islands, updates are 16-150 % over the budget. The
pass took the drawing down by 2-23 % with the same pictures. The open sea
and the attract's cruise now run with no update late by the clock and none
over the budget.

### Lateness, by the clock

The Kit's `overruns` counter undercounts, so the tests now measure by the
emulator's clock (`frame_costs` in crates/ferrite-games/tests/skerry.rs):
* an update is late when it starts more than `rate` frames and a half
  after the one before;
* it is over the budget when its work exceeds `rate` x 70,908 - 3,000 T.

`skerry_scenes` asserts that the sea cruise has 0 late and 0 over the
budget. `skerry_attract_flies_at_its_rate` asserts the same for its
1,500-frame soak.

### Numbers (128K, rate 4)

Each scene runs for 60 frames. Work is per update, from `fr_update` to
`.go`: median / most, with the drawing's median after it. "Before" is
this pass's test run on the original cells.asm, world.asm and solid.asm.

| Scene | Before | Updates (late) | After | Updates (late) |
|---|---|---:|---|---:|
| take-off on Ness | 677 / 690 kT, drawing 598 | 6 (5) | 520 / 580 kT, drawing 452 | 8 (7) |
| climb-out over Ness | 603 / 621 kT, drawing 525 | 7 (6) | 554 / 600 kT, drawing 494 | 8 (7) |
| banked turn by Holm | 795 / 818 kT, drawing 718 | 5 (4) | 705 / 791 kT, drawing 628 | 6 (5) |
| approach to Holm | 335 / 362 kT, drawing 280 | 13 (9) | 325 / 356 kT, drawing 275 | 13 (7) |
| sea cruise | 119 / 125 kT, drawing 79 | 15 (0) | 116 / 124 kT, drawing 77 | 15 (0) |

* **Rate:** updates a second, before to after:
  * take-off 5.0 to 6.7;
  * climb-out 5.8 to 6.7;
  * banked turn 4.2 to 5.0;
  * approach 10.8 to 10.8;
  * sea 12.5 to 12.5.
* **Late counts:** they hardly fall because the scenes now fit more
  updates in the same 60 frames, and nearly every update near an island
  is still late.
* **Soak** (3,000 attract frames, then 1,500 frames by the clock):
  * before: 532 of 750 updates, 300 overruns; the 1,500 frames had 375 of
    375 updates on time, 0 late, 4 over the budget;
  * after: 550 of 750 updates, 310 overruns; the 1,500 frames had 375 of
    375 updates on time, 0 late, 0 over the budget.
  * The first 3,000 frames include the take-off and the climb, so they
    are late either way.
* **Far from the goal:** the median update against the 280.6 kT budget is
  * 1.85 times at take-off, 1.97 times in the climb-out, 2.51 times in
    the banked turn, 1.16 times on the approach and 0.41 times at sea.
* **The physics amplifies it:** a late update runs more physics steps
  (about 17 kT each, up to `fe_cap` = 8).

**Pinned render bench** (`skerry_render_bench`, ignored): the drawing
alone (`fr_begin` to `db_end`), the median of 24 draws of a frozen state.
The scripted scenes vary by 10-60 kT from run to run, so this is the
comparison to trust.

| View | Before | After | Change |
|---|---:|---:|---:|
| take-off | 567.4 kT | 437.5 kT | −22.9 % |
| climb-out | 541.6 kT | 488.6 kT | −9.8 % |
| banked 30 degrees | 782.3 kT | 756.6 kT | −3.3 % |
| banked 45 degrees | 388.5 kT | 377.3 kT | −2.9 % |
| approach | 271.7 kT | 265.4 kT | −2.3 % |
| sea | 78.2 kT | 76.7 kT | −1.9 % |

All six of the bench's pictures are byte-identical before and after. The
exact models (`cells_equal_their_model`, `cpoly_equals_its_model`,
`solid_equals_its_model`) pass unchanged. No model test was edited.

### The levers and their gains

The gains are bench kT unless marked as scene figures.

1. **Sub-pixel cull** (world.asm `wd_ground`): below 12.75 m, a polygon
   with `wd_fc` − 4r > 640·h is less than a pixel tall and is dropped
   before its corners. These are the far islands seen as slivers low over
   the sea, about 34 kT each. Gain: take-off −78 to −92 kT (scenes); the
   pictures are unchanged.
2. **Off-view edges** (cells.asm `sd3_off`, reached from a hook in
   `sd2_edge`'s mode 2): an edge whose ends are both right of the view's
   256 px (or both left of 0) sets only its rows' XR to the most (or XL
   to the least). It needs no step and no division, and gives the same
   spans once they are clipped. Gain: take-off −33 kT, climb-out −25 kT.
3. **`sd3_lines` rewritten:** a line's clamped a/b/v by register (C = the
   left, B = the right, E's bits pick a/b/v), with the rare paths out of
   line. That is about 324 T a line, against 375. Gain: −4 to −11 kT.
4. **Banked horizon** (cells.asm `sd_cells`): the column loop's g'k is
   stepped by a DDA from D'0, instead of eight stored D'k and eight
   subtractions. Gain: banked about −10 kT.
5. **Near clip with one division** (world.asm `.cross`): t = num/den
   once (`mx_div32_16`), then (b − a)·t for each coordinate, instead of a
   32-bit division for each. Gain: about −8 kT in the take-off and the
   climb-out.
6. **`wd2_eye` cache:** zf, zr and zu are kept while h and the basis's z
   column are unchanged, and the side cull now uses them. Gain: about
   −5 kT.
7. **Popcount by SWAR** (`sd3_merge`'s three-colour path), instead of a
   nibble table. It frees the 16-byte `sdq_pop` table. Gain: −1 to −3 kT.
8. **Small items:** `sd2_edge` skips the start's multiply and divisions
   when k = 0 (under 1 kT).
   * A division-free step for edges one row tall was dropped because
     the C build's main block was 7 bytes short. The banked bench drew
     749.0 kT with it and 756.6 kT without; that difference also
     includes the cost of lever 2's hook.

**Tried or weighed and not kept:**
* **Edge-mask tables** (lever 1 of the brief): 512 bytes that are not
  free, for about 20 % of the edge-cell time.
* **An unrolled attribute fill:** no gain.
* **A distance ladder for bars and posts:** it changes the picture.
* **Left/right chains in `sd2_edge`** instead of min/max: this changes
  the model, and it is too big for the time box.
* **maths.asm:** shared, so changing it would change other games' timing.

### Why 12.5 fps near the islands is out of reach by tuning

Every object has a fixed cost, however small it is on the screen. These
are the costs per call in the pinned banked view:
* a bar of 2 x 2 px costs 56 kT;
* a post costs 34-40 kT;
* a far shape, a sliver 3 px wide, costs 82 kT;
* the island costs 221 kT;
* the strip costs 131 kT, as a diagonal 2 px wide;
* the banked horizon costs 96 kT.

Where an object's fixed cost goes:
* **The corners:** about 1.8 kT a corner in `wd2_vfar` (6 `mx_mul8s`),
  plus about 1 kT for the projection.
* **The edge set-up:** 3 `mx_div16_8` an edge.
* **The rows and lines:** about 180 T a pixel row for each edge in
  `sd2_edge`, and about 320 T a line in `sd3_lines`. The edge cells come
  on top of these.

The drawing would have to fall to about 210 kT. That is −52 % at take-off
and −72 % banked.

### Left (the redesign this needs)

* **Small objects by a cheap path:** project the centre only, and stamp
  objects of a cell or two (bars, posts, slivers) without the edge
  set-up, the DDA and the line pass.
* **A per-cell-row edge walk** in place of per-pixel-row XL/XR and the
  per-line a/b/v. This means left/right chains for convex polygons, which
  is a change to the exact model.
* **Table multiplies for the corners** (`w3_`'s kernel, §4.11).
* **Edge-mask tables,** once (1)-(3) free the room, or with data moved to
  a bank page.
* **The banked horizon's 96 kT.**
* **The division-free step for edges one row tall,** if 7 bytes turn up
  in the main block.

### Size

* **Mirror** ($DB00, the same bytes in bank 0 and bank 7): 7,348 of
  7,424 bytes, so 76 bytes free, in both builds (119 before).
* **C main block:** $7600-$A1CA, with 54 bytes below WD_VARS ($A200).
* **BASIC main block:** $7600-$A270, with 144 bytes below WD_VARS ($A300).
* **New variables:**
  * `wd_eyek`, WD_VARS+$F0 (5 bytes);
  * `sd_off`, SD_VARS+$6E (2 bytes, free before).

### Tests

These pass:
* kit7 and kit7_flight;
* skerry, with the new lateness assertions;
* skerry_bas: fl_state is equal at every step in asm, C and BASIC. Mean
  update work is C 343.5 kT against BASIC 336.7 kT (−2.00 %).
* flight_tools;
* kit_contracts, kit_c and kit_basic;
* kit1_identity and showcase;
* the goldens of Swarm, Rooms, Gauges, Vector, Cogwhistle, Tricks and
  Glimmerwood 2.

These failed during the pass:
* **Low Orbit and Saltglass** failed on their 48K goldens. They also fail
  with this pass's original three files swapped back in, and neither
  links solid, cells or world. So the cause is outside this pass,
  probably the edits in crates/zxc and crates/zx-pack made at the same
  time (19:57).
* **Tideway** failed to build. It is 302 bytes past $AC00, from the
  Tideway work in progress.

The new ignored tools:
* `skerry_render_bench`;
* `skerry_poly_costs`: costs per call, with SKERRY_BANK, SKERRY_ONE,
  SKERRY_PIN and SKERRY_SHAPES.

The shots before and after, the bench and the comparison strips are in
`tmp/k7-speed/`.

## K18 (2026-12-07): *Glimmerwood 2* in C on the 128K, with a ULAplus build; the 48K, BASIC and Timex left

The showcase is *Glimmerwood* (games/showcase, asm, unchanged) rebuilt
in C on Kit 2: Sprites 2, the K5 front end and the original's assets.
The work had a 3-hour time box. The C version plays by the original's
rules step for step (the shared replay test) and is tear-free on the
128K. It does **not** hold 50 fps: in play it runs at about 38 updates
a second. It does **not** fit a 48K. The numbers are below.

### The spike: 8x2 multicolour under Glimmerwood's load (analytic: no-go on every model)

The band's cost comes from multi.asm's timing. Interrupts are off from
the interrupt to the band's last line: about MC_ENTRY (220) + P +
(8 (MC_ROW + MC_ROWS) - 1) L. Here P is the T-state of the first paper
line (14,336 on the 48K, 14,362 on the 128K and +3, 17,920 on the
Pentagon) and L the line length (224, 228, 224). The game's loop has to
fit in what is left of the frame.

| model | frame | band over the play area (rows 2-23) | one row (row 2) | the asm original's loop: average / worst | verdict |
|---|---:|---:|---:|---:|---|
| 48K | 69,888 | 57.3 kT | 19.7 kT | 41.3 / 56.9 kT | **no-go** |
| 128K | 70,908 | 58.1 kT | 19.8 kT | 44.6 / 63.0 kT | **no-go** |
| +3 | 70,908 | 58.1 kT | 19.8 kT | as the 128K | **no-go** |
| Pentagon | 71,680 | 60.9 kT | 23.1 kT | as the 128K, uncontended | **no-go** |

The band over the play area alone costs as much as the original's worst
loop. Even a single row of band plus the asm original's worst loop
passes the frame on every model (48K: 19.7 + 56.9 = 76.6 kT, against
69.9). The C version's loop is heavier still (below). Two more points:

* The band is not built with Sprites 2. With SPR_EXT the ISR is longer
  and MC_ENTRY moves (K9's leftover).
* A sprite's paint inside the band would be overwritten by the band's
  colours.

So every model uses the original's **designed-for-clash playfield**:

* black paper where things fly;
* creatures take the colour of the light they are in (AND $FF, OR 0);
* Pip owns his cells (AND $38, OR his ink).

This verdict is analytic, from the formula and the measured loops. A
band was not built into the game.

### Glimmerwood 2 (C, 128K)

| File | What |
|---|---|
| games/glimmerwood2/main.c | the game, about 1,450 lines: a function-for-function port of games/showcase's rules (Pip's inertia and hitbox, glow, flare, lanterns and light stamping, the five creatures, dew, dawn, BCD score and extra lives, the order of the random draws), its HUD, the garden intro, the attract mode's pilot, the K5 `kit_fe_game` record |
| games/glimmerwood2/data.asm, mirror.asm, cold.asm | the original's tables (palette, light patterns, flare rings), music and the rarer creatures' frames in main memory; Pip's and the common creatures' frames, the logo text and the glyph planes in the mirror region ($DB00-$FFFF, copied to bank 7); the K5 front end in contended RAM (COLD $65C0) with the original's hi-score table, save code and the recording in bank 0 |
| crates/ferrite-games/src/glimmerwood2.rs | the assets from the original's sources: glyphs, Sprites 2 frames (hotspot top-left, hitbox 11 x 11 = the original's `collide` box), the levels as a C header (ZX0 maps), music without the title tune; the build variants (`project_variant`, `variant_manifest`) |
| crates/ferrite-games/tests/glimmerwood2.rs | the tests below |

**Layout.** The program has one 128K model (`models = ["128k"]`):

* Main memory holds the C code and the Kit from $7600 to $AD80, with 672
  bytes free below the fast blocks at $B020.
* The play step runs in RAM bank 1 (`__bank(1)`, 10.7 KB): `step`,
  `pilot` and `level_setup`, with everything they call. None of it
  draws.
* Every function that draws stays in main memory, because bank 7 (the
  second screen) or bank 0 (the data the sprites are drawn from) must be
  at $C000 while it runs.
* The 128K is double buffered, as Rooms and Swarm are.

**Quirks kept for parity:**

* A dropping spider is harmless and cannot be flared (state ≥ ES_DYING
  in `collide`).
* The bat's vertical direction: the original rotates A after it has
  negated vx. So when the random bit 0 flips vx, vy keeps its sign
  (-vx is even); otherwise bit 1 decides it.

**Measured:**

* **Rules.** The replay test is shared with the asm original. Both play
  the same key script from the same `rnd_seed`, set at `level_start` /
  `level_setup`. Every play step's state must be equal: all six
  entities (position with fractions, velocity, type, state, timer,
  animation), the lanterns, the whole tile map, the light map, glow,
  score, lives, state, timer, flare, the garden and the inputs.
  * 7 runs cover gardens 0, 1, 2, 3, 5, 6 and 7 for 1,050-1,500 steps
    each.
  * Together they include 61 flares, 11 lives lost, a dawn into the next
    garden and three games played to game over.
  * **Every step is equal.**
* **Rate, 128K: about 37.7 updates a second in play, not 50.** The
  attract-mode soak ran 3,000 frames of play.
  * It made 2,262 updates and the screen flipped 2,257 times. So in play
    the game runs at about 75% of the original's speed.
  * The Kit's `overruns` counts 710. It counts an update late only when
    two frames have passed since the last one began, so read the rate
    from `fr_updates`.
  * Overruns follow the number of creatures. Measured at the 864 stage
    (`update_costs`), with 4 alive 26-33% of frames overrun (gardens
    1-7); with 3 alive, 16% in garden 0 and 28-31% in gardens 2 and 6.
  * The intro and dawn frames do not overrun.
  * One update's work, from probes (`update_costs`, 2,246 updates):
    median 89.8 kT, 90th percentile 118.9 kT, minimum 61.0 kT. The
    budget is 70.9 kT. It splits into:
    * the draw (db_begin to db_end): median 51.6 kT, at most 67.9;
    * the step: median 27.6 kT, at most 44.5;
    * the front end before the draw: about 5 kT;
    * fr_begin waiting for the last flip: up to 46 kT, after an update
      that ran late.
  * Profile per frame (`profile_play`):
    * Sprites 2: about 30 kT (blit 9.4, the erase's `bg_lines` 5.7,
      `spr2_place` 4.3, render 2.4, the rest 8).
    * The C logic: about 19 kT (`enemies_update` 3.1, `step` 3.0,
      `light_update` 3.0, `sync_sprites` 2.8, `pip_blocked` 1.6,
      `pilot` 1.6).
    * The ISR and AY music: about 2.5 kT.
  * Optimisations already in, which took the counter from 864 to 710:
    * `next = true`, zxc's M7.1 optimisations, opted in for this game;
    * `absdiff` and `light_at` as macros;
    * `pip_blocked` unrolled;
    * the score digits redrawn only when they change;
    * `spr_image` and `spr_paint` only on a change;
    * the pilot's target search every 8th frame.
* **Tearing, 128K: 0 torn frames in 3,000.** This is `tear_scan` from
  beam48.rs, extended to the 128K (line L at 14,362 + 228 L) and to
  the screen bank being shown.
* **The 48K: does not fit.** `fit_48k` builds it unbanked. The code
  and data end this far past $B020 for each of zxc's levers:

  | variant | over by |
  |---|---:|
  | speed, next off | 10,369 bytes |
  | speed, next on | 10,104 |
  | size, next off | 10,106 |
  | size, next on | 9,843 |
  | speed, next on, `__noinline` on every static function | 9,786 |
  | size, next on, `__noinline` on every static function | 9,530 |

  The other levers, estimated and not built:
  * The levels are already ZX0-packed. The sprites cannot be packed,
    because they are drawn from where they are.
  * Overlaying the front end's cold code (3.3 KB) on play data would
    save 3.3 KB.
  * A 48K layout could move the tables and the low sprites (about 5 KB)
    above $C000 by shrinking the recording, and could drop the AY music
    (1.3 KB).

  Together those would barely make up the 9.5 KB.
  * **What dominates:** the C play logic is about twice the asm. The
    creatures are 2,665 bytes of C against 1,318 of asm
    (enemy_spawn..autopilot). The light is 709 against 345.
  * **The largest functions:** `enemies_update` 1,949 bytes (the five
    creatures inlined), `step` 1,856 (Pip, the flare, dew, collide,
    dawn), `pilot` 745, `light_update` 656, `level_setup` 591,
    `hud_glow` 393, `sync_sprites` 379, `pip_blocked` 312.
* **Robot playtest** (`zx-playtest`, 2 runs of a minute on the 128K,
  every policy): no errors. Two findings are informational only:
  * `rec_state` is read before it is written (the K5 front end);
  * code is rewritten at run time on purpose (the Kit ISR, `scn2`).

### Tests (`crates/ferrite-games/tests/glimmerwood2.rs`, all pass)

* `builds`.
* `plays_on_the_128k`: from the title, Pip moves and a flare burns.
* `title_and_attract_pictures`: goldens in games/glimmerwood2/tests.
* `replay_matches_the_original`: the shared replay test.
* `soak_and_beam_on_the_128k`: 0 torn frames, more than 2,000 flips,
  and overruns held to today's count or fewer (760 at most).
* `glimmerwood2_robot_playtest`.
* `ulaplus_build`: `Variant::Ulaplus`. The `ulaplus` module is added
  and main.c loads a night-garden palette (`VAR_ULAPLUS`).
  * With ULAplus: up_have = 1 and the golden
    `attract-ulaplus-128k.png`.
  * Without it: the picture is byte for byte the plain build's golden
    (the Kit's fallback).

Ignored, as measurements:

* `fifty_fps_on_the_128k`: the 0-overrun target, which fails today;
* `fit_48k`;
* `profile_play`;
* `update_costs`: overruns by garden and creature count.

Unchanged: games/showcase (not a byte touched). The other games' files
were not edited. The one shared edit is `pub mod glimmerwood2;` in
crates/ferrite-games/src/lib.rs.

### Left

* **50 fps on the 128K.** The median update has to lose about 20 kT,
  and the worst about 50. Neither step alone gets there:
  * C logic nearer the asm: the step is a 27.6 kT median, and its asm
    is about half the size.
  * A cheaper Sprites 2 for painted 16 x 16 sprites: about 8 kT each
    all in, about 40 kT a frame for Pip and four creatures.
* **The 48K build.** It is 9.5 KB over at best, and it also needs a
  tear-free order on one screen: BEAMRACE-48K.md is still open for
  Sprites 2.
* **The BASIC version: not started** (it did not fit the time box).
* **The TC2048 8x1 hi-colour build: not started.** The Kit's bg and
  sprites write the standard attribute file. Hi-colour needs them to
  write the per-line attributes at $6000 (a Kit option), so this is
  more than a palette. `Variant::Timex` only writes the define.
* **The multicolour spike as a measured build:** the verdict above is
  analytic only.

## K10 second pass (paused 2026-12-07)

Paused by the user at 20:41 (the time box ran 19:39-22:09). Everything
below builds and passes, so no work in progress is kept outside the
tree. Tideway fits both machines (one image).

### Done

* **Forks** (the high road and the low sands), in games/kit/road.asm
  and in its model zx_gfx::road:
  * Slot byte 7, `fork`, is the other road's offset (units of 4). Bits
    4-7 of a segment's flags are its change a slot.
  * `ROAD_JUMP` records hold an address. A conditional one is taken on
    `road_alt` 1, and the walker's state is kept in `road_fsave`.
    `road_refork(A=alt)` walks the ring again from there.
  * The other road is drawn at cx + fo, cut at this road's outer edge.
    rd_fkr and rd_fkl are patched into rd_row (by rd_patch) only while
    a fork is in view. A pair is skipped when the other road is off
    the row on the same side at both ends.
  * tests/kit10.rs uses random courses with forks and checks them byte
    for byte: 181 reforks, 14,353 fork pairs and 269 ceiling views on
    the 10 courses.
* **Tideway's fork.** After SULE the van takes the road it is nearer to
  (main.c calls road_refork) until the roads are 16 m apart
  (FS_COMMIT). Then they part to 47 m (offset 95) and join before
  VARDE.
  * The high road goes over the ridge (+100, 118 slots). The low sands
    go down to -81 (105 slots) and flood first.
  * The lap is 540 slots on the high road and 527 on the sands.
* **Tunnel ceiling**, equal to the model: ROAD_ROOF 48, ROAD_FACE 88
  and pattern 11 (P_CEIL). kit10.rs checks it.
* **Memory.** road_scale and road_recip are now made at the first
  road_init into `ROAD_LUT` (1,536 bytes, `any`; $5FB8-$65B7 in
  Tideway). That freed the main block, which was 302 bytes over at
  20:05. Room left in Tideway, the same on both machines:
  * main block: BSS ends at $AB59, 167 bytes below ROAD_TAB ($AC00);
  * cold.asm: ends at $7202, 766 bytes below SCN_FADE ($7500);
  * mirror: ends at $F52D, 723 bytes below $F800;
  * ROAD_LUT: 8 bytes before COLD.
* **Rates.** The ground truth is fr_updates against the frames (the
  Kit's overrun counter undercounts), and the soak tests assert on it
  for both machines.
  * 128K: 10.0 updates/s. That is 600 updates in 3,000 frames, none
    lost (the counter says 1 overrun). Update work: median 293 kT,
    90 % 342 kT, most 396 kT (the budget is 354.5 kT). At the forks
    10.0/s; in the tunnel 10.0/s.
  * 48K: 8.3/s at rate 6. That is 497 updates in 2,999 frames (99.4 %),
    15 late, and no torn frames. Rate 7 was not needed.
  * Late updates. The play scene's FE_CAP 3 caps `el`, so main.c's
    detail ladder never saw a late update. Now "late" means that more
    than `rate` frames (kit_frames) have passed since the last update
    began.
  * The ladder drops 2 boundaries after a late update and adds 1 back
    after 12 updates on time. It uses FAR - 2 while a fork is under the
    van or at the far end, and FAR - 6 just after a refork.
* **Sound** (tests/tideway.rs `tideway_sound_in_the_audio_capture`
  checks the emulator's audio capture; nothing is played).
  * 128K, on the AY, written once an update (no frame time):
    * the engine on channel A: period 2015 - spd/16 - spd/32, which is
      55-230 Hz;
    * the effects on the envelope (one decay each), by priority: the
      skid (noise on B), a bump, the post box's chime (C, 1 kHz) and
      the swamping.
    * cold.asm's `tw_ays` writes (register, value) pairs from main.c's
      tables.
  * 48K: beeper blips at the events only (`tw_beep`, a few kT inside
    the update), with no engine drone.
  * Measured: the engine's period goes from 1966 to 1240 at speed;
    audio rms 0.019; mixers 0E, 2E, 3A, 3E and 3F seen. The 48K beeper
    sounds in 10 of 3,000 frames.
* **Course editor**: `Kind::Road`, the graphics studio's
  ui::gfx::road, with ferrite_games::course as its model.
  * Properties: the checks, the segment list, the selected segment's
    fields (length, curve, hill, half width, fork step, object, its
    place and gap, tunnel, centre line), Insert after, Delete, and
    Export (to gen/course.asm).
  * The view:
    * the plan, from the curves' turn, with the other road beside the
      first at a fork;
    * the side profile: both branches, the tunnels and the water line;
    * a live preview drawn by the Kit's own road_ on a flat Z80
      (road_move, road_refork, then project, draw, sky and attrs),
      with its T-states;
    * Next fork / tunnel / post box buttons. A click on the plan or
      the profile picks a slot.
  * games/tideway/gfx/tideway.zxa is made from data.asm (the game
    still builds from data.asm).
  * Tests:
    * `tideway_course_round_trips_byte_exact`: data.asm's bytes go to
      the model, its lines (through the asset text format) and the asm
      export, and back, byte for byte. It also checks the built game's
      bytes at `course`, and that an edit changes bytes 1 and 4 only.
    * `tideway_course_file_is_current` (TIDEWAY_GEN=1 rewrites it).
    * the app's `ui::gfx::road::tests`.
  * Screenshots are in docs/studio/ux/road/ (all looked at):
    * wide (1600 x 1000): road-course-wide, -fork-wide (the twins),
      -sands-wide, -tunnel-wide and -export-wide;
    * narrow (760 x 900): road-course-narrow, -props-narrow and
      -sands-narrow;
    * the scripts: scripts/run-road.sh, road-wide.txt and
      road-narrow.txt.
* **A road_init fix.** road_init now puts rd_row back in its plain
  form (rd_patch with 0). A game that ended at a fork left the patched
  form while rd_fk was zeroed.
* **Goldens.** Tideway's start-128k.png, play-128k.png and play-48k.png
  were re-blessed after looking at them (the course and the timing
  changed). Every other game's golden is unchanged.
* **Green:** kit_contracts (21), kit_c, kit_basic, kit1_identity,
  showcase (17), kit10, flight_tools, zx-assets, tideway (10).
* **Shared files** (small additive edits):
  * zx-assets `model.rs`: `Kind::Road`;
  * ferrite-games `lib.rs`: `pub mod course`;
  * ui/gfx `mod.rs`: `pub mod road` and the plug-in's registration;
  * `kit_contracts.rs`: rd_fkr and rd_fkl excepted; ROAD_LUT in
    build_kit10.
* **Compiler gaps:** none found in this pass.

### Left

* **BASIC games/tideway-bas with replay parity (R9): not started.** It
  needs a line-for-line main.bas, as skerry-bas has. BASIC code is
  larger and the main block has 167 bytes left, so first move the
  tables or the panel code to cold or mirror.
* The editor's `make_scaled` strip view. Golden laps over a whole lap.
* **Tunnel visuals:**
  * TOP_SKY rows 24-63 stay cyan above the roof;
  * the mouth's sides are not clipped;
  * Tideway's P_CEIL looks like the sea's pattern.
* **The plan** is drawn from the curves' turn, because a pseudo-3D
  course is not a map. The second branch is drawn offset from the
  first (x3), not by its own curves.

## Signed 16-by-8 multiply for world coordinates (2026-12-09)

The default `mx_mul16s8` uses the low seven bits of the signed
factor in the existing unsigned multiply, then applies the two sign
corrections. A zero or −128 factor skips the shift-and-add body. The
result is still the signed product shifted right seven bits, rounded
down and wrapped to 16 bits. The routine occupies 26 bytes (formerly
49) and uses up to 2 stack bytes (formerly 4). It clobbers AF and BC
and returns the result in HL.

All 16,777,216 input pairs ran on an uncontended Z80 with exact results
and DE, IX and IY preserved. The complete cost range fell from 381–528
to 97–418 T-states. The mean over equally weighted inputs fell from
456.012 to 358.891 T-states.

Ferrite's 48K unit runner measured these calls in the Kit 7 flight test
program. The runway cases check along, across and whether the plane is
on the strip. The eye cases check all three transformed camera offsets.

| Kit call and input | Before (T) | After (T) |
|---|---:|---:|
| `wd_runway`, headings 0 / 64 / 32 | 2,580 / 2,623 / 2,701 | 1,860 / 1,903 / 2,393 |
| `wd2_eye`, level, height 240 quarter-metres | 1,842 | 1,028 |
| `wd2_eye`, tilted, heights 385 / 800 quarter-metres | 1,847 / 1,860 | 1,528 / 1,567 |

Across 92,928 uncontended runway calls covering all headings, the
observed range was 1,602–2,517 T. With the sine table built by
`mx_init`, the four multiplies take 872–1,600 T across all headings
and coordinate signs. The eight exits add 728–917 T, giving a
conservative contract of 1,600–2,517 T. The previous implementation
measured 2,408–2,939 T over the same inputs, outside its old advertised
range of 1,800–2,200 T.

Local replay commands, paired 48K outputs and exhaustive checks are in
`tmp/studio-ai-rgwFbx/perf-evidence/kit/README.md`.
