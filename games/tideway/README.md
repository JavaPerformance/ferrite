# Tideway

Kit 10's demo (docs/kit2/ROAD.md §5): a 2.5D road race in C on the Game
Kit's road (`road.asm`, `road_`) and scaled sprites (`scale.asm`, `rsp_`).
You drive the island post van round the islands of Skerry Post's world
(NESS, HOLM, SULE and VARDE), across the causeways between them, before
the tide closes them.

## Play

* **O / P** steer, **Q** or **SPACE** drives, **A** brakes (or the
  front end's other controls: Kempston, Sinclair, cursor, redefined).
* The tide rises all the time. Where the road is low (the causeways sit
  8-10 m below the islands), the water narrows it from its edges. When
  the water is deeper than the road is wide, the van is swamped: you lose
  a van, and the tide falls back a little.
* Each island's post box is a delivery: 100 points, and the tide is
  held back. Each delivery also makes the tide rise a little faster.
* Points also come for distance (1 every 16 slots) and for overtaking a
  rival courier (20). The slow peat carts only get in the way.
* Off the road the van drags: on sand a little, in water a lot.
* Three vans. The hi-scores, the attract mode (the pilot drives) and
  replays come from Kit 5's front end.

## How it is built

* `main.c`: the game. Each update makes the moves first (the controls,
  the van, the tide, the other cars), then draws the picture on the hidden
  screen:
  1. `road_project`, `road_draw`, `road_sky` and `road_attrs`;
  2. the objects, far to near: `road_collect`'s roadside poles and post
     boxes, merged with the cars placed by `road_place`;
  3. the van, with `rsp_draw`;
  4. the panel.
  
  * **128K:** double buffered (`db_enable`, `fr_begin`, `db_end`).
  * **48K:** the same tape draws into a shadow at $C000
    (`road_shadow`). Each update begins with `road_copy`, which copies
    the last picture to the screen behind the beam. `frame()` calls it
    just after an interrupt, and `road_wait` in ferrite-game.toml
    counts from the call.
* `data.asm`: the course, 43 segments of `road_seg` in one lap. Every
  climb is undone, so the lap closes.
* `mirror.asm`: the course, patterns, skyline, objects and glyphs, in the
  mirror region, which both banks see while the hidden screen is paged.
* `cold.asm`: Kit 5's front end in contended RAM. The save code is in
  bank 0, below $C800 (on the 48K the shadow begins there). The
  recording is at $C800 on the 128K; on the 48K it is a short 256 bytes
  at $D800.
* `gen/`: made by `ferrite_games::tideway` (`write_gen`):
  * the patterns: a pale road, the sand in two stripes, solid kerbs and
    centre line, the water, the tunnel's bricks and the far sea;
  * the 256-pixel skyline;
  * the scaled objects from `zx_gfx::road::make_scaled`:

    | Object | Sizes |
    |---|---|
    | van | 5 |
    | peat cart | 4 |
    | marker pole | 4 |
    | post box | 3 |

  * the font.

The fork after SULE: the high road over the ridge (dry, 118 slots) or
the low sands (105 slots, the first to flood). The two roads open as
twins. The van takes the one it is nearer to (`road_refork`) until they
are 16 m apart, then they part and join again before VARDE. Holm's
tunnel has a roof.

The studio's course editor (`road tideway course` in gfx/tideway.zxa,
made from data.asm) shows the plan, the profile and the Kit's own view
at any slot. Its Export writes the same records as asm.

## Sound

**DONE 2026-12-09 01:15** (Claude; started 00:39; target dir
`target/agent-m8`). The user asked for an engine with revs, a doppler
effect past other cars and tyre screech. Changed: main.c, cold.asm,
this README and crates/ferrite-games/tests/tideway.rs (no Kit file).
Backups from before: tmp/tideway-sound/before/. Gates: ferrite-games
288 passed, 0 failed (with `kit1_identity`, kit10, kit_contracts and
the new `tideway_sound_engine_doppler_screech`); Glimmerwood's tapes
identical; Tideway's goldens and all 20 of its screenshots identical;
the release tape rebuilt (build/tideway.tap, 15,500 bytes; it starts on
the 48K and the 128K). Renders and plots: tmp/tideway-sound/.

(main.c's `sound()` and `move()`; cold.asm's `tw_isr`, `tw_fx`,
`tw_snd_init` and `tw_beep`.)

**The 128K: the AY, written every frame.** `tw_snd_init` puts `tw_isr`
on the Kit's ISR hook before `fr_init`, which chains it after `fr_isr`
(no Kit change: the hook is the Kit's own, as the music player's). The
update never writes the AY: once an update `sound()` sets targets in
`tw_isr`'s state, and each frame `tw_isr` glides to them and writes R2-R12.
`tw_live` is a watchdog: each update sets it to 15 frames, so when the
updates stop (a pause, game over, the front end, the attract mode) the
engine, the car and the screech fall silent; an effect plays out.

* **The glide.** Each target is a word (8.8; B's period 12.4). At an
  update each value steps 3/16 of the way to its target a frame for 5
  frames (rounded towards 0, so it never passes it). For a steady climb
  that is the update's change in 5 equal steps (a lag of one update); a
  jump (a gear change) is 94 % done in the first update. The engine's
  period is a whole number on the AY, so the note moves whenever the
  glide crosses one: in the gears' run its period changed in 151
  frames, 137 of them between updates.
* **A: the van's engine.** The envelope is the waveform: shape 8 (a
  falling sawtooth, repeating), channel A's tone and noise off and its
  volume on the envelope, so A plays the sawtooth at clock / (256 x
  R11): the buzzy classic AY engine, richer than a square. R13 is
  written only when the engine starts (writing it restarts the
  sawtooth), then only R11 changes.
* **The gearbox: 5 gears.** s = spd >> 6 (0-255); the gear's tops are
  s = 40, 80, 130, 190 (28, 56, 90 and 132 km/h) and the top speed. In gear
  g the period is gk[g] / s, so the revs are proportional to the speed
  within a gear and reach 190 Hz at its top; at a change they fall to
  95, 117, 130 and 141 Hz. Idle (and below s = 10) is 43 Hz. Braking
  runs back down through the gears.
* **B: the nearest other car.** The nearest of the five by distance
  along the road, within 6.5 slots. Its engine is a square tone: a
  rival courier about 146 or 135 Hz, a peat cart 65-69 Hz. Its
  volume is 13 less a step every half slot (the AY's volume is 3 dB a
  step: a fade with distance), 0 beyond. Its note is shifted by the
  closing speed: v = (the van's speed less the car's) x where it is
  within 2 slots (+1 ahead, -1 behind), so v sweeps smoothly through 0
  as it passes; the period is p (c - v) / c, i.e. f' = f c / (c - v),
  with c = 171 speed units (64 is 180 km/h): about 480 km/h, a third of
  sound's speed, so the drop is clearly heard. Passing a cart at full
  speed: 37 % higher approaching, 21 % lower receding (a drop of about
  a sixth as it goes by); a rival: about 8 % each way. With no car near, the volume glides to 0
  and the note follows the target silently (no glide in from the last
  car).
* **C: the effects, then the screech.** `tw_fx` starts an effect (10
  bytes in main.c's `sfx`: priority, frames, volume and its fall a
  frame, C's tone period and its sweep, the noise period, C's mixer
  bits, B's noise) unless a higher one sounds; the volume falls in
  software each frame (the envelope is the engine's now):
  1. the swamping (priority 4): noise on B and C, 2 s, falling; it takes
     B from the car;
  2. the post box's chime (3): 1 kHz on C, 0.8 s;
  3. a bump (2): a low thump (79 Hz falling, with noise) on C, 0.24 s;
  4. the screech (continuous, under all of them): while it holds, C is
     a high squeal (period 60-75, 1.5-1.8 kHz, a new random wobble each
     frame) gated by the noise at its highest (period 1); off the road
     at speed it is gravel instead (noise period 14, no tone).
* **The screech's level** (0-15, from `move()`, glided):
  * hard braking: A (without Q) above 45 km/h: (spd >> 10) - 3, so up
    to 13 at the top speed, falling as the van slows, gone below 45;
  * a hard corner: (the demand over the grip) / 8, the demand (2 |curve|
    + 3 if steering) x speed^2 / 2 (speed = spd >> 8, squared / 64),
    the grip 240. Steering, it starts at 137 km/h in the sharpest bends
    (curve 5), 148 (curve 4) and 164 (curve 3); not steering, 156 in
    curve 5; never in the gentle ones (curve 1-2) or on a straight;
  * off the road above 45 km/h: gravel at spd >> 11 (up to 8).
  The level 1-15 is played as AY volume 9-15.

**Channels and priorities (128K):**

| Channel | Plays | Given up to |
|---|---|---|
| A | the van's engine (the envelope's sawtooth) | nothing |
| B | the nearest car's engine (tone) | the swamping's noise |
| C | the screech or gravel (tone and noise) | the swamping, the chime, a bump (in that order) |
| noise | the screech (period 1), gravel (14), a bump (24), the swamping (20) | the effect sounding |
| envelope | the engine only | |

**The cost (128K):** `tw_isr` about 1.3 kT a frame (6.5 kT an update at
rate 5); `sound()` and the screech in `move()` about 5 kT an update. The
update: median 277.2 kT, 90th percentile 309.7 kT (was 263.2 and
294.3), against the 354.5 kT budget: still 600 updates in 3,000 frames,
none late (see "Rates").

**The 48K: the beeper**, inside the update (no drone: a continuous
engine would cost the rate):

* the events' blips as before: a bump, the chime (two), the swamping;
* the screech: a short chirp (12 half cycles at about 6.9 kHz, 3 kT)
  every other update while the screech's level is above 3 (hard braking
  above about 80 km/h, a hard corner, gravel).

The rate holds: 500 updates in 3,000 frames, 3 late (as before); the
update's median 365.3 kT (was 362.7).

**Checked by rendering, never on the speakers**
(`tideway_sound_engine_doppler_screech`; `TIDEWAY_SOUND_OUT=dir` writes
each run's WAV, 16-bit stereo at 48 kHz from the emulator's audio, and
its registers frame by frame as CSV). The renders and the plots of
2026-12-09 are in tmp/tideway-sound/ (the plots by
tmp/tideway-sound/analyse.py: pitch tracks by autocorrelation every 20
ms, channels A and B unmixed from the ABC stereo):

* the gears (Q held, steering, 16 s): the audio's pitch matches the
  registers' note (median error 0.0 %, 90th percentile 0.2 %); idle 43
  Hz, the changes up at 1.6, 3.2, 5.5 and 8.7 s (165 to 100, 182 to
  122, 188 to 136, 192 to 147 Hz), 192 Hz at the top speed;
* braking hard from 126 km/h: the screech for the 1.4 s until 36 km/h,
  energy above 4 kHz 13 dB with it against -9 dB stopped, its volume 11
  falling to 9;
* the bends: the screech in 99 of 800 frames, 15 dB above 4 kHz;
* passing peat carts (the pilot): the car's note from the audio 83 to
  60, 79 to 56, 72 to 62 and 78 to 59 Hz from 10 frames before to 15
  after (the registers agree within 2 Hz);
* the swamping: noise on B and C at 14, falling to 2 over 100 frames;
* the 48K braking: chirps, and the beeper silent before.

The old design (until 2026-12-09): the AY written once an update; the
engine a square on A from 55 to 230 Hz with the speed (10 Hz steps an
update); the effects one envelope decay each (the skid, a bump, the
chime, the swamping); the 48K's blips at events only.

## Rates (measured, crates/ferrite-games/tests/tideway.rs)

These are counted from the Kit's `fr_updates` against the frames
(remeasured 2026-12-09 01:15, after "Sound" above; before it in
brackets).

* **128K:** 10.0 updates a second (rate 5): 600 updates in 3,000
  frames, none late; the same at the forks (381 in 1,903) and in the
  tunnel (121 in 605).
  * An update costs 274.8 kT at the median and 309.7 kT at the 90th
    percentile, most 379.4 (262.5, 295.4, 365.4), against a budget of
    354.5 kT. The sound is about 12 kT of it: `tw_isr` 1.3 kT in each
    of the 5 frames, `sound()` and the screech about 5.
  * The road is drawn to 16 boundaries (72 m), or 14 with a fork in
    view.
  * After a late update (more than 5 frames since the last one began)
    the detail ladder draws 2 fewer, down to 10. It wins them back
    over the next updates. In the pilot's race it is at 16 for 498 of
    the 600 updates and 14 (a fork in view) for 55; the other 47 are
    the climb back after the game's start (the same as before the
    sound).
* **Rate 4 (12.5 a second)** was tried again: 745 updates in 3,000
  frames (12.4 a second) but 18 of them late (2.4 %), and the ladder
  below 16 boundaries for two thirds of the updates. The budget is
  283.6 kT; the update's 90th percentile is 295 kT at full detail. Rate
  5 stays.
* **Steering:** it shows 5-9 frames after the key (five phases).
* ROAD.md's targets were 25 updates a second and 3 frames. They are
  revised: see docs/kit2/PROGRESS.md "K10".
* **48K:** 8.3 updates a second (rate 6): 500 in 3,000 frames, 3 late
  (0.6 %), with no frame showing two pictures. An update with the copy
  costs 365.3 kT at the median, 420.1 at the 90th percentile (362.7,
  420.1; budget 419.3). Steering shows after 8-12 frames.
* **Memory** (one image for both machines): the main block (code2)
  is 13,361 bytes (12,639 before the sound: `sound()` and the screech
  are about 600 bytes of C, and the compiler now keeps `draw_objects`
  a function); its variables end at $AB23, 221 bytes below ROAD_TAB
  (961 before). The front end's block (cold) ends at $73F8, 264 bytes
  below SCN_FADE (766 before; `tw_isr` and its state).

## Not done (K10 leftovers)

* the BASIC port and its replay parity;
* the course editor's `make_scaled` strip view;
* the tunnel's sky rows (they stay cyan above the roof);
* a longer 48K recording for the attract mode.

## Speed, 2026-12-09 (DONE)

Started 2026-12-08 23:38 (Claude; due 02:00). The user: "have a look at
tideway, make it faster". Scope: games/tideway/**, games/kit/road.asm and
scale.asm (only Tideway uses them), and their tests. Target dir
`target/agent-m8`. Backups and screenshots: tmp/tideway-speed/.

* [x] measure now (128K, 48K), and with `ZXC_NEXT_EXTRA=no-ra1,no-ra2`
* [x] profile one update (`tideway_update_profile`, ignored, in
      crates/ferrite-games/tests/tideway.rs)
* [x] optimise the biggest parts
* [x] rates, release tape

**Before** (the pilot's race; tideway.rs's soak and 48K tests):

| | 128K (rate 5) | 48K (rate 6) |
|---|---|---|
| updates a second | 10.0 (600 in 3,000 frames) | 8.3 (497 in 2,999; 15 late) |
| update work, median / 90 % / most | 292.6 / 341.9 / 395.8 kT | 412.4 / 432.2 / 540.7 kT (with the copy) |
| with `ZXC_NEXT_EXTRA=no-ra1,no-ra2` | 292.6 / 341.9 / 395.8 kT | 412.5 / 432.4 / 540.5 kT |

So register allocation rounds 1 and 2 gave Tideway nothing measurable
(128K −5 T at the median, 48K −114 T): its C is small (`opt = "size"`)
and the time is in the Kit's asm.

**The profile before** (kT an update, the pilot's race over 3,000
frames; probes at each part's entry in `frame()`, so a part includes the
interrupts that land in it):

| Part | 128K median | 128K 90 % | 48K median | 48K 90 % |
|---|---|---|---|---|
| road_copy (48K) | | | 101.8 | 101.9 |
| moves (controls, van, tide, cars, sound) | 19.3 | 20.8 | 20.2 | 21.3 |
| road_project | 37.4 | 38.4 | 33.4 | 37.8 |
| road_draw | 168.3 | 191.1 | 159.0 | 173.8 |
| road_sky | 25.2 | 35.1 | 24.4 | 31.9 |
| road_attrs | 0.2 | 0.2 | 0.2 | 0.2 |
| objects (road_collect 4.1, road_place 3.3, their rsp_draws) | 26.4 | 46.8 | 22.4 | 40.8 |
| rsp_draw (the van) | 13.5 | 13.9 | 13.4 | 13.7 |
| panel | 1.9 | 2.3 | 1.9 | 2.3 |
| the whole update | 292.5 | 338.0 | 393.2 | 429.1 |

Inside road_draw (128K, kT an update, flat): the fills (rd_fill2,
rd_fill) 29.0; the runs' writes (rd_write2, rd_write) 33.0; rd_row (each
row's 7 run ends) 43; the row loop and each boundary's steps (rd_steph,
rd_acch) 50. mx_mul16x8u is 20.1 kT in 79 calls (road_project's 3 a
boundary and road_place).

**Optimisations so far** (each exact: kit10.rs checks road.asm and
scale.asm against zx_gfx::road byte for byte; 128K kT an update, median /
90 %, from 292.5 / 338.0):

1. road_draw's row loop: the steps and r_lo as immediates, no `.step`
   call; rd_row's pattern offsets made once a boundary pair (the kerb
   and line bytes only on stripe A rows); p2 and k without shifts.
   rd_fill2 writes both rows through HL and DE (22 T a byte pair, was
   26), and the runs end on `bit 5,c`. road_draw 168.3 -> 155.2.
2. rsp_draw's rows: the row, the source's step, the column, the screen
   and the last row in registers and immediates (109 T a row, was about
   240). The van 13.5 -> 10.7, the objects 26.4 -> 23.9.

3. road_project's boundary loop: IX steps through the ring (no
   rd_ri reload), the parity from IX, the tunnel and line flags in one
   shift, the water's sign from the SBC, rd_clamp8 inline, rd_hz and
   road_far as immediates. road_project 37.4 -> 34.1.
4. The panel: the message (32 glyphs on row 3) redrawn only when it
   changes, apart from the score, vans, island and tide. Mean 4.9 -> 3.6.
5. The forks' runs (rd_fkr, rd_fkl): the edges and their conversion
   inline (rd_fa, rd_fb, rd_max, rd_min and rd_end removed). About
   4 kT an update less with a fork in view.
6. main.c: `v * el` (the frames an update, 1-3) by adding (`by_el`), no
   multiply helper. The moves 19.2 -> 16.1.

**After** (00:30; the gates: ferrite-games 287 passed, 0 failed, with
kit1_identity and kit10; Glimmerwood's tapes identical; every Tideway
screenshot byte-identical to before; no golden changed):

| | 128K (rate 5) | 48K (rate 6) |
|---|---|---|
| updates a second | 10.0 (600 in 3,000 frames, none late) | 8.3 (500 in 3,000; 3 late, was 15) |
| update work, median / 90 % / most | 262.5 / 295.4 / 365.4 kT (was 292.6 / 341.9 / 395.8) | 362.7 / 420.1 / 515.5 kT (was 412.4 / 432.2 / 540.7) |

| Part | 128K median | 128K 90 % | 48K median | 48K 90 % |
|---|---|---|---|---|
| road_copy (48K) | | | 101.8 | 101.9 |
| moves | 16.1 (19.3) | 17.1 (20.8) | 17.5 (20.2) | 18.6 (21.3) |
| road_project | 34.1 (37.4) | 35.2 (38.4) | 34.4 (33.4) | 35.4 (37.8) |
| road_draw | 154.6 (168.3) | 175.6 (191.1) | 151.9 (159.0) | 165.6 (173.8) |
| road_sky | 24.3 (25.2) | 34.5 (35.1) | 23.9 (24.4) | 31.3 (31.9) |
| road_attrs | 0.2 | 0.2 | 0.2 | 0.2 |
| objects | 24.1 (26.4) | 39.1 (46.8) | 23.4 (22.4) | 39.3 (40.8) |
| rsp_draw (the van) | 10.7 (13.5) | 11.0 (13.9) | 10.5 (13.4) | 10.9 (13.7) |
| panel | 1.9 (1.9; mean 3.6, was 4.9) | 2.3 | 1.9 | 2.4 |
| the whole update | 263.2 (292.5) | 294.3 (338.0) | 360.6 (393.2) | 390.9 (429.1) |

(Before in brackets. The 48K's road_project median rose because more of
its updates now draw all 16 boundaries: 476 of 500.) kit10.rs's flat
Z80 means: road_draw 140.0 -> 128.4 kT (most 360.6 -> 331.4),
road_project 62.0 -> 58.0, rsp_draw 13.7 -> 10.6.

The release tape: `zxc build games/tideway` writes
games/tideway/build/tideway.tap (14,815 bytes, one image for both
machines); `tideway_release_tape_starts` (ignored; run it after that
build) checks it is the tests' build and starts on the 48K and the 128K.

**What rate 4 on the 128K would need** (under 1 % late): about 15-20 kT
off the update's 90th percentile, so that the full-detail update fits
283.6 kT with room for the forks. The ladder cannot give it: the near
rows are most of road_draw, so 10 boundaries instead of 16 save only
about 20 kT. Where it is:

* road_draw's per-run work (rd_row's 7 run ends, then rd_write's pops,
  partial bytes and computed jumps: about 75 kT of its 155) against
  about 25 kT of actual filling. A structure that writes each run's
  bytes as it finds the end (no runs list) would save perhaps 25 kT.
* PUSH fills (a row's 32 bytes in 16 PUSHes) would halve the fills, but
  an interrupt in a fill would write its return address into the
  picture: it needs the Kit's sprites2 SPR_EXT-style ISR stack swap
  (a shared Kit file, not done here).
* mx_mul16x8u, 20 kT in 79 calls (road_project, road_place): a
  quarter-squares table would halve it, but needs 512 bytes the fast
  block does not have.
* The compiler gives nothing measurable here (above): the C is about
  20 kT of the update.

**The 48K at rate 5** would need about 60 kT off (the budget is 354.5
kT, the median with the copy 362.7): the copy alone is 101.8 kT (28 kT
of it the wait for the beam), so not without a different 48K picture
(a smaller window, or the copy in two halves across frames).
