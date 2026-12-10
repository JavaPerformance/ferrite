# Sprites on the 48K Spectrum

## Shipping demo qualification, 10 December 2026

The ASM, C and BASIC Kit demos each run five bouncing 16×16 balls and a steerable ship. All six sprites can move every frame. The playfield starts at scanline 16, below the two HUD rows. Each ordinary tape sustained **50 updates per second on Ferrite's emulated 48K**. The 128K runs the same scene using its hidden display bank.

Each language ran the original 1,500-frame regression with the ship idle and steered, followed by a 15,000-frame run for each input. Steering holds P, A, O and Q for 60 frames apiece and repeats after 50 warm-up frames. All six long runs recorded **zero split groups, torn bytes, frame overruns and missed updates**. The two-pass positive control still tears on the same six-sprite scene. A separate test compares all 6,912 display bytes with an independent composition through overlaps, hides, reappearances, priority changes, teleports, screen edges and a queued background edit.

| Demo | Latest frame sync, 1,500 idle | 1,500 steered | 15,000 idle | 15,000 steered |
|---|---:|---:|---:|---:|
| ASM | 64,253 T | 67,734 T | 64,683 T | 68,748 T |
| C | 64,269 T | 67,526 T | 64,747 T | 67,922 T |
| BASIC | 65,213 T | 68,689 T | 65,691 T | 69,234 T |

A 48K display frame is 69,888 T-states. The narrowest recorded margin was 654 T-states. These measurements cover the named demos and input sequences in the emulator. Physical 48K qualification remains open.

### How the demos draw

At setup the Kit snapshots the clean bitmap and a working screen. At each update it publishes the previous completed pixels and colours in top-to-bottom order. It restores the 16 scanlines under each old sprite from the clean bitmap, composites the new masked frames in draw order and repaints exposed colour cells. Common three-byte spans copy only the necessary scanlines. A teleport queues the old and new footprints independently. A background glyph edit also updates the clean bitmap. Presentation has one frame of latency.

Select `SPR_CELLS` and set `SPR_BACKDROP` to a free, 2 KiB-aligned address for a 6,144-byte bitmap. The demos reserve `$E000–$F7FF` for it and `$C000–$DAFF` for the 6,912-byte working screen. The change lists reuse the 48K's unused mirror buffer and second owner map. Projects choosing `SPR_CELLS` alone can use the earlier, lower-memory approach. Animated and clipped sprites use a separate renderer.

### Reproduce

```sh
cargo test --locked --release -p ferrite-games --test beam48 shipping_demo_sprite_budget -- --nocapture
cargo test --locked --release -p ferrite-games --test beam48 shipping_demo_sprite_endurance -- --ignored --nocapture
cargo test --locked --release -p ferrite-games --test beam48 backdrop_matches_reference_pixels_and_colours
```

Before this change the six-sprite cell compositor missed 40 ASM, 54 C and 74 BASIC updates in the 1,500-frame steered replay on this checkout. The temporary two-ball workload passed on 9 December. The measurements below record the earlier experiments.

## Historical six-sprite experiments

Status (2026-12-08): **no split sprites with an opt-in switch, but not
within the frame.** Four attempts: the timed race (below), compose-then-copy
in three forms ("Second attempt"), design 1, the bottom-up sweep with an
exact cost model ("Third attempt"), and cell compose with border writes
("Fourth attempt", at the end). The fourth is in the Kit as an opt-in
`SPR_CELLS` (single screen only) that no program sets. Injected into the
three demos it shows 0 split sprite groups and 0 torn bytes, idle and
steered, but overruns 2-8 frames of 1,500 idle and 246-410 steered, against
a pass mark of 0. With the switch off every program builds to the same bytes
as before, so the 128K, the demos and Glimmerwood are untouched. The demos'
stopgap is still `best = "128k"`. The regression test for a full fix is
still ignored (`kit_demos_never_tear_on_the_48k` in
`crates/ferrite-games/tests/beam48.rs`); `cells_on_the_48k` asserts the
switch's measured results.

## How it is measured

`tests/beam48.rs`, `tear_scan`: a 48K run with a write watch on the whole
screen ($4000-$5AFF). Each write is recorded with its T-state. For every byte
the beam reads, the test works out the value the beam read: a pixel byte once,
and an attribute byte on each of its cell's 8 lines. On the 48K the beam reads
line L at 14,336 + 224 L, 4 T a byte. A *torn byte* is one read as neither
what the screen held when the frame began nor what it held when it ended. That
means a sprite shown half erased or half drawn, or a cell's colour shown
between its restore and its repaint. A *torn frame* has at least one torn
byte. This is stricter than counting missing red ball pixels: any torn byte
counts, not only a whole ball gone.

Run it with:
`cargo test --release -p ferrite-games --test beam48 -- --nocapture`.
The ignored tests below refer to archived experiments.

## The Kit demos on the 48K (1,500 frames each, after 50)

| demo | torn frames | torn bytes | worst character rows |
|---|---:|---:|---|
| asm | 1,152 (76.8 %) | 110,807 | 3-7 |
| C | 1,146 (76.4 %) | 107,871 | 3-7 |
| BASIC | 1,147 (76.5 %) | 107,897 | 3-7 |

The writers the beam caught are `spr_unpaint` (colour restores, about 36 %)
and `fwd_copy` (the background redrawn by `spr_unblit`). Rows 0-1 (the HUD,
where no sprite goes) are never torn.

When each sprite is erased and drawn (asm demo, from breakpoints, 9,000
sprite updates):

* `spr_render` is called 942-945 T after the interrupt. The demo does
  nothing before it: `frame_sync`, `db_flip`, `db_begin` and an empty
  `bg_apply` come first.
* All the sprites are erased first. The first draw comes 19,601-28,289 T
  after the interrupt, when the beam is already at line 23-62.
* From a sprite's erase to the end of its draw: **19,268-29,840 T (mean
  23,723 T)**, while the beam moves 86-133 lines.
* In **45.4 %** of sprite updates the beam was on the sprite's lines inside
  that window, so the sprite showed erased or half drawn.
* The render ends 40,704-55,517 T after the interrupt.

## Root cause: the base Kit’s sprite routine (not the demo, not the emulator)

The fault is in the base Kit’s `spr_render`, in `games/kit/sprites.asm`. With no
options, its single-screen (48K) path is `jr .two`: the same two passes as
the double buffer, *erase every sprite, then draw every sprite*. On the 128K
those passes draw into the hidden screen, so the order does not matter. On
the 48K they draw on the shown screen, and the window between erase and draw
is the whole first pass, about 24 kT.

The comment at the top of `sprites.asm` ("On a single screen (48K) erase and
draw follow each other, top to bottom") describes the `SPR_INTERLEAVE`
option, not the default.

* **Not the demo.** It calls `spr_render` as early as it can, at 942 T. Its
  six painted sprites cost about 7-10 kT each.
* **Not the emulator.** The numbers follow from the routine's order alone, at
  the 48K's documented timing. Contention is small: the studio's profile shows
  451 T a frame (0.6 %).

The tear rows (3-7, worst) are where the beam is while the first pass is still
erasing.

## Why the simple fixes do not work

* **`SPR_INTERLEAVE`** (the existing option: erase and draw each sprite in
  turn, top to bottom) still tears **870 of 1,500 frames (58.0 %)**. The
  tears move down to rows 10-21. One painted sprite takes about 8 kT, which
  is about 36 lines of the beam, so the pass moves down the screen slower
  than the beam does. The beam overtakes it somewhere below the middle.
* **A timed race and chase with T-state bounds** was tried as an opt-in
  `SPR_BEAM`. It counted a lower and an upper bound of the time since the
  interrupt, as `scroll.asm`'s `scl_t` does. Each group of sprites went
  ahead of the beam when the upper bound allowed it, and otherwise waited
  behind it. The work in progress is kept in
  `tmp/kit-48k-fix/wip/sprites-spr_beam-wip.asm`; it is not in the Kit.
  It failed because one sprite's cost varies too much. Measured on the 48K,
  with contention:

  | step | T-states |
  |---|---:|
  | erase | 1,921-3,524 |
  | erase with colour restore | 3,520-4,752 |
  | neighbour scan | 116-1,797 |
  | neighbour scan with one redraw | 3,467-4,851 |
  | draw | about 2,900-3,500 |
  | draw with paint | 4,743-5,022 |
  | keys and sort | 1,969-4,444 |
  | group test | 267-3,930 |

  So the bounds drifted 4-7 kT apart per sprite. Almost every group was put
  behind the beam, the waits grew, and the render overran the frame. The
  studio then showed 98.9 % of the frame busy; that was this experiment
  spinning, not the demo's own load. The demos still tore 30-34 % of
  frames and dropped frames. It was reverted.

## What the fix needs (next step)

The demo's load is about 50 kT of the 69.9 kT frame, while the beam spends
43 kT on the paper. So the order has to follow the beam closely. Two designs
fit:

1. **Bottom-up sweep with an exact cost model.** Group the sprites whose
   cells share a line, counting the attribute rows: 3 rows from the top cell,
   old and new place. Then `spr_fixup` stays within a group, and groups can go
   in any order. Process the groups from the bottom of the screen up. The
   sweep and the beam then cross exactly once:
   * the groups before the crossing are ahead of the beam;
   * the groups after it have already been passed;
   * at most the one group at the crossing waits until the beam has passed it.

   Worked by hand with six sprites at typical heights and the measured costs,
   a frame needs no wait at all; this has not been run. It does need bounds
   within about 1 kT, so the cost of each step must be computed
   from what it will do before it runs:
   * the unblit's shape: 2 or 3 columns, 2 or 3 cell rows, blank cells;
   * whether it unpaints and paints (known from the cells and the repaint
     bit);
   * how many neighbours are within range.

   The bounds then hold within a few hundred T-states, because contention is
   only 0.6 %. The check is `tear_scan` plus a test that the T-state at every
   step, read from a breakpoint, is within the bounds.
2. **Compose, then copy (no timing).** Build each group's old-and-new
   rectangle in a buffer (background, then the sprites in order), then copy
   it to the screen top to bottom. Each screen byte is written once, from its
   old value to its new one. The beam can then never see an erased sprite; at
   worst it sees a one-frame shear where it overtakes the copy. The cost is a
   second blit and unblit target and a copy, roughly +30 % by estimate (not
   measured), which the 48K
   demos can afford at 50 fps only with fewer or unpainted sprites.

Whichever it is, it should be opt-in (an `IFDEF` the demos set), so that
Glimmerwood's bytes and `kit_image_identity` stay as they are.

## The other games on the 48K (attract mode, 1,500 frames)

| game | sprites | torn frames | what tore |
|---|---|---:|---|
| Glimmerwood | Fixed 16×16 | 3 (0.2 %) | 1,280 of 1,291 bytes are `attr_restore` over the whole of rows 10-14, a panel or text box restored while the beam read it, not a sprite. Only 11 bytes were sprite colours (`spr_unpaint`). |
| Swarm | Animated frames | 849 (56.6 %) | `spr_unpaint` and the animated renderer's erase (`fwd_zero`, `bwd_zero`), rows 2-12. It glitches like the demos. |
| Rooms | Animated frames | 1 (0.1 %) | `scn2_wipe` (a scene wipe), not a sprite |

**Glimmerwood**'s sprites do not tear on the 48K in its attract mode. Its
render is lighter and differently timed: few sprites, `SPR_PAINT`, its own
loop. So there is no evidence that Glimmerwood 1.1 needs a sprite fix. The
3 frames with a restored panel are a separate, minor beam race.

**Swarm** uses the animated renderer in `sprite_frames.asm` and showed tearing under this workload. All three games already have
`best = "128k"`.

## Second attempt (2026-12-07): compose, then copy (measured, failed)

The Kit and demos were reverted again; the work in progress is in
`tmp/kit-48k-fix/wip-compose/`. The probe, which runs the asm demo with
`SPR_COMPOSE` injected and the ship steered or idle, is
`beam48_probe-cleanbg.rs` there.

### The room a fix has

`demo_frame_budget_on_the_48k` (in `beam48.rs`, 1,500 frames, 0 overruns
today) measures when the main loop reaches `frame_sync`:

| demo | latest `frame_sync` | spare in the worst frame |
|---|---:|---:|
| asm | 57,890 T | 11,998 T |
| C | 58,354 T | 11,534 T |
| BASIC | 59,130 T | 10,758 T |

A tear-free render may therefore cost at most about 10 kT more than today's
in the worst frame. Average frames have more room. All three designs below
were built as an opt-in `SPR_COMPOSE`, and all are tear-free by
construction: every screen byte is written only with its final value. All
cost too much.

The shadow screen is $C000-$DAFF. On a 48K that is plain RAM, and it is
free in all three demos (their images: $8000-$96xx, $DB00-$DF9F,
$F800-$FFFF). `kit_copy_screen` filled it, and `bg_apply`'s lists were
drawn into it too. The 128K path was not touched (`machine` = 1).

### 1. The shadow holds the whole picture

`spr_render`'s two passes ran in the shadow. `spr_cflush` then copied to
the screen each sprite's old and new place (one rectangle when they are
near) and, when its colours changed, its old and new cells (asm demo,
1,500 frames):

* 5.0 copies a frame, each 17.0 lines of 3.1 columns, about 2.2 kT each
  (126 T a line with `LDI`);
* 607 frames of 1,500 overran (1,240 with the ship steered). The 152 torn
  frames are copies that ran past the interrupt.
* **The cost floor:** with the pixel copy removed, `frame_sync` came at up
  to 67,427 T (2.5 kT spare). The copies need at least 6.5-8.5 kT more.
  For six painted sprites, this design cannot fit.

### 2. The shadow holds only the background

* **The passes:** they keep only the records and the colours. The colours
  go to the shadow's attributes and are copied afterwards.
* **A sprite near no other:** it is drawn on the screen straight over the
  background in the shadow, by `spr_blitbg`, which computes screen = (shadow
  AND mask) OR data, one write a byte. It costs about 2.9-3.0 kT, against
  4.9 kT for `spr_unblit` plus `spr_blit`. Then what is left of its old
  place is copied from the shadow.
* **Sprites near others:** these are sprites whose boxes meet, a box being
  the sprite's old and new places together. They are drawn in the shadow and
  copied to the screen, and then the shadow is cleaned with `spr_unblit`.

Measured, in its second version:

* **What changed from the first version:** the pair test stops at the first
  later sprite below the box, `spr_blitbg` uses BC as the screen pointer,
  and one pass handles the lone sprites and the colours.
* **Time:** the passes took 15.5-28.7 kT and the flush 24-48.5 kT. The
  render took at most 68.7 kT.
* **Overruns:** 112 frames of 1,500 overran (153 with the ship steered).
  The first version had 267.
* **Torn frames:** 3 (13 steered). These are expected only from overrun
  spill, but this was not checked frame by frame.
* **Near sprites make the worst frames:**
  * there are 0.85 a frame on average (1,270 in 1,500 frames);
  * each costs about 7.1 kT: blit 2.7, copy about 2.2, clean 2.2;
  * a lone sprite costs about 3.4 kT.

### 3. Near sprites cheaper (version 3, measured)

The near sprites are drawn in the shadow, all but K, the last of them in
draw order. K is drawn on the screen over them with `spr_blitbg`. The
others' places are copied without K's new place, in up to four bands. Only
the near sprites drawn in the shadow are cleaned.

* **Overruns:** 80 frames of 1,500 overran (117 with the ship steered).
* **Torn frames:** 7 (6 steered).
* **Time:** the render still took at most 68.8 kT. The flush took
  24-49.5 kT and the passes up to 28.7 kT.

So the near sprites are not the only cost: the lone sprites and the
colours already take 24-28 kT of flush in most frames.

### What a fourth attempt needs

Measured against today's render (the passes write the screen directly):

* **Today:** a render of 40.7-55.5 kT and at least 10.8 kT to spare.
* **Version 3:** at most 68.8 kT; it needs about 5 kT less again in its
  worst frame.

These are the parts, worst frame first:

* **The passes without pixels: up to 28.7 kT.** The colour work is most of
  it: `spr_unpaint` and `spr_colour` take about 1.5 kT each for every
  sprite that changes cells. Keys, sort and `spr_cprep` take about
  5-7 kT. A sprite that moves by one cell rewrites 6 of its 9 cells twice.
* **The lone sprites: about 3.5-4 kT each.** That is `spr_blitbg`
  (2.9-3.0 kT), the band left behind, and the `.each` overhead.
* **The copies: 126 T a line.** Copying a cell row at a time would give
  about 95 T.

Estimated, not run: these three together might reach 63-64 kT, still with
almost nothing to spare for the BASIC demo.

The other ways out:
* **Fewer painted sprites on the 48K.** This changes the demos and needs
  the user's OK.
* **An exact cost model** for a bottom-up beam race, so that the work
  stays at today's 40-55 kT (design 1 at the top). It needs costs within
  about 1 kT, computed before each step: the unblit's shape, the cells
  owned, the neighbours.

Every version is in `tmp/kit-48k-fix/wip-compose/`:

* `sprites-spr_compose-wip.asm`: the whole picture in the shadow;
* `sprites-spr_cleanbg-wip.asm`, `-v2-` and `-v3-`: the background only;
* `core-spr_compose-wip.asm` and `bg-spr_compose-wip.asm`: the shadow is
  filled at the start and kept up to date by `bg_apply`;
* `beam48_probe*.rs`: the probe.

All of it was measured with `SPR_COMPOSE equ 1` injected into the asm demo
only. The C and BASIC demos were never built with it.

## Third attempt (2026-12-07, evening): design 1, the sweep (measured, failed)

The Kit, the demos and `beam48.rs` were reverted to the same bytes as
before; the work in progress is in `tmp/kit-48k-fix/wip-sweep/`:

* `sprites-spr_sweep-wip.asm`: `sprites.asm` with an opt-in `SPR_SWEEP`
  (and `SPR_T0`, `SPR_T1`: when the game calls `spr_render`);
* `beam48_probe-sweep.rs`: the probe, to append to `beam48.rs`. It builds
  each demo with `SPR_SWEEP` (`equ` in the asm demo, `[kit] spr_sweep = 1`
  for C and BASIC), runs `tear_scan`, reads the clock at breakpoints and
  works out other schedules offline from each frame's groups;
* `probe-v1-fixups.txt`, `probe-v2-groups-two-pass.txt`: its output.

All numbers are for the 48K with early timings, 1,500 frames after 50.
Late timings were not run, since the early ones already failed.

### What was built

* **The groups:** the sprites in key order, joined while their cell rows
  meet. The rows are the 3 rows from the top cell, at the old and the new
  place.
* **The cost of each group, before it runs.** It is computed from:
  * the unblit's shape: 1,643, 2,093, 2,130 or 2,648 T for 2 or 3
    columns and 2 or 3 cell rows;
  * the erase's path: hidden, the same cells, or moved, with or without
    an unpaint;
  * the unpaint and paint rows (2 at row 22, else 3);
  * the blit's alignment;
  * the neighbours `spr_fixup` would draw again (version 1 only).

  Two changes under `SPR_SWEEP` make every cost fixed:
  * tile 0 is copied from glyph 0, which must be blank, instead of taking
    the zero shortcut;
  * a cell `spr_unpaint` does not own is padded to an owned cell's 83 T.

  The clock up to the sweep is counted too: `spr_render`'s keys from the
  flags, and `spr_sort`'s work from counters it keeps.
* **The order:**
  * phase A: from the bottom up, each group ahead of the beam while
    `spr_thi` plus its cost is before the beam's first line there;
  * phase B: from the top down to the crossing, each group after the
    beam has passed its last row (by `spr_tlo`), waiting in 32 T turns
    if it has not.
* **Version 1:** each sprite in a group as the interleaved pass does it:
  erase, `spr_fixup`, then draw.
* **Version 2:** each group erased all, then drawn all, as the
  double-buffered pass does it. No neighbour is drawn again: the group's
  cells are its own. This makes the work cheaper as well as the model.

### The cost model works

Measured with breakpoints, `spr_swg` and its accounting took longer than
the group's predicted cost by:

| demo | actual - predicted | mean | groups (largest predicted) |
|---|---:|---:|---:|
| asm | 267-1,201 T | 669 | 2,183 (30.5 kT) |
| C | 267-875 T | 539 | 2,116 (28.3 kT) |
| BASIC | 267-875 T | 538 | 2,052 (28.3 kT) |

* **The accounting's own 316 T** is not in the prediction. Without it,
  the model is within about 50 T. Contention adds 0-900 T a group, at
  most about 3 %. Every group ran while the beam was on the paper.
* **The clock before the sweep** (render entry, keys, sort) was within
  41 T.
* So bounds within about 1 kT, which this design needs, are reachable.

### Why it fails

1. **The bookkeeping costs too much.** Building the groups and their
   costs took, in the frames traced:
   * version 1: 10.1-11.1 kT for six sprites, which is 1.2-1.4 kT a
     sprite and 0.7-1.0 kT a pair of neighbours;
   * version 2: 8.3-8.5 kT.

   Today's worst frame has 10.8-12.0 kT to spare.
2. **Groups of shared rows are too big.** Six sprites 3-4 rows tall
   (old and new place) over rows 2-23 made only 2-3 groups in most frames
   (of about 1,177 renders):

   | groups | 1 | 2 | 3 | 4 | 5 |
   |---|---:|---:|---:|---:|---:|
   | frames | 20 | 379 | 599 | 175 | 4 |

   So a group was often 2-4 sprites and up to 30 kT. A group like that
   in the middle of the screen cannot finish before the beam reaches it.
   Waiting until the beam has passed it, at about 41 kT, leaves too
   little of the frame for its 25-30 kT.
3. **Bottom-up is the wrong order for the groups ahead of the beam.** A
   tall middle group fits ahead only if it goes first. Earliest deadline
   first (top down) fits more groups ahead.

As built, with no wait limit, the demos overran and the late renders
broke the clock (`spr_render` started up to 69 kT):

| demo | version 1 torn | overruns (frame_syncs) | version 2 torn | overruns (frame_syncs) |
|---|---:|---:|---:|---:|
| asm | 431 (28.7 %) | 616 (1,266) | 430 (28.7 %) | 507 (1,317) |
| C | 396 (26.4 %) | 602 (1,261) | 432 (28.8 %) | 527 (1,318) |
| BASIC | 431 (28.7 %) | 653 (1,266) | 432 (28.8 %) | 560 (1,307) |

Today: 76.4-76.8 % torn and no overruns.

### What would fit (offline, from the same frames)

The probe takes each frame's sprites at the start of the sweep and works
out other schedules. The assumptions:

* the version 2 costs from the Z80 model, x 17/16 for contention;
* a sprite's cost is its row group's divided by its sprites;
* the render starts at 944 T and reaches the sweep 2,000 T later;
* "past 66 kT": the render must end by about 66-67 kT for `frame_sync`
  to come in time.

The groups here are **cell groups**: sprites whose 3 x 3 cell boxes
overlap in rows *and* columns. These make 5-6 groups in most frames
(3: 7, 4: 96, 5: 441, 6: 720). Erase all and then draw all keeps them
independent: an erase writes only the old place's bytes.

| schedule (asm demo; C and BASIC within 1-2 frames) | bookkeeping | renders past 66 kT | worst |
|---|---:|---:|---:|
| cell groups, the best choice of ahead / behind (ahead by deadline, then behind by release) | none | 3 | 84.5 kT |
| the same | as built (8.4 kT) | 22 | 84.5 kT |
| the same, the top k groups behind (k least that fits) | none | 8 past 64 kT | 84.5 kT |
| ahead by group, behind sprite by sprite (a chase) | none | 7 | 79.2 kT |
| best ahead / behind / composed (x 1.3, no timing) | none | 0 | 63.1 kT |
| the same | 3 kT | 1 | 66.1 kT |

The frames that cannot fit have a cluster of 3-4 sprites (26-34 kT) at
rows 6-19 and 43-50 kT of work in all. Ahead of the beam they would have
to finish by about 25-34 kT. Behind it they can start only after about
41-50 kT.

### What a next attempt needs

* **Cell groups, erased all then drawn all** (version 2's order, not
  `spr_fixup`): smaller, independent groups, and no neighbour redraws.
* **Groups ahead of the beam by deadline (top down),** and the others
  behind it by release. Choose the split per frame: with 5-6 groups,
  trying each split is cheap if the costs are summed once.
* **Bookkeeping of at most about 2-3 kT for six sprites**, against 8.4 kT
  here. For example:
  * fold the cost into `spr_render`'s keys loop, which already reads the
    flags and both places;
  * use tables indexed by a few bits, not branches on `(ix+n)`.
* **A way out for the 1-3 frames in 1,000 where no split fits:**
  * compose that one group (draw it in a buffer, then copy it): design 2
    for one group only;
  * or accept a tear in that frame, without waiting.

  Without one of these, 0 torn frames with 0 overruns is not reachable
  for six painted sprites, even with exact costs and no bookkeeping.
* **The model as built:** about 1 kT bounds for a 30 kT group, and fixed
  costs from the two `SPR_SWEEP` changes above. The clock starts from
  `SPR_T0`/`SPR_T1`. The asm demo calls `spr_render` at 942-945 T, but
  the C and BASIC demos call it as early as 638 T and 698 T. The default
  `SPR_T0` of 900 was too late for them, so each demo needs its own
  values, measured.
* **Sprites** (`sprite_frames.asm`, Swarm) erases and draws the same way, so
  the same analysis applies: cell groups, erase all then draw all, a
  cost model, and a way out. It also clips, mirrors and has XOR objects
  and particles, which all need costing. Nothing there was changed.

## Decision (user, 2026-12-07, about 13:20)

Accepted for 1.0 as a known limitation. The Kit demos and Gauges say
`best = "128k"`, and Swarm runs on both. The 48K tearing of the base Kit’s
`spr_render` (and the animated renderer's) is documented. The bottom-up sweep with an
exact cost model is planned for a later Kit stage.

## Fourth attempt (2026-12-08): cell compose, border writes

Result: **no split sprite and no torn byte in any run, but not within the
frame.** With `SPR_CELLS` injected into the asm, C and BASIC demos, 1,500
frames after 50 on the 48K show 0 split groups and 0 torn bytes, idle and
steered. The ship idle overruns 2-8 frames of 1,500; steered (six moving
sprites) it overruns 246-410. The switch is opt-in and nothing builds it:
with it off every program builds to the same bytes (`kit_image_identity`), the
demos' sources and tapes are unchanged, the 128K path is untouched, and
Glimmerwood's tapes are `cmp`-identical to games/showcase/build/. The demos
keep `best = "128k"`, and `kit_demos_never_tear_on_the_48k` stays ignored.
Work in progress, probe logs and the earlier versions are in
`tmp/kit-48k-fix/wip-cells/`.

### The new test: split groups (`sprite_scan`)

`tear_scan` counts a byte as torn only when the beam read neither its old
nor its new value, so it does not see a sprite shown half old and half new
(each byte old or new, but not all the same). `sprite_scan` in
`tests/beam48.rs` does:

* It runs the same 48K write watch, and takes each sprite's displayed
  place (the drawn flag, `S_X0`/`S_Y0`) before and after the frame.
* A *group* is each moving sprite, joined with every other sprite whose
  old or new 3x3 colour footprint shares a cell, an edge or a corner with
  its own (union-find).
* For each changed byte in a group's cells (pixels and attributes) that
  the beam fetched, it classifies the read as the complete old image, the
  complete new image, or neither (torn). A group with both old and new
  reads is *split*.
* It counts split groups, torn bytes, overruns (the Kit's own counter at
  KIT_VARS+3) and missed updates (frames with no `spr_render`) on the same
  run, and the latest `frame_sync`. With the ship steered it presses P, A,
  O and Q in turn, 60 frames each.
* With `SPR_CELLS` the screen shows, at frame N, the places recorded at
  frame N-1 (one frame of pipeline), so the scan compares with those
  (`lag` 1).

Baselines (48K, 1,500 frames after 50; `sprite_scan_baselines_today`, and
the ignored `sprite_scan_baseline_compose_v3`, which injects the second
attempt's version 3 as the archived probe does):

| Program | Mode | Split groups (frames) | Of groups | Torn bytes (frames) | Overruns | Missed | Latest `frame_sync` |
|---|---|---:|---:|---:|---:|---:|---:|
| today, asm | idle | 2,551 (1,128) | 6,851 | 110,807 (1,152) | 0 | 0 | 57,890 T |
| today, asm | steered | 3,110 (1,217) | 7,531 | 129,586 (1,229) | 0 | 0 | 60,154 T |
| today, C | idle | 2,496 (1,114) | 6,829 | 107,682 (1,145) | 0 | 0 | 58,261 T |
| today, C | steered | 3,045 (1,211) | 7,490 | 125,924 (1,234) | 0 | 0 | 60,526 T |
| today, BASIC | idle | 2,500 (1,116) | 6,832 | 107,924 (1,148) | 0 | 0 | 59,110 T |
| today, BASIC | steered | 3,043 (1,215) | 7,454 | 126,799 (1,233) | 0 | 0 | 61,462 T |
| v3, asm | idle | 1,231 (870) | 6,615 | 9 (1) | 80 | 1 | 69,646 T |
| v3, asm | steered | 1,504 (977) | 7,461 | 128 (10) | 117 | 2 | 69,757 T |

The asm demo's 110,807 torn bytes are the figure measured on 2026-12-07,
and the earlier v3 replay recorded 80 / 117 overruns and 1 / 10 torn frames.
It counted 395-449 on-time frames with an isolated sprite split.
This scan finds a lone sprite (a group of one) split in 598 / 657 frames,
overrun frames included and with a looser idea of isolated (footprints
not touching), so the same effect, somewhat more of it. Counting every
group, v3 splits 1,231 / 1,504. About 9 in 10 of today's split frames
include a lone sprite split (1,034 of 1,128 for the asm demo idle).

### The design as built (`SPR_CELLS`, single screen only)

It combines two published methods, with no third-party code: the
changed cells are composed once off screen (Skool Daze's method), and
written to the screen in the top border (Webb's method), in the order of
the beam's deadlines.

* **Pipeline.** `spr_render`, called right after `frame_sync`, first
  copies the cells composed in the previous frame (`spr_cwrite`, from
  about 900 T), then composes the new ones (`spr_cells`). A sprite shows
  one frame after it is set.
* **Shadow.** $C000-$DAFF holds a shadow screen in the screen's own
  layout, so `spr_blit` composes into it unchanged (`scr_hi` = $C0). It
  needs 588 bytes more at `SPR_CMEM` (default $E000): the list of noted
  rectangles (`col, row, cols, rows | $40 pixels | $80 colours`) and the
  colour boxes. Both are free RAM in all three demos (C and BASIC:
  `MIRROR_START` $DB00, `GLYPHS` $F800; asm: `TILEMAP` $A000).
* **Note.** After the keys and the sort, each sprite that changed notes
  one rectangle of cells for its pixels (old and new places together,
  2-4 x 2-4 cells) and, when its colour cells move, its colours change,
  or it appears or goes, one for its colours (the old and new 3x3
  together). `bg_apply` leaves its queued cells to `spr_render` (a hook
  in its single-screen path), which notes each as a 1x1 rectangle.
* **Compose.** For every noted rectangle: the map's glyphs on its pixel
  cells, `ATTRBG` on its colour cells. Then every shown sprite in draw
  order: blitted (masked) if it changed or if its cells meet a noted
  pixel rectangle; painted if its colours changed or its colour cells
  meet a noted colour box, the last one winning as owner (the Kit's
  colour rule). Where two sprites' rectangles overlap, the shared cells'
  background is laid twice; the result is the same because all
  background goes in before any sprite. Each sprite is blitted once.
* **Write.** The rectangles are copied whole, pixels and then colours,
  in the order noted, which is the sprites' sort order (top line first)
  and so the order of the beam's deadlines. Pixels copy with unrolled
  `LDI` lines, colours with `LDIR` rows.
* **Ownership.** Under `SPR_CELLS` the owner map is right only for the
  noted cells.
* **No behind-the-beam scheduler.** It was measured before being built
  (below): every rectangle, in every frame of every run, was written
  before the beam reached its top row, so groups that do not fit in the
  border still finish ahead of the beam in deadline order. Holding a group
  to write behind the beam (Zynaps' method) was never needed.

The hooks: `;@ config SPR_CELLS`; in `spr_clear` (empty the list), in
`spr_render` (copy first; then `jp spr_cells` after the sort, single
screen only), and `bg_apply`'s single-screen path. Everything else is one
`IFDEF SPR_CELLS` block at the end of `sprites.asm`. Its routines have
`;@` contracts, and `kit_contracts.rs` now builds the every-option demo
and Kit's program with `SPR_CELLS`, and checks the demo with
`SPR_CELLS` alone statically (its colour path without `SPR_PAINT`).

### Measured costs (`cells_probe`, ignored; final version)

Copy, per rectangle, the list walk and call included:

| Rectangle | Copies (asm idle) | Mean | A cell |
|---|---:|---:|---:|
| 3x3 pixels | 7,500 | 2,097 T | 233 T |
| 3x2 pixels (steered) | 235-418 | 1,501-1,511 T | 250-252 T |
| 2x3 pixels (steered) | 59-110 | 1,745-1,757 T | 291-293 T |
| 3x4 colours | 821 | 842 T | 70 T |
| 4x3 colours | 842 | 770 T | 64 T |
| 4x4 colours | 76 | 926 T | 58 T |

A moving sprite's group is one 3x3 pixel rectangle and, in about one
frame in four, one colour rectangle: about 2.1 kT to copy, plus 0.8 kT
for the colours. Composing it costs about 7 kT more (from a phase trace of
the asm demo: the note about 1 kT a sprite, the background about 3 kT,
the blit and colours about 3-4 kT), so a moving sprite costs about
9.5-10.5 kT in all, against 4.8-9.8 kT for today's erase and draw.

The border against the cells (the copy starts at 895-902 T; the beam
reaches row r at 14,336 + 1,792 r T):

| Demo | Pixel cells a frame (max) | Colour cells a frame (max) | Copy ends, mean (max) | Rectangles late |
|---|---:|---:|---:|---:|
| asm idle | 45.0 (45) | 14.1 (52) | 12,431 T (14,885 T) | 0 of 9,239 |
| C idle | 45.0 (45) | 14.1 (52) | 12,423 T (15,062 T) | 0 of 9,238 |
| BASIC idle | 45.0 (45) | 14.1 (52) | 12,428 T (16,046 T) | 0 of 9,239 |
| asm steered | 50.7 (54) | 16.2 (52) | 14,260 T (25,734 T) | 0 of 10,549 |
| C steered | 51.3 (54) | 16.3 (60) | 14,550 T (26,630 T) | 0 of 10,705 |
| BASIC steered | 50.2 (54) | 16.1 (52) | 14,614 T (31,301 T) | 0 of 10,553 |

The border holds about 13.4 kT after the copy starts: about 57 pixel
cells at 233 T, or 45 pixel cells and 30 colour cells. The worst
six-sprite frame (54 pixel and 48-60 colour cells, about 16-17 kT) does
not fit, but it does not need to: its last rectangles are lower on the
screen, and their deadlines are later. The latest copies end at 25-31 kT
only in frames after an overrun, when `spr_render` itself starts late
(up to 14.4 kT); even those met every deadline.

### Results (`cells_on_the_48k`; 48K, 1,500 frames after 50)

| Demo | Mode | Split groups | Torn bytes | Overruns | Missed | Latest `frame_sync` |
|---|---|---:|---:|---:|---:|---:|
| asm | idle | 0 | 0 | 2 | 0 | 69,650 T |
| asm | steered | 0 | 0 | 246 | 74 | 69,870 T |
| C | idle | 0 | 0 | 3 | 0 | 69,733 T |
| C | steered | 0 | 0 | 328 | 52 | 69,885 T |
| BASIC | idle | 0 | 0 | 8 | 0 | 69,764 T |
| BASIC | steered | 0 | 0 | 410 | 73 | 69,866 T |

The test asserts 0 split groups and 0 torn bytes in all six runs, and at
most 20 overruns idle and 480 steered (the pass mark is 0; these bounds
only catch regressions).

The versions tried (overruns; every version had 0 split groups and 0 torn
bytes except v1 steered, which split 43-54 groups and tore 30-184 bytes in
the three demos, all in overrun frames):

| Version | asm idle / steered | C idle / steered | BASIC idle / steered |
|---|---:|---:|---:|
| v1: first build | 168 / 519 | 208 / 527 | 280 / 523 |
| v2: whole-cell background, unrolled copy | 33 / 409 | | |
| v3: register-based note, unrolled colours | 2 / 234 | 2 / 250 | 8 / 438 |
| v4: line-exact background and copy | 3 / 322 | 6 / 405 | 13 / 555 |
| final: v3 with contract fixes | 2 / 246 | 3 / 328 | 8 / 410 |

v4 copies and composes only the lines a sprite covers in its top and
bottom rows. It saves bytes but spends more on setup, and measured worse,
so it is kept only as `sprites-spr_cells-v4-lines.asm`. The final
version's change against v3 (`spr_cpaint` keeps BC and DE, as its
contract says) costs about 250 T a frame. It moves the overrun frames,
and with them the game's timeline, so the steered counts move both ways
(C 250 to 328, BASIC 438 to 410).

### What is left

Throughput, not ordering. The loop's work (`spr_render` to `frame_sync`)
against the about 69.0 kT a frame leaves after the interrupt:

| Demo | Mode | Median | 90% | 99% | Max | Loops over |
|---|---|---:|---:|---:|---:|---:|
| asm | idle | 57,990 T | 63,031 T | 66,874 T | 70,299 T | 2 of 1,500 |
| C | idle | 58,271 T | 63,418 T | 67,200 T | 70,554 T | 3 of 1,500 |
| BASIC | idle | 59,119 T | 64,266 T | 68,193 T | 71,402 T | 7 of 1,500 |
| asm | steered | 65,340 T | 71,286 T | 74,158 T | 77,245 T | 284 of 1,426 |
| C | steered | 66,195 T | 71,285 T | 74,143 T | 77,333 T | 321 of 1,447 |
| BASIC | steered | 66,592 T | 72,267 T | 74,933 T | 78,737 T | 404 of 1,427 |

To pass, the worst idle frame needs about 2.5 kT less, and the worst
steered frame about 9.5 kT less (about 1.6 kT a moving sprite). Where it
could come from, none of it tried yet:

* **A stack copy** (`POP` from the shadow, `PUSH` to the screen, with
  interrupts off) for the pixel rows: about 11 T a byte against about 21 T
  with `LDI` and the line setup, so about 3.5-4 kT a frame for 45-54
  pixel cells.
* **Compose each cell once:** merge the rectangles of one group into a
  cell mask, so overlapping sprites do not lay their shared background
  twice, and the note does not walk the list for every sprite
  (`spr_cmeets` is quadratic in the rectangles).
* **Background from a cached copy:** lay the cells from a background
  shadow kept up to date by `bg_apply`, not from the map and the glyphs
  (an 8-byte copy, not a lookup and 8 indexed reads).
* **Fewer colour rectangles:** only the colour cells that change owner or
  value, not the whole old and new 3x3.

If that is not enough, the remaining choice is the user's: accept an
overrun in 1 frame in 4 to 6 with six moving sprites (52-74 missed updates
in 1,500 frames; a sprite is late, but never shown split), or fewer moving
sprites on the 48K.

### What would carry over to animated sprites

* **The test.** `sprite_scan` needs only each slot's drawn flag and
  displayed place; for `sprite_frames.asm` (Swarm) its `drawn` helper must
  read the animated renderer's slot layout. The group and split definitions carry as
  they are.
* **The compose and the write.** The shadow, the note and the border copy
  do not depend on how a sprite is drawn: the animated renderer's erase and draw would
  become a compose into the shadow (`scr_hi` = $C0) with the same list
  and copy. Clipping works unchanged on the shadow (the same layout).
  Mirrored sprites blit the same way. XOR objects compose after the masked
  sprites in draw order; since their cells' background is laid again each
  frame, XOR needs no erase pass. Particles (single pixels) would each
  note a 1x1 cell, so many particles mean many short rectangles: the
  per-rectangle cost (about 560 T of the 3x3's 2,097 T is setup)
  matters more there than the per-cell cost.
* **The costs.** About 233 T a pixel cell and 58-84 T a colour cell to
  copy, about 13.4 kT of top border, and the deadline order. An animated
  frame with more than about 55 changed cells must rely on the deadline
  order, as the six-sprite frames here do.
* **Memory.** $C000-$DAFF and 588 bytes at `SPR_CMEM`; Swarm's layout
  would have to be checked for that RAM.
