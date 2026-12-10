# Swarm

A formation shooter for the 48K and 128K Spectrum, written in C on the
Ferrite Game Kit. Its enemies use animated sprites, collision detection and actors. It runs at 50
frames a second on both machines.

## Design (written before the game was built)

**The hive.** A hive of mechanical drones hangs across the top of the
screen: four rows of eight *mites*, drawn as character-cell tiles (two
cells each), so the formation costs almost nothing to show. Its wings
beat in a ripple: one drone a frame changes its wing glyph, so a wave
of flapping runs along the rows.

**Arrivals.** At the start of a round the hive is empty. Drones fly in
from beyond the top corners on scripted paths (data: the actor
module's path steps), swing through a loop, and home on their cells,
where each one turns back into tiles.

**Dives.** Every so often a drone breaks off: its tiles go, an actor
takes its place, and it dives as a clipped, animated sprite. *Mites*
dive in a wide arc and drop a bomb; *hornets* (the two outer columns)
dive at the keeper, turning to face the way they fly (mirrored
frames), and loop out past the left or right edge of the screen. The
*warden* (one per round, larger) sweeps across the whole screen from
one side to the other, half off the edges as it enters and leaves.

**The keeper.** You fly the keeper, a small ship at the bottom of the
screen: left, right and fire (keys O, P and SPACE, or a Kempston
joystick). One shot is in flight at a time (an XOR bullet). A hit
bursts the drone into particles.

**The twist: budding.** A drone that survives its dive (flies off the
bottom or a side of the screen) comes back in over the top and *buds*:
when it reaches the hive it takes its cell again and grows a new drone
in the nearest empty cell. The round ends only when the hive is empty,
so every escaped diver makes the round longer: shoot the divers, not
the formation.

**Score and lives.** Drones in the hive score 10, divers 30, the
warden 100; three keepers. The hive's colours change each round and
the drones dive more often.

**Not in it.** No capture beams, no rescued or doubled ships, no
stage music or sounds from any other game: the look (hexagonal mites,
long-winged hornets, the warden) and the sounds are Swarm's own.

## Built on

| Kit module | Used for |
|---|---|
| sprite_frames | the keeper, divers and warden: clipped at every edge, mirrored copies made at build time, animated (anim_play); the shots (spr_xor8 objects) and the bursts (particles) |
| collide | shots against divers (col_find), divers and bombs against the keeper (col_scan, col_point) |
| actor | arrival paths and dives as path data, waves as wave data, one C handler for their events |
| frame | the 50 fps pace (fr_update, fr_begin), the 128K double buffer |
| bg | the hive as tiles (bg_set: only changed cells are redrawn) |

The game logic is C (`main.c`); every per-frame loop over sprites runs
in the Kit. No C loop had to move into asm: the measured C functions
(`move_shots`, `move_keeper`, `move_bombs`, the actor handler, the
ripple, the rest of `main`) take about 3,800 T a frame together (with
the Kit routines pasted into them by `;@ inline`). See
"Frame budget" below.

## What changed after measuring

The design above was written first; the frame budget then set these
limits (each one measured, see below):

* **Three drones fly at once** (`act_max = 3`: divers, arrivals and the
  warden together). A moving animated sprite costs about 5,000-6,000 T
  a frame (8,000-11,000 with its actor, its collision box and cell
  colours when it crosses cells): with the keeper, four sprites fit the
  48K's frame with room for the rest. Arrivals that find no free actor
  wait (the wave's step waits a frame at a time), so the hive still
  fills.
* **One shot at a time** (Galaxian-like, not three), **two bombs**, and
  **eight particles** in bursts of four (`pt_max = 8`, `pt_life = 12`):
  XOR objects and particles are taken off and put back every frame.
* **The status line** is printed one part a frame (score, hive count,
  ships), on each screen in turn, and a new game clears four cells of
  the hive a frame: a whole line or hive at once took a frame of its
  own.
* **The attract mode** (the tests' autopilot) shoots hornets only, so
  mites escape and bud: the tests see sprites cross every edge.

## Frame budget

Measured by `crates/ferrite-games/tests/swarm.rs` (autopilot play, 3,000
frames, then 6,000 more timed from `fr_update`'s return to its next
call; Kit and game code in uncontended RAM, org $7600 for the C):

| | 48K | 128K |
|---|---:|---:|
| updates in 3,000 frames | 3,000 | 3,000 |
| main loop work, median | 39,732 T | 41,998 T |
| 90 % / 99 % | 46,107 / 52,589 T | 48,759 / 55,566 T |
| most | 57,992 T | 60,498 T |
| frames over (of 6,000) | 0 | 0 |
| spare in the wait, least | (the beeper plays in it) | 1,925 T (97 % busy) |
| frames with a sprite across the left / right / top / bottom edge | 141 / 108 / 89 / 31 | 141 / 108 / 84 / 31 |

The 48K's frame is 69,888 T, but the wait plays the beeper's sound
effects (its idle hook) and can end up to half a period after the
interrupt, so the test asserts the updates directly (every frame
updated) rather than a spare count. The 128K's worst frame is its
double buffer's: the flip waits for the interrupt, then the whole
frame's work runs.

Where the time goes (T a frame, 500 frames, 48K): `spr2_blit` 6,900,
`spr2_place` 4,900, `bg_lines` (erasing) 4,700, `spr2_render` 2,400,
cell colours (`spr_colour`, `spr_unpaint`) 3,000, `spr_xor8` and the XOR
passes 2,800, collision (`col2_get`, `col_update`) 2,300, actors
(`act_update`, `act2_move`, `act2_mul`) 2,700, particles 2,100, the C
functions 3,800 together (the test prints the list).
