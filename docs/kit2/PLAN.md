# Ferrite Game Kit 2: plan

Status: **draft for review**. There is no Kit 2 code yet, and this plan changes no existing file.

Written 2026-12-06 from these sources:

* `games/kit` (Kit 1)
* `games/showcase` (Glimmerwood)
* `/root/ferrite-games/flight-sim` (Ferrite Flight; read only)
* `docs/compilers/DESIGN.md` §0, 4, 9 and 10
* the crates `zx`, `zx-gfx`, `zx-pack`, `zx-music`, `zx-unit` and `ferrite-ai`
* public documentation (see References)

Facts about the emulator were checked in its code and in four small experiments run in a scratch directory (§6.3).

## 1. Summary

**What Kit 2 is.** Kit 1 is a 50 fps engine for 16x16 sprites over a glyph tile map. Kit 2 grows it into a library for the two kinds of game the studio has already produced:

* arcade games, like Glimmerwood;
* 3D and flight games, like Ferrite Flight.

Both of those games had to write a lot themselves. Glimmerwood wrote collision, motion, entities, scenes, menus and hi-scores. Ferrite Flight wrote fixed-point maths, trigonometry, projection, clipping, fills, its own frame pacing and its own paging. Kit 2 turns that work into about fifteen modules, built the Kit 1 way:

* plain z80-asm;
* configured with EQUs;
* page-aligned tables in uncontended RAM;
* 48K first, with 128K extras.

Every routine carries a `;@` contract (DESIGN §4), has zx-unit tests and a `max_cost`, and gets `kit_`-prefixed C and BASIC bindings from the M4 generator. Kit 1 keeps its behaviour, and Glimmerwood and the Kit demo stay the regression gate.

**Top picks**

| Side | Picks |
|---|---|
| Both | **Fixed-point maths:** table multiply, divide, sqrt, sin/cos, atan2. **Pixel graphics:** plot, line, circle, spans, clipping, XOR. **Frame module:** 25/16.7 fps loops with the flip in the interrupt, paging that never loses an interrupt, model detection. **Banked resources:** with run-time ZX0. |
| Flight / 3D | **Elite-style wireframe engine:** object format, matrices from angles, back-face culling, near and 2D clipping, double-buffered clear-and-draw. Then **solid extras taken from Ferrite Flight:** horizon fill, convex polygons, dials. |
| Arcade | **Sprites 2:** clipping, sizes 8-32, flipping, animation, XOR bullets and particles. **Collision:** box, tile, pixel, attribute. **Actors and movement.** **Meta-tile maps:** ZX0 rooms and flick-screen. **Game framework:** scenes, menus, hi-scores, saving. **Scrolling.** |
| Isometric | Filmation-style rooms as a **spike followed by a go/no-go decision**. |
| Old tricks | Most are already Kit internals: stack blits, aligned tables, the IM 2 table, contention-aware placement, the 128K screen flip. Worth optional add-ons: an 8x2 multicolour band, 2-channel beeper music for 48K titles, AY envelope bass, AY detection on a 48K, the Kempston mouse and a ULAplus palette. Everything else is demo-only or skipped (§6). |

**A Kit 1 bug found while writing this plan.** `page_c000` disables interrupts for about 50 T. In the emulator it lost the frame interrupt whenever it was called 97-121 T before the interrupt (§6.3, experiment E4). The same code without the DI never lost one. Ferrite Flight had already avoided this by writing its own paging. *Fixed in Kit 1 on 2026-12-06 (decision 6): see below.*

**Milestones** (relative sizes as in DESIGN §9, smallest = 2)

| K | Contents | Size |
|---|---|---|
| K1 | Foundations: maths, pixel graphics, frame/paging/model detection, module selection and layout | 3 |
| K2 | Wireframe 3D and the object import tool | 4 |
| K2.5 | 3D speed: raw engine tuning, then per-object update rates | 3 |
| K2.6 | (deferred) 3D speed, round 3: dirty-band clear, stars every other update (cached lines rotated by the camera's roll: folded into K7, 2026-12-07) | 2 |
| K3 | Arcade core: sprites 2, animation, collision, actors | 3 |
| K4 | Maps and rooms: meta-tiles, ZX0 rooms in 128K banks, room editor, platform physics | 5 |
| K5 | Game framework: scenes, menus, hi-scores, saving (tape, DivMMC, TR-DOS; +3DOS optional), attract replay, Fuller joystick | 2-3 |
| K6 | Scrolling (horizontal and vertical), camera, bullet patterns | 5 |
| K7 | Flight simulation from scratch: research (done), module, tools, *Skerry Post* in BASIC and C. **Core done 2026-12-07** (PROGRESS.md, K7): spikes S1-S3, `sd_`/`cells`/`wd_`/`fl_`/`pn_`, *Skerry Post* in C (128K, 12.5 fps with overruns near islands). **Third pass 2026-12-07** (PROGRESS.md, "K7 third pass"): *Skerry Post* in BASIC (games/skerry-bas, same assets and modules; mean update work 1.8 % under C's), the replay parity test (equal `fl_state` every step in asm, C and BASIC), and the four studio editors (world, aircraft tuner, flight recorder, panel layout). Left: the editors' extras (convex splitting, height painting, 3D preview, the panel's sources and sweep, the AI designer tools), S4-S8, the view's cost targets (S9 ran in the second pass: 48K no-go) | 8 |
| K8 | Isometric: spike (2), then the full module (3). **Done 2026-12-07** (PROGRESS.md, K8: go for 6 figure-size movers at 12.5 fps on the 48K; *Cogwhistle*; leftovers listed there) | 5 |
| K9 | Trick add-ons: multicolour, ULAplus palette, Kempston mouse, TurboSound 6-voice player, Specdrum/Covox digital drums, turbo-CPU guard (the 2-channel beeper `b2_` and `snd_ay48` done early, 2026-12-07). **Done 2026-12-07** (PROGRESS.md, K9; leftovers listed there) | 3-4 |
| K10 | 2.5D road racing (research done, ROAD.md): spikes, `road_`, `rsp_` scaled sprites, course editor; *Tideway* in C and BASIC. **Core done 2026-12-07** (PROGRESS.md, K10): spikes R1-R9 measured (no-go for 25/16.7; go at 10 updates/s on the 128K, the classics' level; the 48K copy shows no torn frames), `road_` with `zx_gfx::road`, `rsp_draw` with `make_scaled`, *Tideway* in C, one tape: 128K 10 updates/s with none late, steering 5-9 frames; 48K 8.1/s with no torn frames, 8-13 frames. **Second pass (paused 2026-12-07; PROGRESS.md, "K10 second pass"):** forks (ROAD_JUMP, `road_refork`, the twin road) and the tunnel ceiling, both equal to the model; Tideway's high road and low sands; AY sound on the 128K and beeper blips on the 48K; the course editor (`Kind::Road`, a live preview by `road_` on a Z80, a byte-exact export). Tideway: 128K 10.0/s with no update lost, 48K 8.3/s; 167 bytes left in the main block. Left: BASIC and parity, the `make_scaled` strip view, whole-lap goldens, the tunnel's sky rows, a faster row engine | 6 |
| K11 | Genre pack: maze chase, bat-and-ball, puzzles (falling blocks, match-3, push/slide with undo) | 3 |
| K12 | Genre pack: top-down city and driving | 5 |
| K13 | Genre pack: text and graphic adventures | 4 |
| K14 | Genre pack: RPG | 5 |
| K15 | Genre pack: sports | 3 |
| K16 | Genre pack: beat-'em-up | 3 |
| K17 | Genre pack: strategy | 4 |
| K18 | Showcase: *Glimmerwood 2* in C and in BASIC on Kit 2, with the colour tricks | 4 |

Kit 2 starts once M1 is accepted, because M1 is converting the Kit 1 headers now. K1 runs alongside M4 (§8).

## 2. Kit 1 inventory and gaps

**What Kit 1 has.** About 3,300 lines of Z80 in seven files.

| File | What it has |
|---|---|
| core | 48K/128K detection, IM 2, `frame_sync`, paging, a double buffer flipped after `frame_sync` |
| screen | glyph planes, text, numbers |
| bg | tile map, attributes, change queue, restores |
| sprites | masked, pre-shifted 16x16 sprites; 2-8 slots; owner maps; about 5 kT per moving sprite |
| input | keys, Kempston, Sinclair, cursor |
| sound | beeper effects in idle time, AY effects and music, external player hook |
| util | xorshift, BCD, memset, mul8 |

Its README lists these limits:

* sprites are 16x16 and unclipped;
* no scrolling and no multicolour;
* zx-pack fills no 128K banks;
* no pitch slides or hardware envelopes;
* the timings ignore contention.

**What Glimmerwood had to build itself** (5,133 lines of game asm).

| Need | Where | Generic? |
|---|---|---|
| Box collision (\|dx\|,\|dy\| < 11) | `game.asm` `collide`, `touch` | yes |
| Tile collision with a per-glyph flag page | `pip_blocked`, `solid_at`, `cell_glyph`, `glyph_flags` | yes |
| Sub-pixel motion (1/32 px), friction, clamping | `add_vel`, `friction`, `clampv` | yes |
| Entities in the sprite slots' `S_USER`, per-type update, steering, bounce | `enemies.asm` `steer`, `move_ent`, `move_ent_bounce`; `sync_sprites` | yes |
| Scenes: title, demo, game, game over; pause | `game.asm`, `title.asm` | yes |
| Menus, control choice, key redefinition | `title.asm` `menu_keys`, `redefine` | yes |
| Hi-score table and initials entry (not saved) | `hiscore.asm` (315 lines) | yes |
| HUD digit redraw | `hud.asm` | partly |
| ZX0 level loading | `dzx0` from zx-pack | yes |
| Path-finding (BFS) in idle time | `path.asm` (505 lines) | yes (optional) |
| Light maps, flare ring, title fireflies | `light.asm`, `title.asm` | game-specific |

**What Ferrite Flight had to build itself** (6,583 lines; it uses only Kit core, screen, input and util).

* **Maths** (`math.asm`):
  * `mulu16`, about 300-700 T;
  * s1.14 multiplies;
  * `divu32`, about 2.4 kT;
  * `sin16` (about 130 T) on a 1024-entry table built at start-up by a Taylor series;
  * a camera basis from heading, pitch and roll by product-to-sum.
* **3D** (`world.asm`): 32-bit relative positions, a bounding-sphere cull, a near-plane clip at 2 m, and projection through an 8-step divide (400-500 T).
* **Raster** (`render.asm`, `world.asm`):
  * a horizon fill through 16 generated PUSH routines (40-51 kT for 256x128);
  * convex quads scan-converted into two edge tables and filled as spans.
* **Instruments** (`panel.asm`):
  * needles drawn at about 700 T plus 250 T a pixel, so "the dials ... were dropped for CPU time";
  * atan from a 65-byte table;
  * distance approximated as max + 3/8 min.
* **Frame pacing** (`main.asm`), all its own:
  * the flip in the ISR (Kit 1 flips only after `frame_sync`, which fits 50 fps loops);
  * `frame_cap` and adaptive detail for 25 fps;
  * paging with no DI.
* **Sound:** an AY engine-sound driver, and PT3 played in the ISR on its own stack.

**Gaps Kit 2 closes**

| Area | Gaps |
|---|---|
| Both sides | fixed-point maths and trig; pixel graphics; variable frame rate with the flip in the ISR; paging that never loses an interrupt; banked data with run-time ZX0; model and timing detection |
| Arcade | clipped, flipped, animated sprites of several sizes; collision; actors; meta-tile rooms; scrolling; scenes, menus, hi-scores and saving |
| 3D | transforms, projection, clipping, wireframe objects, polygons, horizon |
| Tooling | room and map editor, animation editor, 3D model import, zx-pack bank blocks, a layout tool for aligned tables |

## 3. Principles

1. **48K first.** Every module runs on a 48K unless it is marked 128K-only. 128K extras are the double buffer, banks, AY and more rooms. A game picks rates per machine; for example, wireframe runs at 25 fps on the 128K and 12.5-16.7 fps on the 48K.
2. **Budgets are part of the API.**
   * Every routine has a `;@ cost` (uncontended T-states) and a zx-unit test with `max_cost`.
   * Every module has a cost table in its README section, for example "a 12-vertex, 18-edge object ≈ N kT".
   * Targets in this plan are estimates until K-milestone measurements replace them.
3. **Contracts and the ABI.**
   * New routines put their arguments where the default ABI expects them (first A or HL, second E or DE, third C or BC), so C calls need no shuffling.
   * Routines with more arguments take a pointer to a record (for example `gx_line_clip(HL=&line)`).
   * Callbacks (actor handlers, menu actions) receive their object in IX *and* HL, so that a C function `void f(kit_actor *a)` works under the default ABI.
   * Records the game touches (actors, rooms, 3D instances) are described by `;@ struct` / `;@ field` lines, a proposed extension (question 7), so `kit.h` and `kit.bas` get typed structs.
4. **Memory map.**
   * Hot code, variables and tables go in $8000-$BFFF.
   * On the 128K, anything used while drawing goes below $C000 or in the mirror (as in Kit 1).
   * Banked data is only ever decompressed or copied into uncontended RAM, never read in hot loops. No bank is uncontended on both the 128K and the +2A/+3 except 0 and 2.
   * Tables are page-aligned so that one `LD L,A` indexes them.
   * Each module declares its variable block and tables. A layout step places them (§5) instead of the game juggling EQUs by hand.
5. **Configurable, and only what you use.**
   * One file per module (`include` granularity).
   * `IFDEF` feature switches inside modules (for example `W3_ERASE`, `SPR_EXT`).
   * Tables can be generated at start-up (no tape space; Ferrite Flight's approach) or assembled as data (faster start), chosen by EQU.
   * The manifest's `[kit]` section lists the modules.
6. **Interrupt safety.**
   * No DI window may be longer than the interrupt pulse (32 T, or 36 T on the 128K) unless it runs at a known beam position. E4 shows what happens otherwise.
   * POP-reading blits run only in a known window.
   * PUSH fills write downwards, so an interrupt's pushes land on bytes not yet drawn (Ferrite Flight's rule).
   * Paging uses an interrupt-safe protocol: compose the value, OUT it, and redo it if `frames` changed meanwhile.
7. **Determinism.** No R-register randomness and no machine-dependent logic in game state. Replays and tests depend on it (Glimmerwood's scripted replay test).
8. **Easy for the AI.**
   * Uniform module prefixes and complete contracts.
   * A worked example in each module header.
   * A test file per module copied into projects.
   * Genre templates that already run (§5).
   * Assembly-time `ASSERT`s for alignment and ranges, so mistakes fail the build rather than the game.
9. **Kit 1 stays bit-identical.** New behaviour lives behind new EQUs. Any change to Kit 1 code alters Glimmerwood's release tapes, so `release_tapes_match_the_sources` needs a re-bless (`FERRITE_BLESS=1`), and that is a reviewed decision (question 6).

## 4. Modules

New files go in `games/kit/`: one Kit, one include path, one set of contracts. Prefixes avoid Kit 1's names and the C library (bindings add `kit_`). Code sizes are estimates.

| File | Prefix | What | Machines | Code | Tables / RAM |
|---|---|---|---|---|---|
| `maths.asm` | `mx_` | fixed point, mul/div, sqrt, trig, atan2 | all | ~1 KB | 0.5-2.5 KB, by option |
| `pixel.asm` | `gx_` | plot, line, circle, spans, clipping, view clear/copy | all | ~1.8 KB | 0.6 KB |
| `frame.asm` | `fr_` | variable rate, ISR flip, safe paging, model detection | all | ~0.4 KB | 16 B |
| `bank.asm` | `bk_` | resources, bank copy, ZX0 from banks, far call | all (48K: no banks) | ~0.3 KB | resource table |
| `wire.asm` | `w3_` | 3D transforms, projection, wireframe objects, stars | all | ~2 KB | instances 32 B each |
| `solid.asm` | `sd_` | horizon fill, convex polygons, dials | all (best on 128K) | ~2 KB | 2-3 KB |
| `sprites2.asm` | `spr_`, `anim_`, `pt_` | clipping, sizes, flip, animation, XOR objects, particles | all | ~2 KB | 256 B mirror table |
| `collide.asm` | `col_` | box, tile, pixel, attribute, movement against tiles | all | ~0.7 KB | flags page |
| `actor.asm` | `act_` | actor table, dispatch, motion, steering | all | ~1 KB | 32 B per actor |
| `map.asm` | `map_`, `room_` | meta-tiles, rooms, exits, spawns, tile animation | all | ~1.2 KB | room buffer |
| `scroll.asm` | `scl_` | char, pixel, vertical and strip scrolling | all | ~1.5 KB | strip buffers |
| `scene.asm`, `ui.asm` | `scn_`, `ui_`, `hs_`, `rec_` | scenes, menus, redefine keys, hi-scores, replay | all | ~2 KB | |
| `save.asm` | `sav_` | tape, esxDOS (DivMMC) and +3DOS saves | all | ~0.4 KB | |
| `iso.asm` | `iso_` | isometric rooms, depth sort, dirty rectangles | all | ~2.5 KB | buffer 4-6 KB |
| `multi.asm`, `beep2.asm`, ... | `mc_`, `b2_`, `ms_` | add-ons (§4.13) | per add-on | | |

### 4.1 Maths (`mx_`)

**Formats**

| Format | Meaning |
|---|---|
| `fx88` | s8.8 in 16 bits: positions and velocities |
| `fx14` | s1.14: unit vectors and sines, as in Ferrite Flight |
| `ang` | u8, 256 = one turn |
| `ang16` | u16 |

**Tables** (page-aligned, each optional)

| Table | Size | Purpose |
|---|---|---|
| QSQ | 1 KB | quarter squares: a·b = f(a+b) − f(a−b) |
| SIN8 | 320 B | s0.7, sine and cosine overlapping |
| SIN14 | 512 B | s1.14 |
| LOG / ATAN | 2 × 256 B | atan2 and approximate division by log difference |
| RECIP | 512 B | 1/z for projection |

| Routine (contract sketch) | Target |
|---|---|
| `mx_mul8s(A=a:i8, E=b:i8) -> HL:i16`, `mx_mul8u` | ~80 T (Kit 1 `mul8`: a shift loop) |
| `mx_mul16s8(HL=a:i16, E=b:i8) -> HL:i16` (result >> 7, for s0.7 matrices) | ~170 T |
| `mx_mul16(HL, DE) -> DEHL:u32`; `mx_mulfx(HL, DE) -> HL:fx88` | ~300 T |
| `mx_div16_8(HL=n, E=d) -> HL=q, A=r` (unrolled) | ~350 T |
| `mx_div32_16(DEHL, BC) -> DEHL` | ~1.6 kT (Flight: 2.4 kT) |
| `mx_recip(HL=z) -> HL` (normalise + table) | ~150 T |
| `mx_sqrt16(HL) -> A`, `mx_sqrt32(DEHL) -> HL` | ~450 T / ~1.4 kT |
| `mx_sin(A=ang) -> A:i8`, `mx_cos`, `mx_sin14(A) -> HL:fx14` | 25 / 25 / 45 T |
| `mx_sin16(HL=ang16) -> HL:fx14` (interpolated) | ~150 T |
| `mx_atan2(A=dx:i8, E=dy:i8) -> A:ang`; `mx_atan2_16(HL, DE) -> A` | ~200 T / ~400 T |
| `mx_dist(A=dx, E=dy) -> A` (max + 3/8 min); `mx_dist16` | ~60 T / ~120 T |
| `mx_init` | builds the selected tables, ~1-3 frames |

**Tests.** zx-unit cases with `max_cost`, plus **exhaustive** Rust tests through `zx_unit::call`:

* every input pair of each 8-bit routine;
* 100k random inputs for 16- and 32-bit routines;

all compared with Rust reference functions. Results must be exact, or within a stated error (atan2 ±1, sin ±1 LSB).

### 4.2 Pixel graphics (`gx_`)

**Target.** `scr_hi` (Kit 1), or any $20-aligned buffer in screen layout. A 4 KB 256x128 view at $A000 is used by 48K wireframe and iso. Row tables are 2 × 192 B.

| Routine | Target |
|---|---|
| `gx_plot(A=x, E=y)`, `gx_xplot`, `gx_unplot`, `gx_point -> NZ` | ~70 T |
| `gx_line(HL=p0, DE=p1)` (packed x,y bytes; mode OR/XOR/clear patched in) | 300 T + ~40 T/px (Flight needle: 250 T/px) |
| `gx_line_clip(HL=&{x0,y0,x1,y1:i16})`, Cohen-Sutherland against `gx_view` | +~400 T when clipping |
| `gx_hline(A=x0, E=x1, C=y)` (pattern byte), `gx_vline`, `gx_rect`, `gx_fill_rect` | 100 T + ~12 T/byte |
| `gx_circle(A=cx, E=cy, C=r)` (midpoint), `gx_disc` | ~70 T/px |
| `gx_clear_view` (PUSH, downwards, interrupt-safe) | 5.5 T/byte (4 KB ≈ 23 kT) |
| `gx_copy_view` (buffer to screen, LDI chain; no DI) | 16 T/byte (4 KB ≈ 66 kT) |
| `gx_flood(A=x, E=y)` (scanline fill, optional) | slow; titles only |

**Demo:** *Gauges*. Four analogue dials, an artificial horizon and line art, at 50 fps on 48K and 128K: the dials Ferrite Flight could not afford.

### 4.3 Frame (`fr_`)

* `fr_update(A=max) -> A=elapsed`: waits until at least one frame has passed since the last update, caps at `max`, and returns the elapsed frames so physics runs in true time (Flight's `frame_cap`). Counts overruns like `frame_sync`.
* ISR flip (`FR_ISR_FLIP`): `db_end` requests the flip and the ISR performs it at the next interrupt. Needed below 50 fps.
* `fr_page(A=bank)`: no DI. It composes the value from `bank_port` and OUTs it, then repeats if `frames` changed (an ISR flip ran in between). The ISR only ever writes $7FFD from `bank_port`.
* `fr_detect -> A`: 0 = 48K, 1 = 128K/+2, 2 = +2A/+3, 3 = Pentagon, 4 = TC2048. It measures the frame length between two interrupts and probes the gate array. Costs about 2 frames at start. Needed by beam-timed add-ons and for picking rates.
* `fr_spare -> HL`: idle spins at the last wait, for adaptive detail (Flight's `adapt_detail`).

**K1 addition (decided by the user, 2026-12-06): a multi-rate task
scheduler** (`sched.asm`, `fr_` prefix, an optional module that `uses
frame`). Built in K1; games/kit/README.md, *Task scheduler*, documents it.

* A task table (`;@ struct fr_task`: routine `fn<task_fn>`, period,
  count, flags, last run, overrun count, T-state budget for the tools),
  `FR_TASKS` entries (default 8). `fr_task_add(HL=routine, E=period,
  C=phase)`; `fr_tasks(A=elapsed)` once per main-loop update.
* A task is due when (frames since it was added + phase) is a multiple
  of its period; staggered phases spread the work (Gauges: four dials,
  period 4, phases 0-3, one dial a frame).
* Catch-up: a due task runs once with all the elapsed frames (A = the
  frames since its last run), never twice.
* Overruns per task: the task during which the next update's deadline
  passed is counted (saturating byte); one that starts late is not.
* Skip unchanged: `fr_dirty` keeps one shadow per screen and says
  whether the screen being drawn shows something else.
* 128K double buffering: a task with `FT_BOTH` (default) that ran runs
  again on the next update with A = 0, so the slow tasks reach both
  screens; period-1 tasks do anyway.
* Who runs when: ISR = 50 Hz (frames, sound, the flip); tasks = main-loop
  work at their rates; idle = `fr_spare`. An idle-time chunk queue was
  not cheap enough to add now: noted for later.
* Call ABI: the default zxc ABI, A = elapsed, `;@ callback task_fn(A=
  elapsed:u8)` with `clobbers all` (fr_tasks keeps its own IX); the
  patched call site is `;@ patch fr_tasks.call -> task_fn`. M4's
  `kit_c.rs` runs C functions as tasks.

### 4.4 Banks and resources (`bk_`)

* `bk_load(A=res_id)`: looks up the resource table (bank, address, packed?, destination) and either copies or decompresses.
* `bk_copy(A=bank, HL, DE, BC)`.
* `bk_unzx0(A=bank, HL=src, DE=dst)`: source at $C000 in the bank, destination below $C000. About 75 T/byte (zx-pack's measured average); a 176-byte room is about 13 kT.
* `bk_call(A=bank, HL=routine)`: a far call for cold code at $C000, ahead of the compiler's M8 far calls.
* On a 48K the same API works with everything in main RAM (the bank is ignored).

**Needs a zx-pack feature:** bank blocks and a generated resource table. Today blocks only go into the 64K visible at load time ("Not done: no 128K paging"). This is the zx-pack part of DESIGN's M8, brought forward into K4.

### 4.5 3D and wireframe (`w3_`)

**Object format** (generated by the tools, §5):

```
header  nverts, nfaces, nedges, shift (vertex scale), radius (bounding sphere), flags
verts   nverts x (x, y, z) i8
faces   nfaces x (nx, ny, nz) i8 normal (s0.7), vertex index of a point on the face
edges   nedges x (v0, v1, f0, f1) u8      ; f = $FF: always drawn
```

**Instances** are 32 bytes: object pointer, position i16 ×3, orientation matrix s0.7 ×9, flags and a user byte. Limits are 32 vertices, 24 faces and 64 edges per object, and 8 instances (by EQU).

**Pipeline** (`w3_draw(IX=instance) -> NZ drawn`):

1. Bounding-sphere cull against the view frustum (compare |x|, |y| with z).
2. Transform the camera into object space: one transposed 3x3 times a vector, so faces are tested without transforming normals.
3. Back-face culling: a face is visible if n·(cam − p) > 0, 3 multiplies per face. An edge is drawn if either of its faces is visible. That is exact hidden-line removal for convex objects (Elite's method).
4. Transform and project only the vertices the visible edges use: 9 × `mx_mul8s`, plus `mx_recip` and multiplies.
5. Clip each edge against the near plane in 3D, then `gx_line_clip`.

**Erasing**, selected by `W3_ERASE`:

| Mode | How |
|---|---|
| `CLEAR` | double buffer on the 128K, `gx_clear_view` |
| `REDRAW` | keep each buffer's projected edge list and redraw it in clear mode; cheaper with few edges |
| `XOR` | 48K, flickers |
| `SHADOW` | 48K: draw into a 4 KB buffer, then `gx_copy_view` |

**Other routines:**

* `w3_matrix(A=yaw, E=pitch, C=roll, HL=dst)`: about 2 kT.
* `w3_turn(IX, A=axis, E=angle)`: incremental rotation, with `w3_orthonormalise` every N frames, as Elite keeps its ship matrices.
* `w3_camera(HL=&pos, DE=&matrix)`.
* `w3_project(HL=&xyz) -> B, C`.
* `w3_stars`: perspective starfield, about 300 T a star.

**Targets** (to be measured):

* about 1.1 kT a vertex, 0.3 kT a face, 0.4 kT an edge plus 40 T a pixel;
* a 12-vertex, 18-edge ship is about 35-45 kT;
* 128K: 3 ships, stars and a clear at 25 fps;
* 48K (`SHADOW`, 256x128): 1-2 ships at 12.5-16.7 fps.

No published frame rates were found for Spectrum Elite or its peers (§6), so these targets are ours.

**Demo:** *Vector*. Fly among rotating ships with a starfield and an Elite-style scanner.

### 4.6 Flight simulation (`fl_`, `sd_`), designed from scratch

**Changed by the user (2026-12-06):** Ferrite Flight's routines are *not*
ported. They were written for one game and may not be good enough for a
generic capability. K7 starts with research into what flight simulators
need, designs the module from that, and proves it with a **new, original
flight simulator written with the Kit in BASIC and in C**. Ferrite Flight
(`/root/ferrite-games/flight-sim`, the user's own game, read-only) stays a
useful reference for measured costs, nothing more.

**1. Research: done (2026-12-07), `docs/kit2/FLIGHT.md`.** It measured the classics (1.7-11.8 updates a second; ATF the fastest) and Ferrite Flight's costs, and designs the module, the spikes and the game. It covered:

* The classic Spectrum and 8-bit flight and combat simulators: what each
  drew (horizon, ground detail, objects, cockpit, HUD), at what frame rate,
  on which model, and the methods that are publicly documented (articles,
  interviews, disassembly write-ups). Methods only: no code or assets are
  taken from any game.
* What makes a flight sim feel right on small hardware: a sense of speed
  and height (ground texture, objects, shadows), readable instruments,
  responsive controls, a flight model simple enough to run but honest
  about stalls, energy and landing.
* What a generic module must cover so other games can use it: fixed-wing
  and rotary flight, gliders, space/vehicle reuse where it costs nothing.

**2. The module (decided 2026-12-07; details in FLIGHT.md §4):** four
files, `sd_` (solid.asm: horizon with ground bands, polygons, runway,
dots, shadow), `wd_` (world.asm: sectors, airfields, objects, terrain,
banked on the 128K), `fl_` (flight.asm: a fixed 1/25 s step, attitude
control on keys, stall, energy, landing judgement) and `pn_` (panel.asm:
needles, tapes, HUD, map), plus `W3_FILL` in wire.asm. K2.6's roll
rotation of cached projections is folded in. Spikes S1-S9 (FLIGHT.md
§4.10) run first: horizon under 15 kT in cruise, runway close-up at most
30 kT (Ferrite Flight: 72), flight step at most 8 kT, 48K drawing behind
the beam, and whether a reduced 48K build fits.

**3. The game (user, 2026-12-07): *Skerry Post*** (working title, FLIGHT.md
§5.1): island mail by bush plane across twelve islands, with tidal beach
strips, short hilltop strips, a mail bag dropped in a low pass at a
lighthouse, cargo weight against fuel, wind read from the sea, and a
landing score that gives its reason. Written twice, in C and in BASIC, on
the same assets; the two play the same within a few per cent. Tools: a
world editor, a panel layout tool, an aircraft tuner and a flight
recorder view in the studio.

### 4.7 Sprites 2 (`spr_`, `anim_`, `pt_`)

Built behind `SPR_EXT`. With it off, the Kit 1 render path assembles byte-identical.

* **Clipping.** `spr_set16(A=slot, HL=x:i16, DE=y:i16)` stores a clip descriptor. The blit is entered part-way down for top and bottom clips, as `spr_unblit` already does, and skips byte columns at the side edges. Cost is unchanged when inside the screen and about +150 T when clipped.
* **Sizes.** A frame header gives width 1-4 bytes after shifting and height 1-32 lines, covering 8x8 up to 32x32. Cost scales with the bytes: 16x16 is 2.7 kT (measured, Kit 1); 32x32 is about 9 kT.
* **Flipping.**
  * By default, mirrored copies are made at build time (zx-gfx `flip_h`).
  * Optionally, mirroring at run time through a 256 B page-aligned mirror table. Mirroring pre-shift *s* byte by byte gives the mirrored sprite at shift 8−*s*, one byte along, so the existing copies serve both directions. Costs about +0.8 kT per 16x16 and halves the memory.
* **Animation.**
  * `anim_set(IX=slot, HL=anim)` and `anim_step(IX)`, about 60 T a frame.
  * An animation is a list of (frame, duration) followed by loop, stop, goto or event.
  * Hotspots and hitboxes per frame come from the editor.
* **Cheap objects.**
  * `spr_xor8`: 8x8 XOR bullets, erased by redrawing, about 400 T a pair.
  * `pt_`: up to 32 one-pixel XOR particles with velocities, about 150 T each.
* **Colour.** Unchanged from Kit 1 (`S_AND`, `S_OR`, owner maps).
* **Later needs (K10, ROAD.md):** scaled road objects need frame heights up to 64 rows and widths up to 48 px (through the run-time shift or spans). K3's 8-32 px frames stay the base; its frame header and blit must not rule these out.

**Demo:** *Swarm*, the formation shooter (§7).

### 4.8 Collision (`col_`)

| Routine | Target |
|---|---|
| `col_box(IX=a, IY=b) -> C` (each actor's hitbox) | ~120 T |
| `col_scan(IX=actor, A=type_mask) -> IY, C` over the actor table | ~60 T/actor |
| `col_tile(A=x, E=y) -> A=flags` (TILEMAP + flag page; Glimmerwood's `solid_at`) | ~90 T |
| `col_rect(IX) -> A` (OR of the flags under the hitbox; `pip_blocked`) | ~350 T |
| `col_move_x` / `col_move_y(IX)`: move by velocity, stop at solids, snap, report the side; one-way platforms and ladders | ~600 T |
| `col_pixel(IX, IY) -> C`: AND the masks over the overlap, after a box hit | ≤ 2 kT |
| `col_attr(A=x, E=y) -> A`: attribute under a pixel (classic colour collision) | ~80 T |

Flag bits: solid, platform, ladder, hazard, collectable, water, conveyor, plus one for the game.

### 4.9 Actors (`act_`)

The record is 32 bytes:

* type, state, timer, flags;
* x and y as fx88;
* vx and vy;
* hitbox (dx, dy, w, h);
* animation pointer and count;
* sprite slot, hp;
* 8 user bytes.

Routines:

* `act_spawn(A=type, E=x, C=y) -> IX, NC` (C = table full).
* `act_kill(IX)`.
* `act_update_all`: dispatches through a type table, about 60 T overhead an actor. Per-type state tables with `act_state(IX, A)`.
* `act_move` (velocity, friction, clamp), `act_gravity`, `act_jump`, `act_steer(IX, A=tx, E=ty)`, `act_bounce`.
* `act_sync(IX)`: copies into the Kit 1 slot (Glimmerwood's `sync_sprites`).
* `act_nearest(IX, A=type) -> IY`.
* Optional `act_flow`: Glimmerwood's BFS distance field run in the idle hook, generalised.

### 4.10 Maps and rooms (`map_`, `room_`)

**Meta-tiles.** A meta-tile is 2x2 cells: 4 glyphs, 4 attributes and 1 flags byte, 9 bytes each; 64 of them take 576 B. 4x4 is optional.

**Room format.**

* Default size 16x11 meta-tiles (32x22 cells, plus two HUD rows), compressed with ZX0.
* The header holds exits (left, right, up, down), an attribute override, music, a spawn list (type, x, y, parameter) and an item-bit base.
* Persistent state (items taken, doors opened) is one bit each, 32 B per 256 items.

**Routines.**

* `room_enter(A=id)`: decompress (about 13 kT), expand into TILEMAP/ATTRBG (about 20 kT), spawn actors, then draw. On the 128K it draws to the hidden screen and flips, so the change looks instant. On the 48K it uses a wipe; the full draw is `bg_draw_rows`, 229 kT, about 4 frames.
* `room_exit(IX) -> A`: the next room when an actor crosses an edge, with its position wrapped.
* `map_flags(A=x, E=y)`: shared with collision.
* `map_anim`: animated tiles (water, conveyors). It rewrites glyph-plane bytes and queues the room's animated cells through `bg_queue`.

**Large maps** for scrolling are stored as meta-tile columns, ZX0-compressed in chunks of 16 columns.

**Capacity.** The 48K holds about 60 rooms at about 80 B each (5 KB). On the 128K, banks 1, 3, 4 and 6 hold hundreds.

### 4.11 Scrolling (`scl_`)

Kit 1 erases sprites by restoring from the map. That doesn't work when the whole background moves. Scrolling therefore uses a **full-redraw model** for a window of, say, 24x16 cells:

1. Redraw the window each update.
2. Draw sprites on top, with no erase.
3. Flip on the 128K, or race the beam from the top on the 48K.

The playfield is single-colour, the classic way scrollers avoid attribute clash.

**Modes**

| Mode | Method | Estimate (3 KB window) |
|---|---|---|
| Char scroll (8 px) | POP/PUSH copy of the window shifted by a column (10.5 T/byte; a DI window, so it runs right after the interrupt), plus the new column from glyph planes | ~36 kT |
| Pixel scroll, 2 px | `RL (HL)` per byte (15 + 4 T) twice, or pre-shifted tile sets (4 phases) redrawn from the map | ~60-115 kT |
| Vertical pixel | redraw with a line offset, or copy rows plus a new row | ~40-60 kT |
| Strips / parallax | per-strip offsets and rates: sky still, hills every 4th update, ground every update | as above, per strip |

**Targets:** 2 px per update at 25 fps on the 128K; 16.7 fps on the 48K, or 50 fps for a 32x8 strip.

K6's demo, *Low Orbit*, scrolls only its ground band (the strip case, aiming at 50 fps); its sky is sparse objects redrawn each update, never scrolled. The full-window modes are measured by a separate test program.

These estimates carry the most risk in the plan. K6 starts with a measured spike. Public sources confirm the general approaches (small windows, 2-pixel steps, pre-shifted blocks; Sidewize used a stack blit at 50 fps) but not the methods of R-Type, Cobra or Zynaps (§6).

**Measured (K6 spike, 2026-12-07; `games/scrolltest/spike.asm`, `tests/kit6_spike.rs`, details in [K6.md](K6.md)).** T-states an update on Ferrite's 48K and 128K, contention included (flat, uncontended Z80 in brackets), every picture checked against a model:

| Mode | Method measured | 24x16 window (3 KB) | Estimate |
|---|---|---|---|
| Char scroll (8 px) | ring of map columns copied by LDI, one new column | 75.0 kT (67.8) | ~36 kT |
| | the same by POP/PUSH, interrupts off | 70.0-70.8 kT (68.3) | |
| Pixel scroll, 2 px | `RL (HL)` twice a byte, in place | 136 kT (126) | ~60-115 kT |
| | every cell redrawn from pre-shifted tile halves | 183 kT (180) | |
| | **4-phase rings** (one per 2 px phase), one column composed an update | **75.0-84.2 kT** (67.8) | |
| Vertical pixel | ring of lines copied from a line offset | 69.2 kT (62.2) | ~40-60 kT |
| | rows copied up in place, a new row | 77.6-78.4 kT (68.6) | |
| Strip 32x8 (2 KB) | 4-phase rings, two LDI runs a line | 50.7-51.0 kT (45.4) | |
| | rings doubled (64 bytes a line), one LDI run | 44.7-45.1 kT (40.1) | |
| | rings doubled, POP/PUSH, interrupts off | 39.5-39.6 kT (37.8) | |

The plan's 10.5 T a byte for POP/PUSH does not survive the screen's layout: every line needs its own addresses, so 12-24-byte runs cost 18-22 T a byte, and contention adds 10-20 % while the picture is drawn. The 2-pixel modes are only affordable as **four pre-shifted rings** (the pre-shifted-tile idea, kept as rings instead of redrawn): 2 px costs what 8 px costs, for four times the memory (16 KB for a 24x16 window, 2 KB a 16-line strip). `RL` and redrawing from tiles are rejected.

**Targets, revised with the measurements (2026-12-07):**

* 2 px per update at **25 fps on the 128K**: kept (the window takes at most 84 kT of the 141.8 kT of two frames; about 57 kT stay for sprites and the game).
* **16.7 fps on the 48K**: kept (84 kT of 209.7 kT). The 48K draws behind the beam (the copy is slower than the beam), with the sprites drawn band by band after the copy.
* **50 fps for a 32x8 strip: revised.** The strip alone is 57-73 % of a frame, which leaves too little for sprites and a game. The target becomes **50 fps for a 32x5 strip** (40 lines, about 32 kT by LDI) with the sky's sprites and the game in the rest of the frame (*Low Orbit*), and **25 fps for a 32x8 strip**.
* Estimates replaced: char scroll 36 → 75 kT, vertical 40-60 → 69 kT, 2-pixel scroll 60-115 → 75-84 kT (the ring method).
* **Full-window test (2026-12-07, `tests/kit6_window.rs`):** the targets hold: windows 16.7 fps (48K) and 25 fps (128K), the 32x5 strip and a 3-layer band at 50 fps on both, no tears, the turbo guard falls back safely.
* ***Low Orbit*: revised to 25 fps on both machines.** Its band is the 50 fps strip case (about 22 kT), but the whole game takes 78-99 kT an update (four sprites, six XOR objects, the scanner, the C logic); 0 overruns at 25 fps. It draws on the shown screen on the 128K too (no room for the flip's memory map). See [K6.md](K6.md).

### 4.12 Framework (`scn_`, `ui_`, `hs_`, `rec_`, `sav_`)

* **Scenes.** `scn_go(A=id)` uses a table of (init, frame, exit). `scn_run` is the main loop with pause.
* **Transitions.** `scn_fade` darkens attributes in 8 steps through a 256-byte table, about 12 kT a step. Also `scn_wipe`.
* **Menus and screens.** Glimmerwood's `title.asm`, generalised:
  * `ui_menu(HL=menu)`: items, key and joystick navigation, callbacks;
  * `ui_controls`: keys, Kempston, Sinclair 1/2, cursor, mouse;
  * `ui_redefine`;
  * `ui_name`: initials by keys or a letter wheel;
  * `ui_box`, `ui_centre`, `ui_ticker`, `ui_u16`.
* **Hi-scores.** `hs_check(HL=&score) -> A=rank`, `hs_insert`, `hs_show`, on top of the Kit 1 BCD routines.
* **Replay.** `rec_start` / `rec_play` record `in_now` per frame, run-length encoded, and feed it back through Kit 1's `in_force`. Used for attract mode and deterministic tests.
* **Saving.**
  * `sav_tape(HL, DE)` / `sav_tape_load`: through ROM SA-BYTES / LD-BYTES with the 48K ROM paged in. The ROM's `EI` on exit, its border restore and its BREAK → `RST 8` path are all guarded, and IM 2 and the paging are restored afterwards.
  * `sav_esx_*`: esxDOS on DivMMC (`RST 8` F_OPEN / F_WRITE...). Ferrite emulates DivMMC.
  * Optional `sav_p3`: +3DOS through ROM 2.
  * Every save block carries magic, version and checksum.

### 4.13 Isometric (`iso_`)

* **Projection.** sx = (x − y) + cx, sy = (x + y)/2 − z + cy (2:1).
* **Objects** are boxes (x, y, z, w, d, h) with a masked graphic (24x24 to 32x32), using 4 pre-shifts or shift tables.
* **Room** scenery is drawn once into a background buffer in screen layout. A 192x160 play area takes 3.75 KB.
* **Depth order** follows Filmation's rule. Only objects whose screen hexagons overlap are compared, and "behind" is decided from the x/y/z extents. The relation is not transitive, so rare cycles are broken by sum order (Knight Lore accepted the glitches).
* **Drawing** uses dirty rectangles, as Batman and Head over Heels are described doing:
  1. take the union of each moved object's old and new rectangle;
  2. restore that rectangle from the background buffer;
  3. draw the intersecting objects back to front, clipped to the rectangle;
  4. copy the rectangle to the screen (48K), or draw into the hidden screen with per-buffer dirty lists (128K).
* **Rooms** are monochrome, one attribute colour each, as in Knight Lore.
* **Physics:** AABB collision, gravity on z, pushable and stackable blocks. Exits reuse `room_`.
* **Target:** 12.5-25 fps with 6 moving objects on a 48K. The spike measures it first.

### 4.14 Trick add-ons

These are chosen in §6 and sized in K9:

* **`mc_` multicolour band:** 8x2 over a band of rows for titles and HUDs, using `fr_detect` timings.
* **`b2_` 2-channel beeper music:** title and menu music on the 48K. Takes 100% of the CPU while playing; zx-music export.
* **Kit player instrument with AY hardware envelope ("buzzer" bass)**, plus `snd_ay48`, which detects an AY on a 48K (Melodik).
* **`ms_` Kempston mouse.**
* **`up_` ULAplus palette load** with a silent fallback.

### 4.15 2.5D road racing (`road_`, `rsp_`)

Added by the user (2026-12-06): the 2.5D (pseudo-3D) road racer genre, as
in the arcade racers of the 1980s. Original design only: our own cars,
scenery, courses and twist, never another game's name, look or courses.

**Research: done (2026-12-07), docs/kit2/ROAD.md.** 20 classic racers
measured in Ferrite: the best (WEC Le Mans, Full Throttle, Chase H.Q.,
Chequered Flag) update 10-13 times a second, and the 128K bought them sound
and single loads, not speed. ROAD.md §4 is the module design and replaces
the earlier bullets here. In short:

* **`road_`** (road.asm): the course walker, projection, row writer (one-ink
  playfield with dithered distance bands, colour around it), stripes driven
  by distance, sky/horizon that moves with curves and hills, objects,
  collision with graded results, rivals, **width changes, forks and
  tunnels**. A Rust reference (`zx_gfx::road`) checks it byte for byte.
* **`rsp_`** (scale.asm, behind `SPR_SCALE`, on K3's Sprites 2): **8 sizes**
  per object with run-time stretch for posts and pattern spans for the
  largest sizes; `make_scaled` builds the sizes, with hand-fix overrides.
* **Course editor** and `make_course` (text files the AI designer can edit):
  ribbon and elevation views, forks, scenery runs, rivals, a live preview
  and a cost profile along the course.
* **Speed:** 25 updates/s on the 128K (hidden screen); on the 48K a 3.5 KB
  shadow buffer with a beam-timed copy at 16.7, or a 256 x 96 window or
  band writing behind the beam if spike R5 says so.
* **Game:** *Tideway* (user, 2026-12-07), §7.

### 4.16 Genre packs (K11-K17)

Added by the user (2026-12-07) from `docs/IDEAS.md` ("Genre packs for the
Kit"), where the details and estimates are kept. Each pack is a module,
an AI designer template, an original demo game and tests; every game is an
original design (genre and general mechanics only). Shared modules are
built by the first stage that needs them: `cam_` and `scr_` in K6, `path_`
and `fsm_` in K11, `txt_` in K13, `inv_` in K14. Packs with risky speed
targets (K12's 8-way scrolling, K14's dungeon view) start with a measured
spike and a go/no-go, as K8 and K10 do. The extras that belong to existing
stages moved into them: platform physics into K4, vertical scrolling,
bullet patterns and scripted waves into K6.

### 4.17 *Glimmerwood 2* (K18)

Added by the user (2026-12-07): Glimmerwood rebuilt on Kit 2 with Sprites 2,
written in C and in BASIC, using the hardware tricks so colour clash
(attribute bleed) is avoided as far as each machine allows. Honest limits,
to be measured by the spike:

* **Standard 48K/128K:** the attribute grid is 8x8, so zero clash for free
  is impossible. The tools are: a playfield designed for clash (one ink per
  zone, black paper where sprites fly), sprite colour ownership (Kit 1's
  `S_AND`/`S_OR` and owner maps), and an **8x2 multicolour play area**
  rewritten behind the beam (the Kit's `mc_` from K9, extended from a band
  to the play area). Full-screen multicolour takes most of the CPU, so the
  spike decides how big the area can be at 50 or 25 fps.
* **Timex TC2048:** the 8x1 hi-colour mode in hardware, for free.
* **ULAplus:** a 64-colour palette (doesn't remove clash, makes the art
  richer).
* **Spectrum Next:** hardware sprites, no clash at all; a later project.

Glimmerwood's asm original stays as it is (and stays byte-identical); the
replay test is shared so all three versions play the same game.

**Status (2026-12-07, PROGRESS.md "K18").** The spike is done: an
analytic no-go for 8x2 multicolour on the 48K, 128K, +3 and Pentagon, so
every model uses the designed-for-clash playfield. The C version runs on
the 128K. It matches the asm original step for step in the shared replay
test (7 gardens), is tear-free (double buffered) and has the K5 front
end. It is not at 50 fps yet: in play it runs at about 38 updates a second
(2,262 in 3,000 frames). It does not fit a 48K: it is 9.5-10.4 KB over with
every zxc size lever. A ULAplus palette build exists, with a golden and
the silent fallback. The BASIC version and the Timex hi-colour build are
not started.

## 5. Tooling and AI designer support

**Studio**

| Tool | What |
|---|---|
| Map / room editor | Meta-tile editor (from glyph planes or a PNG tile sheet through zx-gfx `TileSet`); room painting; flag painting; room-link overview; spawn placement with parameters; live ZX0 size per room; bank assignment; exports `gen/rooms.asm` and resources. Stores text files (`maps/*.toml`) so the AI can edit them too. |
| Iso room editor | 3D grid, block palette, heights, objects; preview with the Kit's projection; exports iso rooms. |
| Sprite animation editor | Frames from ASCII or PNG; sequences with durations and end codes; hotspot and hitbox per frame; flip and shift options with a memory meter; 50 fps preview; exports frame headers and anim tables. |
| 3D models | Text format `models/*.toml` (vertices, faces as vertex loops; edges and normals derived); OBJ import (v and f); convexity check; scaling to i8 with a shift; rotating preview drawn by a Rust model of the same fixed-point maths; per-object cost estimate. |
| Layout | From `[kit] modules = [...]` and the model, places every module's variables and aligned tables in uncontended RAM (and the mirror on the 128K), reports free memory, writes the EQUs. This extends DESIGN's `[kit]` section, which the compiler driver already reads for C and BASIC mains. |

**Libraries**

* **zx-gfx:**
  * sprite frame headers for 8-32 pixel sizes;
  * meta-tile sets with flags;
  * mirrored and pre-shifted variants with memory reports;
  * iso sprite slicing;
  * 8x2 multicolour conversion (its README lists "no multicolour");
  * a generator for compiled sprites (optional).
* **zx-pack:**
  * 128K bank blocks and a resource table;
  * compression per room;
  * a compressed, turbo-loaded loading screen (Glimmerwood's gap).
* **zx-music:**
  * Kit-player instruments with hardware envelopes;
  * export for the 2-channel beeper engine.
* **z80-asm:** `REPT`/`DUP`. Fast Kit code is mostly unrolled, and today that means hand-unrolled or generated, as Flight's `gen_render` does at start-up. A small assembler feature rather than a design change.

**AI designer**

* `new_project` gets **genre templates** that already run: single-screen arcade, flick-screen platformer, scroller, wireframe 3D, iso room. Each selects its modules and copies their test files.
* `routines kit: true` lists the Kit 2 contracts, and `call_routine` takes arguments by name (M4).
* New tools, or modes of `make_graphics`:
  * `make_map`: ASCII rooms → meta-tile rooms, ZX0, report;
  * `make_model`: model text → object data, a preview PNG, cost;
  * `make_animation`.
* `project_info` shows the module catalogue with costs and memory.
* The system prompt says: use Kit routines before writing your own; read the `;@ cost` values; add `max_cost` tests for frame-loop code.

## 6. The tricks catalogue

### 6.1 Graphics and CPU

Abbreviations: "48/128" = 48K and 128K/+2; "+3" = +2A/+3; "Pent" = Pentagon. "Ferrite" says what the emulator does, from its code or experiments E1-E4 (§6.3).

| Trick | How it works | Known uses | Machines | Cost | Ferrite | Verdict |
|---|---|---|---|---|---|---|
| **Multicolour (8x1/8x2) "racing the beam"** | Rewrite attribute rows between the ULA's per-line reads. 8x1 reaches only about 18-20 columns, 8x2 the full 32. | BIFROST\* (8x1, 18x18), BIFROST\*2 (20 columns), NIRVANA / NIRVANA+ (8x2, up to 32x23), ZXodus][Engine (Andrew Owen); Alter Ego 2, COMPLICA DX, Old Tower | Per-model sync: separate 48 / 128 / +3 timings and a Pentagon build. Timex has 8x1 in hardware. | NIRVANA+: about 12.5 kT a frame left for the game at 23 rows; BIFROST\*: about 20 kT; engines 8-9 KB | Per-column beam rendering. E2: 8 colours in one cell on 48K, 128K, +3 and Pentagon | **Optional add-on**: an 8x2 band for titles and HUDs. Full-screen only for slow puzzle games. |
| **Raster bars (attribute)** | The same as multicolour on a few rows | demos, titles | as above | CPU busy-waits for the band | yes (E2) | Part of the multicolour add-on |
| **Border effects** | OUT to $FE at exact T-states; position steps of 4 T = 8 px; one change every ~11-12 T | Aquaplane (1983), loaders, demos | Line 224 vs 228 T, first-line offsets, $FE contended on 48 / 128 only, late-timing ULAs | ~100% CPU while drawing | Border drawn per 8-px column with a calibrated delay | **Demo only.** zx-pack's loader stripes already cover loading. |
| **Floating-bus beam sync** | Read an unattached port, get the byte the ULA is fetching, and poll for a marker attribute | Arkanoid, Cobra (originals), Sidewize, Short Circuit, Duet | 48 / 128: unattached ports. +3 only on $0FFD-type ports with paging unlocked, bit 0 forced to 1. None on Pentagon. TC2048 port $FF reads back its register. | Busy polling | E1: syncs on 48 / 128 (port $00FF) and on +3 ($0FFD). Never on Pentagon. Never on a port with a high byte of $40-$7F, because I/O contention puts the read in idle cycles. Arkanoid and Cobra run in Ferrite's compatibility sweep. Sidewize's reported $40FF poll is untested. | **Skip.** Kit 1 already races the beam from the interrupt. This hangs without a fallback. |
| **128K screen flip (5/7)** | Bit 3 of $7FFD; draw bank 7 through $C000 | Kit 1, Ferrite Flight | 128K family; Pentagon | One OUT | E3: a mid-frame switch shows at the right line | **Kit module.** Exists; K1 adds the flip in the ISR. |
| **GigaScreen / flicker blending** | Alternate two screens every frame to mix colours | Russian scene; image formats | 128K / Pent; flickers on a CRT | 2 screens | No frame blending in the frontend, so it shows raw 50 Hz alternation | **Demo only** |
| **Interlace / flicker multiplexing** | Alternate objects or lines between frames | rare | all | — | as above | **Skip** |
| **Stack blitting (PUSH/POP)** | SP walks data or screen; PUSH 11 T for 2 bytes, POP+PUSH 10.5 T/byte | Kit 1 `spr_blit` (POP), Flight horizon (PUSH), Sidewize | all; DI needed for POP reads | fastest copy | — | **Kit internal**, under the interrupt rules (§3.6) |
| **LDI chains, unrolled loops** | LDI 16 T vs LDIR 21 T a byte; no loop overhead | everywhere | all | Code size | — | **Kit internal**. Needs `REPT` or generated code. |
| **Page-aligned tables** | High byte = table, low byte = index (Pete Cooke's line table) | everywhere | all | 256 B pages | — | **Kit principle**, with the layout tool |
| **Self-modifying code** | Patch operands or opcodes, e.g. draw mode, last offset | dzx0, Flight `fv_*` | all (RAM) | — | — | **Kit internal**, operands and opcodes only, declared in the header. The contract checker reports "not checkable". |
| **Compiled sprites** | A sprite as code (`LD (HL),n`) | one test: ~26 vs ~18-20 sprites a frame; 3.6 KB for one sprite vs 0.5 KB routine + 0.8 KB data | all | ~5x memory | — | **Optional** zx-gfx generator for big unmasked sprites and fonts |
| **XOR sprites** | Draw and erase are the same operation | Elite (BBC lines); Cauldwell's games (forum) | all | ~27 T/byte | — | **Kit module** (bullets, particles, needles, 48K wireframe) |
| **Pre-shifting / shift tables** | 8 (or 4) shifted copies, or a 256-entry shift table | Kit 1, Sidewize (2 px) | all | memory vs time | — | **Kit module** (pre-shift by default, tables for iso and big sprites) |
| **IM 2 257-byte vector table** | The bus byte can't be trusted (joysticks drive it), so fill a page | universal | all | 257 B | Bus always reads $FF; joystick bus noise not emulated | **Done** (Kit 1) |
| **Snow (I in $40-$7F)** | ULA misses bytes; can crash a 128K | Vectron (on purpose) | 48 / 128; not +3, not Timex | — | Not emulated | **Avoid**: Kit keeps I in $80-$BE |
| **Contention-aware placement** | Hot code and data out of contended RAM; draw behind or ahead of the beam | universal | 48K $4000-$7FFF; 128K banks 1/3/5/7; +3 banks 4-7 (no I/O contention); Pentagon none | — | Per-model tables, I/O contention, gate-array pattern | **Kit principle**: layout tool, contended costs in budgets |
| **Timex hi-colour / hi-res** | Port $FF modes: 8x1 attributes, 512x192 | Hi-Color Hero (homebrew) | TC2048 / 2068 / clones only | 12 KB | TC2048 modes emulated | **Skip** (zx-gfx already exports hi-colour screens) |
| **ULAplus palette** | 64 colours, 4 CLUTs chosen by FLASH/BRIGHT | 300+ games in the 10th Anniversary Collection | ZX-Uno, Next, some clones; option in emulators | 64 B + ports | Emulated (option) | **Optional add-on** (palette, fallback) |
| **CHARS / UDG / RST 16** | Point CHARS at a RAM font, print through the ROM | BASIC-era games | all | slow | — | **Skip** for the Kit (it has glyph planes); relevant to the BASIC `rom` profile (M2) |
| **ROM PLOT / DRAW / BEEPER** | Calculator-driven; PLOT_SUB once per pixel | early BASIC | all | very slow | — | **Skip** (Kit routines replace them) |
| **R register as randomness** | Refresh counter | Speedlock (decryption) | all | — | — | **Skip** (breaks determinism) |
| **Filmation depth sort** | See §4.13 | Knight Lore, Alien 8, Pentagram; Batman, Head over Heels (rectangle redraw) | all | — | — | **Kit module** (K8) |
| **Elite back-face culling, XOR erase** | Face normals and a dot product; edges kept if a neighbouring face is visible | Elite (BBC deep dives; Spectrum line routine and frame rate unverified), Starion, Mercenary (1987, 48K) | all | — | — | **Kit module** (K2) |
| **+3 all-RAM paging ($1FFD)** | 4 RAM banks at $0000-$FFFF | rare | +3 only | — | Emulated | **Skip** |

### 6.2 Sound, loading, input, storage

| Trick | How it works | Known uses | Machines | Cost | Ferrite | Verdict |
|---|---|---|---|---|---|---|
| **Multi-channel beeper (pulse interleaving / PFM)** | Interleave per-channel square waves, or emit short pulses, on bit 4 of $FE. Keep the loop ≤ ~250 T; on 48 / 128 keep OUT gaps a multiple of 8 T. | Tim Follin: Agent X, Chronos (4-5 channels); Wham! The Music Box; engines by Shiru (Tritone, Octode, QChan, Phaser1) and utz | I/O contention up to the +2; 128K clock 1.3% sharper | 100% CPU, DI | Beeper edges exact to the T-state | **Optional add-on** (`b2_`) for titles, menus and jingles. Not in game. |
| **Idle-time / interrupt beeper effects** | Tone in the time the game waits, or from the ISR | Kit 1 `beeper_idle`; usebox beeper-int | all | ~0 | yes | **Done** (Kit 1) |
| **1-bit samples (speech)** | Bit stream to $FE at a fixed rate | Ghostbusters (1984) "He slimed me!" | all | 1 KB/s at 8 kHz, 100% CPU | yes | **Demo only** |
| **AY envelope "buzzer" bass** | Hardware envelope at audio rates as a saw or triangle wave | PT3 music | AY machines (128K clock 1.7734 MHz, Pentagon 1.75 MHz) | ~0 | AY emulated | **Kit module** (player instrument; Kit 1 lacks envelopes) |
| **AY 4-bit samples / digi-drums** | Write volume registers at a sample rate | Robocop, Chase H.Q. (128K speech) | AY; contention garbles timing on 128 (Fantasy World Dizzy) | very high CPU | yes | **Demo only** (title jingles) |
| **TurboSound (2 AY)** | A second AY selected through $FFFD | Russian scene | clones | — | Emulated (option) | **Optional add-on** (K9; changed from Skip 2026-12-07 because U6 writes 6-voice music; falls back to 3 voices; `docs/HARDWARE.md`) |
| **AY on a 48K (Melodik)** | Same ports as the 128K | Central Europe | add-on | — | Emulated (option) | **Optional** (`snd_ay48` detection, cheap) |
| **Specdrum / Covox (8-bit DAC)** | Write a sample byte to port $DF (Specdrum) or $FB (Covox) at the sample rate | drum-heavy 1980s/1990s titles, demos | add-ons | high CPU while playing | Emulated (options) | **Kit add-on** (K9 digital drums: Specdrum or Covox, else AY volume samples, else a beeper click; added 2026-12-07, `docs/HARDWARE.md`) |
| **Turbo / custom loaders, loading effects** | Shorter pulses (47loader: 1.6-1.85x ROM speed), stripes, countdowns | Speedlock, Alkatraz, Bleepload | real tape vs TZX | — | Real tape signal, zx-pack turbo (3x) | **Tooling** (zx-pack: compressed screen, countdown). Not Kit. |
| **Compression** | ZX0 / ZX1 / LZSA / Exomizer | modern homebrew | all | dzx0 105 B, ~75 T/byte | zx-pack ZX0 | **Kit module** (`bk_unzx0`) |
| **Kempston mouse** | X $FBDF, Y $FFDF, buttons $FADF; 8-bit counters | Advanced Art Studio, R-Type, Zynaps (~8 games known) | interface | ~100 T | Emulated (option) | **Optional add-on** (`ms_`) |
| **Joystick auto-detection** | Read $1F | — | No interface: floating bus on 48 / 128, $FF on +3 (looks like "all pressed") | — | Kempston is always attached (reads 0) | **Skip**: let the player choose, as Glimmerwood does |
| **Saving hi-scores** | ROM SA-BYTES ($04C2); esxDOS `RST 8`; +3DOS | — | tape everywhere; DivMMC common today; +3 disk | ~0.4 KB | Tape, DivMMC, +3 FDC emulated | **Kit module** (`sav_`: tape + esxDOS, +3DOS optional) |

**Licences, for the record.** We write our own code and copy none.

* BIFROST\*, BIFROST\*2, NIRVANA, NIRVANA+ (Einar Saukas): free for any use including commercial, with credit; no named licence.
* ZXodus][Engine: "all rights reserved", use permitted with credit.
* ZX0: compressor BSD-3, decompressors free with mention. zx-pack's ZX0 was already written from the format description.
* utz's 1-bit routines: BSD-style with two conditions.
* Shiru's engines and the Vortex/PT3 player: no licence stated.
* 47loader: MIT.
* Sinclair Wiki text: CC BY-SA 4.0. Not copied into the repository.

### 6.3 Experiments and emulator gaps

The experiments are in `/tmp/claude-0/s/644348934172/scratchpad/kit2-exp`: a throwaway Rust program on `zx` and `z80-asm`, code run in uncontended RAM with interrupts off unless stated.

| | Test | Result |
|---|---|---|
| E1 | Poll an unattached port for an attribute value written across one row | 48K and 128K: sync on $00FF. +3: only on $0FFD. Pentagon: never. A $40FF poll with that loop never syncs (see the note below). |
| E2 | Rewrite one attribute every 224/228 T for 8 lines | 8 different paper colours in one 8x8 cell on 48K, 128K, +3 and Pentagon |
| E3 | Switch to screen 7 at line 96 | Lines 0-95 from bank 5, 97 on from bank 7 (128K, +3, Pentagon) |
| E4 | Enter Kit 1's `page_c000` (DI ... EI) 1-160 T before the frame interrupt, IM 2 handler counting | Interrupt lost for entries 117-97 T before (128K, 21 of 160) and 121-97 T before (+3, 25). The same routine without DI/EI lost none. On a 48K Kit 1 skips the DI path. |

**Measuring unmodified games** (FLIGHT.md §2.1, 2026-12-07): updates a second come from three independent signals: the main loop's execution-count cluster (and the gaps between arrivals at its first address), flips of the shown screen on double-buffered 128K games, and RAM counters that step by exactly 1 in lockstep with updates. docs/studio/PERF.md's *Find game loop* helper can use the execution-count cluster as a second, stronger signal. Two more methods from ROAD.md §2 (2026-12-07): an **input-lag replay test** (replay with and without a key from a saved state and diff the frames to find when the response first shows) and **writes attributed by code page** (which code writes the screen, and how much of it each update).

**Emulator gaps found** (none blocks a Kit pick):

* **No GigaScreen blending:** the frontend shows raw 50 Hz alternation.
* **The Kempston joystick is always attached:** a "no interface" case can't be tested.
* **`.slt` snapshots are not supported** ("unrecognised file type"), and the 48K tape of Chase H.Q. and the tape of Super Monaco GP hang at "stop the tape, press any key" (a loop at $EF13-$EF16 ignores keys; repro in ROAD.md §2.6). Found 2026-12-07, not yet diagnosed.
* **Snow is not emulated.**
* **Floating bus on contended ports: checked 2026-12-06, not a bug.** On the
  48K/128K, a read of a contended port such as $40FF only ever sees the
  second attribute byte or the idle $FF, never bitmap bytes. This matches
  Fuse, Chris Smith's real-hardware test, and Sidewize's author ("attribute
  colors pretty reliably"). The 35-T loop `LD A,$40 : IN A,($FF) : CP n :
  JP NZ`, run from uncontended RAM, syncs every frame. Tighter `JR`-based
  loops land on the idle slot and never sync. The +2A/+3 floating bus was
  wrong (3 T early, bit 0 not forced, idle read $FF instead of the last
  byte) and is now fixed, matching a real +2A photo. Still not modelled: CPU
  accesses to contended banks 4-7 replacing the held byte on the +3.

## 7. Demos and showcases

| Milestone | Demo | Shows | Machines |
|---|---|---|---|
| K1 | *Gauges* | 4 analogue dials, artificial horizon, line art, 50 fps | 48K, 128K |
| K2 | *Vector* | Elite-style ships, stars, scanner, flight controls; 25 fps (128K), 12.5-16.7 fps (48K) | both |
| K2.5 | *Vector* (faster) | a mothership and a planet updated at their own rates; frame rate with per-object rates on and off | both |
| K3 | *Swarm* (working title) | formation shooter: enemies fly in on scripted paths, settle into a formation drawn as character-cell tiles, and break off in diving attacks as clipped, mirrored, animated sprites; collision; XOR bullets; particle explosions | both, 50 fps |
| K4 | *Rooms* | 24-room flick-screen platformer from the room editor; banks on the 128K, 12 rooms on the 48K | both |
| K5 | (both demos completed) | title, menu, redefine, hi-score save (tape, DivMMC and TR-DOS), attract replay | both |
| K6 | *Low Orbit* (working title) | planet-defence side scroller: a wide wrap-around world, the ground band (hills, a city) scrolled as parallax strips, a sparse sky of sprites and stars redrawn each update, a scanner showing the whole world, something on the ground to protect | both |
| K7 | *Skerry Post* (working title) | island mail by bush plane: horizon with ground bands, runways and objects, instruments, a fixed-step flight model; written in C and in BASIC on the same assets | 128K first (25 fps); 48K at 12.5 fps if spike S9 shows it fits |
| K8 | *Iso room* (made as *Cogwhistle*, games/cogwhistle, 2026-12-07) | Filmation-style rooms: blocks, a character, pushable crates | both |
| K9 | *Tricks gallery* | multicolour title band, 2-channel beeper tune, AY bass, mouse pointer, ULAplus palette, TurboSound tune, digital drums | per add-on, all four timings |
| K10 | *Tideway* | an original road racer: a courier racing the tide across island causeways; the rising water narrows the road from its low edges, so the width changes as you drive; forks (high road or low sands), a tunnel, dense marker poles, slow traffic and rival couriers; shares a world with *Skerry Post* | 128K first (25 updates/s), 48K at 16.7 (shadow buffer, beam-timed copy) if spike R5 allows |
| K11 | *Arcade pack* (working title) | original small games: a maze chase, a bat-and-ball, a falling-blocks or match-3 puzzle, a push/slide puzzle with undo | both, 50 fps |
| K12 | top-down city/driving game (original) | 8-way scrolling city, a car with grip and skids, traffic and pedestrians, minimap, missions by trigger zones | 128K first |
| K13 | an original adventure | parser, rooms, objects, compressed text, pictures from drawing commands, save/restore | both |
| K14 | an original RPG | first-person grid dungeon, overworld, turn combat, stats, inventory, dialogue | 128K first |
| K15 | an original sports game | ball with height and shadow, player switching, formations, power meters | both |
| K16 | an original beat-'em-up | big masked sprites, per-frame hit boxes, move buffer, depth lanes | 128K first |
| K17 | an original strategy game | hex or square map, fog of war, turn engine, influence-map AI | both |
| K18 | *Glimmerwood 2* | Glimmerwood rebuilt on Kit 2 (Sprites 2, collision, actors, framework) and written twice, in C and in BASIC; colour clash avoided per model: designed-for-clash playfield and sprite colour ownership everywhere, an 8x2 multicolour play area where the spike allows it, Timex 8x1 hi-colour, ULAplus palette | 48K, 128K, TC2048 (hi-colour), ULAplus |

Every demo gets the Kit demo's test: it loads from tape, runs N frames on each machine with no overrun (or at its declared rate), and passes golden PNG checks. The AI genre templates are cut down from these demos.

## 8. Milestones

Every milestone also requires:

* every routine with a `;@` contract, zx-unit tests and `max_cost`;
* the contract checker clean;
* C bindings tested once M4 has landed, BASIC once M2 has;
* Kit 1 demo and Glimmerwood tests unchanged.

| K | Contents | Acceptance | Size | Needs |
|---|---|---|---|---|
| K1 | Maths, pixel, frame (`fr_page`, ISR flip, `fr_detect`), `[kit] modules` and the layout step, `REPT` in z80-asm (or generators) | Exhaustive maths tests pass; *Gauges* at 50 fps on 48K and 128K; `fr_detect` right on all 8 emulated models; E4-style test: no lost interrupts through `fr_page` | 3 | M1 accepted |
| K2 | `wire.asm`, object format, `make_model`, studio preview, 48K `SHADOW` path | *Vector* meets its rates; culling and clipping golden PNGs; Rust preview equals the Z80 frame pixel for pixel | 4 | K1 |
| K2.5 | Raw tuning measured on its own (vertex bookkeeping, ship setup, `w3_matrix`, multiply, `gx_line`, 128K contention: hot tables below $C000), then per-object update rates (period/phase from apparent motion, cached projections, 2D shift for camera turns, distance LOD, adaptive rate) | each step against K2's raw figures; the 128K's 25 fps target met, or the best result with options for the user; reference renderer still equal | 3 | K2 |
| K2.6 | (deferred, user 2026-12-06) clear only the rows drawn; stars every other update; rotate cached projections by the camera's roll so per-object rates work while rolling | the 128K's 25 fps while cruising (dips on close passes allowed), measured against K2.5 | 2 | K2.5 |
| K3 | Sprites 2, animation, XOR objects and particles, collision, actors (flight paths and waves as data), animation editor | *Swarm* at 50 fps on both machines with sprites half off every edge; Kit 1 byte-identical with `SPR_EXT` off | 3 | K1 |
| K4 | Meta-tiles, rooms, exits, spawns, persistence, tile animation, `bk_`, zx-pack bank blocks, room editor, `make_map`, platform physics (variable jump, coyote time, slopes, ladders, moving and carrying platforms) | *Rooms*: 24 rooms (128K, banks), 12 (48K); room change ≤ 4 frames on the 48K, one flip on the 128K; editor round trip | 5 | K3, zx-pack |
| K5 | Scenes, menus, redefine, hi-scores, saving, replay, fades; Fuller joystick in `in_`; TR-DOS saving in `sav_` (+3DOS optional) (`docs/HARDWARE.md`) | Full loop in both demos (*Swarm*, *Rooms*); save/load round trip on tape, DivMMC and TR-DOS; a replay reproduces a game | 2-3 | K3 |
| K6 | Scrolling (spike first), vertical scrolling, `cam_` (follow, dead zone, look-ahead, shake), bullet patterns and scripted waves (`scr_`) | *Low Orbit* (strips) and a full-window test program meet the targets in §4.11, or the targets are revised with measurements before the rest is built | 5 | K4 |
| K7 | Spikes S1-S9, then `sd_`, `wd_`, `fl_`, `pn_` (FLIGHT.md §4), the world editor, panel layout tool, aircraft tuner and flight recorder view, and *Skerry Post* in C and BASIC | spikes measured first; replay parity test (equal state every step in asm, C and BASIC); the view, runway, flight step and panel match or beat Ferrite Flight's measured costs (FLIGHT.md §2.3); the C and BASIC games within a few per cent of each other's frame rate | 8 | K2, K4, K5 |
| K8 | Iso spike (one room, 6 objects, measured), then the module and iso editor | Spike: frame-rate report and **go/no-go**. Full: *Iso room*, 4 rooms, ≥ 12.5 fps with 6 movers on the 48K | 5 | K3, K4 |
| K9 | Add-ons chosen in question 5, plus (2026-12-07, `docs/HARDWARE.md`): a TurboSound 6-voice player that falls back to 3 voices on one AY; Specdrum/Covox digital drums falling back to AY volume samples, then a beeper click; a turbo-CPU guard so beam-racing and multicolour code falls back above 3.5 MHz; an Issue 2 keyboard check. The 2-channel beeper `b2_` (884 bytes; the AY-to-beeper converter in zx-music) and `snd_ay48` (73 bytes) were done early, 2026-12-07 (`docs/kit2/BEEPER.md`). Still for K9, from BEEPER.md: a `have_ay` flag set from `snd_ay48`, so Kit 2 sound plays the AY on a 48K that has one (Kit 1 stays byte-identical, so not there); `b2_slice`, a fixed-time-slice `b2_` for in-game 48K sound; a note table per AY clock (a 48K AY add-on runs at 1.75 MHz, so 1.7734 MHz tables play about 22 cents flat) | *Tricks gallery* on 48K, 128K, +3 and Pentagon; golden framebuffer tests per model; each sound add-on tested with and without its hardware | 3-4 | K1 |
| K10 | Spikes R1-R9 first (ROAD.md §4.10; R1-R5 **go/no-go**), then `road_` (with a Rust reference, `zx_gfx::road`), `rsp_` scaled sprites on K3 with `make_scaled`, the course editor and `make_course`, and *Tideway* in C and BASIC with a racer genre template (ROAD.md §7) | 25 updates/s on the 128K and 16.7 on the 48K on a scripted lap with a full grid (detail ladder allowed), or targets revised with the spikes; the classics' table (ROAD.md §2.2) re-run on *Tideway* with the same meter; steering response ≤ 3 frames (128K) / ≤ 4 (48K) by the replay test; C/BASIC replay parity and mean update times within 3%; golden scripted laps, no torn frames on the 48K; Kit 1, demos, Glimmerwood and earlier stages unchanged | 6 | K3, K5, K4 (bank blocks) |
| K11 | `path_` (grid distance maps), `fsm_` (state tables), bat-and-ball physics, puzzle boards (gravity, matching, undo history) | the pack's games at 50 fps on both machines; AI designer templates for each | 3 | K3, K5 |
| K12 | 8-way scrolling (8 px redraw from the map, pre-shifted 2/4 px steps, or a smaller window at 25 fps), 16-direction vehicles, lane-graph traffic (`path_`), pedestrians, minimap, trigger zones, banked map streaming | spike first (8-way scroll measured, **go/no-go**); the game at its measured target; city editor round trip | 5 | K4, K5, K6, K11 |
| K13 | Our own adventure authoring format compiled to bytecode, `txt_` (compressed text, wrap, dialogue boxes), sentence parser, save/restore, pictures as drawing commands with a studio picture editor | an adventure built from source with the studio; save/load round trip; pictures 100-300 bytes each | 4 | K5 |
| K14 | First-person grid dungeon from wall pieces at 3-4 depths, overworld on K12's scrolling, turn combat, stats, `inv_`, dialogue trees on `scr_`/`txt_` | the RPG playable start to end in a short version; dungeon view at its measured target | 5 | K12, K13 |
| K15 | Ball physics with height and shadow, player switching, formations, meters | the sports game at 25 fps or better; AI designer template | 3 | K3, K5 |
| K16 | Big masked sprites, per-frame hit boxes from the animation editor, move buffer, depth lanes | the beat-'em-up with 4+ fighters on screen at its measured target | 3 | K3, K5 |
| K17 | Hex/square maps, fog of war, turn engine, influence-map AI, UI-heavy screens on `ui_` | the strategy game playable to a win; AI turn within a measured time | 4 | K4, K5 |
| K18 | Spike first: an 8x2 multicolour play area under Glimmerwood's sprite load, measured (**go/no-go** per model); then the game in C and BASIC on Kit 2, the clash strategy per model, Timex hi-colour and ULAplus builds | spike report; both versions play the same as the asm original's rules at 50 fps on the 48K/128K where multicolour is off; replay test shared with the asm original; BASIC written with M6's records and strings (no PEEK/POKE field access) | 4 | K3, K4, K5, K9, M6 |

**Order with the compiler milestones.** DESIGN decision 7 sets the compiler order as M1 → M4 → M2 → M3 → ...

* **Now:** M1 is running and converting the Kit 1 headers to `;@`. No Kit 2 work.
* **After M1:**
  * K1 runs alongside M4. K1 only adds new files.
  * The `fr_page` fix to Kit 1 waits until M4's header conversion is merged (question 6).
  * M4's generator picks up the K1 contracts, so the C bindings come with M4.
* **Alongside M2 and M3:** K2, then K3 → K4 → K5. BASIC binding tests arrive when M2 lands.
* **Later:** K6, K7, K8 and K9, in the order question 1 decides.

The total size is 30, against about 40 for the compiler plan.

### K1 progress (2026-12-06)

K1's Kit side is built and tested; the `[kit] modules` driver and
layout step are M4's (the new files carry `;@ module`, `config`,
`reserve` and `struct` lines for it; until it lands Gauges and the
tests use plain `include` lines). Details and numbers:
[PROGRESS.md](PROGRESS.md).

* `maths.asm` (`mx_`, 22 routines), `pixel.asm` (`gx_`, 26),
  `frame.asm` (`fr_`, 6 and the ISR hook), `sched.asm` (the scheduler
  above), `bank.asm` (`bk_dzx0`, `bk_unzx0`, `bk_copy`, `bk_call`); every
  routine has a contract, zx-unit tests with `max_cost`
  (games/kit/tests/kit2.toml) and Rust-model tests; the contract checker
  covers them on Gauges.
* `REPT n[,counter]` ... `ENDR` (also `DUP`/`EDUP`, `ENDM`) in z80-asm.
* *Gauges* (games/gauges) at 50 fps on the 48K (worst frame 64 %) and the
  128K (86 %), golden screenshots, both 128K screens equal.
* `fr_detect` right on all 8 models; `fr_page` loses no interrupt at any
  of 240 entry points before the interrupt, with `fr_isr` flipping in it.

**K1 decisions** (made while building it):

1. Angles count from +x towards +y (clockwise on the screen, 192 = up);
   sines in s0.7 (127 = 1.0) and fx14; `MX_TRIG 0` drops the 768 B of
   sine tables.
2. Unreached targets are recorded, not hidden: `mx_mul8s` 160 T
   (target ~80), `mx_sqrt16` 744-820 T (~450), `mx_sin16` 443-568 T
   (~150), `mx_div32_16` 1.8-3.6 kT (~1.6 kT), `gx_plot` 89 T (~70),
   `gx_line` 74-110 T a pixel (~40; Flight's needle 250).
3. `gx_line_clip` clips by halving (exact to a pixel, up to ~11 kT an
   end moved) instead of Cohen-Sutherland; the fast clipper comes with
   K2's wireframes. `gx_clear_view`, `gx_copy_view`, `gx_flood`,
   `mx_recip` and `mx_sqrt32` move to K2 (the wireframe needs them).
4. The pixel routines' target ($40 or one other base) and mode are
   patched into their code (`;@ patch` lines), not read per pixel.
5. With `fr_` the ISR always does the flip (`fr_isr`, chained in front of
   the old hook); `fr_begin` waits for it; `fr_spare` counts 35 T spins.
6. `fr_detect`: RAM at $FFFF (16K), the SCLD port (TC2048), a frame's
   spins (Pentagon), bank 4's contention (+2A/+3); about 4 frames.
7. `bk_dzx0` is zx-pack's own ZX0 decompressor (same bytes); `bk_load`
   waits for zx-pack's bank blocks (K4).

### K2 progress (2026-12-06)

Built and tested; details, numbers and what remains:
[PROGRESS.md](PROGRESS.md).

* `wire.asm` (`w3_`, 12 routines), the §4.5 pipeline exactly: sphere
  cull, the camera in object space, faces' planes tested (an edge drawn
  if either face is seen), only the vertices of drawn edges rotated and
  projected, near-plane cuts in 3D, then `gx_line_clip`. Four erase
  modes (CLEAR, REDRAW, XOR, SHADOW). `zx_gfx::wire` is its exact model:
  1,200 random scenes equal byte for byte.
* `zx_gfx::model` and `make_model` (text models, OBJ; normals, edge-face
  lists, limits, convexity; asm or binary; a CLI and a build step); the
  studio's 3D model preview draws through `zx_gfx::wire`.
* *Vector* (games/vector): three ships of our own design (Kestrel,
  Quill, Tortoise), stars, a scanner and flight controls, built for the
  48K (SHADOW) and the 128K (CLEAR).
* `mx_recip`, `mx_sqrt32`, `gx_clear_view`, `gx_copy_view`, `gx_flood`
  and the Cohen-Sutherland `gx_line_clip` (from K1).

**K2 decisions** (made while building it):

1. Instances keep their axes as fx14 unit vectors in the world (not
   s0.7 rows as §4.5 had): `w3_turn` can turn them a little at a time
   and `w3_orthonormalise` mend them; `w3_draw` rounds them to s0.7 and
   forms M = C R per instance (27 products).
2. Sums stay 16-bit (vertices placed within a world unit, projection
   exact to the pixel), so the reference renderer can equal the Z80
   pixel for pixel; the cost is two to four times the §4.5 targets.
3. The object format adds d (i16, the face's plane distance) to each
   face instead of a vertex index, and a header flag for objects drawn
   whole.
4. `w3_turn`'s products take the components' rounded high bytes
   (mx_mul8s): within |angle| / 2 of exact, 2.8 kT instead of 4.9 kT;
   drift stays under the s0.7 step between `w3_orthonormalise` calls.
5. A zero-size `;@ reserve` (an unused erase mode's block) is never
   written: the code that would is assembled out, with asserts on the
   settings (the coordinator's request after M2's layout change).
6. Targets missed are recorded (PROGRESS.md "K2 results"): a vertex
   4.2 kT (target 1.1), a face 0.9 kT (0.3), a ship in view about 95 kT
   (35-45), a star 1 kT (0.3), `w3_matrix` 16 kT (2); *Vector* runs at
   12.2 fps on the 48K with two ships (one ship: 12.5 fps without an
   overrun; target 12.5-16.7 with 1-2) and 14.5 fps on the 128K with
   three (target 25; one ship 22.4).

### K3 progress (2026-12-07)

Done; details, numbers and what remains: [K3.md](K3.md).

* `sprites2.asm` (Sprites 2: clipping at every edge of a view, frames
  8x8 to 32x32, build-time and run-time mirroring, animations with
  hotspots and hitboxes, XOR objects, particles, `spr_frame`),
  `collide.asm`, `actor.asm` (paths and waves as data); Kit 1 programs
  byte-identical (`kit1_identity.rs`).
* *Swarm* (games/swarm, C): 50 fps on the 48K and the 128K, 0 frames
  over in 6,000, sprites across all four edges; worst loop 58.0 kT (48K)
  and 60.5 kT (128K). Its design changed after measuring: three flying
  drones, one shot, two bombs, eight particles.
* The studio's animation editor (Tools > Animation editor) on
  `zx_gfx::anim` (the `.anim` text model).
* Carried over: Sprites 2's blit keeps interrupts on (none lost; Kit 1's
  DI blit stays as it is); `fr_detect` right wherever the Kit's variables
  are; a SPR_EXT build does not cure Glimmerwood's rare overrun (about
  3.5 kT more a Kit 1 sprite).

### K4 progress (2026-12-07)

Done; details, numbers and what remains: [K4.md](K4.md).

* `map.asm` (meta-tiles, rooms packed with ZX0 in banks or main RAM,
  exits per machine, spawns, items that stay taken, tile flags, tile
  animation), `bankres.asm` (`bk_table`, `bk_load`), `plat.asm`
  (variable jump, coyote time, slopes, ladders, moving platforms that
  carry); zx-pack bank blocks. A Rust model of the physics matches
  frame for frame, and the studio's reachability check uses it.
* *Rooms* (games/rooms, C): 24 rooms on the 128K (12 in bank 1), 12 on
  the 48K. Soaks: 0 frames over in 9,600 (48K) and 13,200 (128K). A 48K
  room change takes at most 4 frames; on the 128K each is shown at one
  flip. The editor round trip is tested.
* The map studio and `make_map` (U5.4, docs/studio/U5.md).
* Against §4.10: `room_enter` became `room_load` + `room_show`; leaving
  a room is the game's (the crossing rule is design); no music byte (the
  tag is free for it).


### K6 progress (2026-12-07)

Done under a time box; details, numbers and leftovers: [K6.md](K6.md).

* The spike and the revised targets (§4.11); the full-window test meets
  them on both machines (no tears; the turbo guard works).
* `scroll.asm` (`scl_`: 8 px and 2 px horizontal layers, wide map rings,
  wrapping maps, `scl_retile`, vertical layers, the beam race and the
  flip), `stamp.asm`, `camera.asm` (`cam_`), `script.asm` (`scr_`,
  now without maths).
* *Low Orbit* (C): a 2,048-pixel wrapping world, the hills, city and
  ground as parallax layers, the scanner, pods to protect, waves as
  scripts, Kit 5's whole loop. 25 fps and 0 overruns on both machines
  (revised from 50: the game around the band costs too much).
* The map studio's scroll maps (U5.4): the export, the layer panel, the
  parallax view and the cost bar.

## 9. Risks and open questions

| Risk | Mitigation |
|---|---|
| Cost targets are estimates (especially scrolling, iso and wireframe on 48K) | Spikes first in K6 and K8; measured cost tables replace estimates; targets revised in review rather than silently |
| 48K memory: Kit 1 (~6 KB code, ~5 KB tables, 2 KB glyphs) + Kit 2 modules + game | Include per module, `IFDEF` features, tables generated at start, layout report of free memory, 128K banks for data |
| Kit 1 regressions (Glimmerwood tapes are release artefacts) | New behaviour behind EQUs; byte-identical builds checked; Kit 1 fixes only by decision |
| Clash with the M1/M4 builders editing Kit headers | Kit 2 in new files; Kit 1 edits after M4 |
| Per-model timing for beam tricks (4 timings, late-timing ULAs) | `fr_detect`; per-model golden tests; Ferrite emulates all four |
| Interrupt loss in stack and paging tricks | §3.6 rules; E4-style tests for every DI or SP routine |
| Too many modules for the AI to choose from | Genre templates, a module catalogue with costs, contracts, per-module tests |
| Unrolled code without assembler support | `REPT` in z80-asm, or generators (tool side, or at start-up as Flight does) |
| Licences | Clean-room from public descriptions; no engine code read into the repo; credits only where we adopt a format (ZX0) |

**Open questions for the user**

1. **Order after K1:** 3D first (K2, K7) or arcade first (K3-K5)? Suggested: K1 → K2 → K3 → K4 → K5 → K6 → K7 → K8 → K9.
2. **48K wireframe:** support it with a 4 KB shadow view at 12.5-16.7 fps, or make wireframe 128K-only? Suggested: support it.
3. **Ferrite Flight as a source:** may Kit 2 take its maths, horizon fill, polygon spans and frame pacing, rewritten with contracts and tests (the project itself stays untouched)?
4. **Isometric:** spike with a go/no-go (suggested), the full module straight away, or drop it?
5. **Trick add-ons for K9:** suggested set: AY envelope bass, 2-channel beeper title music, multicolour title band, Kempston mouse, ULAplus palette, 48K AY detection. Add or drop any?
6. **Kit 1 fixes:** fix `page_c000`'s lost interrupt in Kit 1 itself, which means re-blessing Glimmerwood's release tapes, or leave Kit 1 frozen and fix it only through `fr_page`? Suggested: fix it after M4.
7. **`;@ struct` / `;@ field`:** extend the approved contract format so C and BASIC see actors, rooms and 3D instances as typed records?
8. **Saving targets:** tape and esxDOS (suggested), with or without +3DOS?

### Decisions (user, 2026-12-06)

1. **Order after K1:** K2 (wireframe 3D) next, then the arcade
   milestones K3–K6, then K7, K8 and K9.
2. **Wireframe targets:** both the 48K (shadow buffer, 12.5–16.7 fps) and
   the 128K (screen flip).
3. **Ferrite Flight:** its maths, fills and frame pacing may be
   generalised into Kit modules. The user's project itself stays
   untouched.
4. **Isometric:** a spike first, then a go/no-go decision before the full
   K8 module.
5. **K9 add-ons:** all of them (AY bass, two-channel beeper music,
   multicolour band, Kempston mouse, ULAplus, AY detection on a 48K), with
   ULAplus last.
6. **`page_c000`:** fixed in Kit 1 right after M1 is accepted, without
   waiting for M4. Glimmerwood's release tapes are rebuilt and re-blessed.
   *Done 2026-12-06.* `page_c000` and `show_screen` no longer turn
   interrupts off: $7FFD is `bank_port` OR `bank_scr` (one writer each),
   written by `page_out`, which writes again if `bank_scr` changed
   meanwhile; an `isr_hook` that pages leaves `bank_port` as it found it
   (games/kit/README.md, *Paging and interrupts*). The E4 test is
   `crates/ferrite-games/tests/paging.rs`: entries 1-240 T before the
   interrupt on the 128K, +2, +2A, +3 and Pentagon lose nothing; the old
   routine, kept in the test, loses 21 (128K, +2) or 25 entries, as in
   E4 (its offsets count from the routine's first instruction: 68-88 T
   and 68-92 T). The same test pages from the ISR at every entry and
   checks `kit_init` after USR 0 (right on every model). Glimmerwood is
   re-blessed, with autopilot, collision and HUD fixes found on the way
   (games/showcase/README.md, *Changes*).
7. **Contracts:** `;@` is extended with `struct`/`field` lines, so C and
   BASIC see actors, rooms and 3D instances as typed records (coordinate
   with M4).
8. **Saving:** tape and esxDOS (DivMMC) in K5; +3DOS later.


**3D speed (user, 2026-12-06, after K2.5):** the 128K's 25 fps target is relaxed to the
measured 15-17 fps for now (2-3x Spectrum Elite on the same machine); the cheapest
remaining steps are recorded as K2.6 for later. The Kit track continues with K3 after
the S1 performance view.

**Demo games (user, 2026-12-06):** K3's demo is now *Swarm*, a formation shooter, and K6's is *Low Orbit*, a planet-defence side scroller, in place of *Arcade room* and *Scroller*. Both are original designs: the genres and general mechanics only, never another game's name, ships, enemies, sounds, levels or look, and each gets its own twist instead of the classics' signature tricks. Titles are working titles.

**48K sound rule (user, 2026-12-07):** "the music is less important than
the animation and gameplay". On a 48K, music only ever uses time that
animation and gameplay leave free; if they compete, the music is cut
(fewer voices, fewer drums, or silence), never the frame rate or the
animation. This applies to `b2_`, `b2_slice`, `snd_` and every K9 sound
add-on, and to the showcase games. The user also said "basic beeps are
better on the 48K": while animating, prefer short, clean, single-voice
beeps (a jingle before the animation starts, event beeps in free time)
over continuous music.

**Hardware options (user, 2026-12-07):** `docs/HARDWARE.md` maps every
Machine-menu option to detection, the Kit, the studios and the hardware
test. Kit consequences: TurboSound and Specdrum/Covox digital drums become
K9 add-ons; Fuller joins `in_`, TR-DOS saving joins `sav_` (K5); an
Issue 2 check and a turbo-CPU guard for beam-racing code (K9, K18).

**Graphics studio core before K4 (user, 2026-12-07):** the user accepted
the recommendation to build U5.0, the shared graphics-studio core
(`docs/studio/UPLAN.md`), straight after K3 and before K4. The K-stage
editors become plug-ins on it: K4's room editor is the first, then K6 and
K12 maps, K7's world and panel layout, K8's iso room editor, K10's course
and strip editors, and K2's object import. Each K stage builds what its
game needs; the matching U5 part (U5.4 maps, U5.5 isometric, U5.6 vector)
runs alongside it. Release split: `docs/ROADMAP.md`.

**Road racing (user, 2026-12-07):** research done (ROAD.md); the user chose *Tideway* for K10. K10 is 6 units with the course editor and the `make_scaled` strip editor (the full scope, as with K7; confirmed by the user).

**Flight (user, 2026-12-07):** research done (FLIGHT.md); the user took the recommendations: *Skerry Post*, K7 at 8 units with the studio tools, depending on K2, K4 and K5.

**Flight (user, 2026-12-06):** K7 no longer ports Ferrite Flight's routines. It starts from research into what flight simulators need, builds a generic module from that, and proves it with a new, original flight simulator written with the Kit in BASIC and in C (§4.6).

## References (public sources consulted)

* World of Spectrum FAQ references (48K, 128K, Timex, Z80, ports), <https://worldofspectrum.org/faq/reference/>
* The Sinclair Wiki: Floating bus, Contended memory, Contended I/O, ULAplus, Spectrum tape interface, <https://sinclair.wiki.zxnet.co.uk/>
* Floating-bus details: Ramsoft/zxsp guide <https://k1.spdns.de/Develop/Projects/zxsp/Info/Floating%20bus%20technical%20guide.html>; redcode +2A/+3 test <https://github.com/redcode/ZXSpectrum/wiki/2A-3-Floating-Bus-Test>; usebox <https://usebox.net/jjm/blog/zx-spectrum-floating-bus>; Steve Wetherill on Sidewize <https://blog.stevewetherill.com/2022/02/sidewize-scrolling-graphics-breakdown.html>
* Engine documentation:
  * BIFROST\* <https://everygamegoing.com/txt/info/spectrum_48k/en/einar_saukas/Bifrost-Star-Engine.txt>
  * BIFROST\*2 <https://spectrumcomputing.co.uk/zxdb/sinclair/entries/0030003/BIFROST2ENGINE.txt>
  * NIRVANA <https://worldofspectrum.org/forums/discussion/45538/>
  * ZXodus][Engine <https://worldofspectrum.org/pub/sinclair/games-info/z/ZXodusEngine.txt>
  * Simon Owen's write-up <https://simonowen.com/blog/2011/09/29/zxodus-engine/>
* Wikipedia: ZX Spectrum graphic modes, Knight Lore, Filmation, Fairlight, Elite, AY-3-8910, Tim Follin, Fast loader; Filmation maths <https://bannalia.blogspot.com/2008/02/filmation-math.html>; Elite back-face culling <https://elite.bbcelite.com/deep_dives/back-face_culling.html>
* Sprites and blitting: <https://ralphbecket.blogspot.com/2015/09/faster-sprites-on-zx-spectrum.html>; <https://solhsa.com/speccy3.html>; Z80 timings <https://clrhome.org/table/>
* 1-bit music: utz, "How to write a 1-bit music routine"; utz routines licence <https://github.com/utz82/ZX-Spectrum-1-Bit-Routines>; Shiru <https://shiru.untergrund.net/software.shtml>
* ROM disassembly (SA-BYTES, BEEPER, PLOT, DRAW) <https://skoolkid.github.io/rom/>
* ZX0 <https://github.com/einar-saukas/ZX0>; LZSA <https://github.com/emmanuel-marty/lzsa>; 47loader <https://github.com/zxplay/47loader>; TZX format <https://worldofspectrum.net/TZXformat.html>
* Kempston mouse <https://velesoft.speccy.cz/kmouse/>; esxDOS manual; +3 manual chapter 8
