# Glimmerwood

*Keep the lanterns burning.*

An original ZX Spectrum game made with Ferrite's tools and the
[Ferrite Game Kit](../kit/README.md): 48K and 128K, 50 frames per second,
a turbo-loading tape with a loading screen, AY music on the 128K.

Night has fallen on the old gardens of Glimmerwood and the lanterns have
gone out. **Pip**, a firefly, can light them again with a touch, but the
creatures of the dark want them out:

| | |
|---|---|
| **Duskmoths** | flutter to the nearest lit lantern and settle on it, dimming it step by step until it goes out. Harmless to Pip: touch one to shoo it away |
| **Glooms** | made of darkness: they drift after Pip but cannot enter strong light. A lantern lit next to one burns it away |
| **Flitters** | bats that ricochet off hedges and walls |
| **Thornspiders** | hang from the top of the garden and drop when Pip passes below. Flares only scare them back up |
| **Wraiths** | drift slowly through walls and light alike |

Pip's **glow** (the bar at the top) drains in the dark and recharges in
lantern light, so every trip into the dark is a gamble; when it runs out,
Pip's light goes out. **Fire** spends a quarter of the glow on a **flare**:
a ring of light that bursts every creature it reaches (moths, glooms,
flitters, wraiths). Dewdrops appear in the grass now and then: drink them
for glow. When every lantern burns at once, **dawn breaks**: the creatures
flee, glow and fully lit lanterns become bonus points, and the next garden
awaits. After the eighth garden the night begins again, faster.

The gardens: *The Old Gate*, *Hedge Maze*, *Lily Pond*, *Stone Circle*,
*The Orchard*, *The Labyrinth*, *Willow Walk*, *The Hollow*.

Scoring: lighting a dark lantern 100, rekindling a dimmed one 50, shooing a
moth 10; flared moth 150, gloom 200, flitter 100, wraith 300; dewdrop 50;
at dawn 500 for every lantern at full strength and the remaining glow; an
extra life every 20 000. The best five scores are kept with initials
(until the machine is switched off).

## Controls

On the title page: **K** keyboard, **J** Kempston, **S** Sinclair
joystick (press again for Sinclair 2; Sinclair 1 = keys 6-0, Sinclair 2 =
keys 1-5, so the menu uses letters), **C** cursor joystick, **R** redefine
keys; **ENTER** or **fire** on the chosen controls to play. Default keys
**O** left, **P** right, **Q** up, **A** down, **SPACE** flare (the menu
shows the keys as they are, redefined or not); **H** pauses. Initials: type
them, or use up/down and fire on a joystick. Left alone, the title shows
the story and the hi-scores and then an attract-mode demo, a different
garden each time, played by an autopilot (any key ends it).

## Building

```sh
cd /root/thingy/ferrite
cargo test -p ferrite-games --test showcase build_produces_tapes
```

writes `games/showcase/build/glimmerwood.tap`, `glimmerwood.tzx` and
`report.txt`. The release copies that Ferrite's desktop and web apps
bundle are `games/showcase/glimmerwood.tap` and `glimmerwood.tzx`; the
test `release_tapes_match_the_sources` fails if they differ from a fresh
build (`FERRITE_BLESS=1 cargo test -p ferrite-games --release --test
showcase release_tapes` rewrites them). The build is
`zxc::project::build_project` on `ferrite-game.toml` (byte for byte what
zx-pack's own build makes: `tests/build_path.rs`), through
`ferrite_games::showcase::project()`, which

* expands `include "file"` lines (z80-asm has none) so `main.asm` can pull
  in the kit and the game's files;
* serves generated files under `gen/`: the sprites and the glyph planes
  (font, tiles, logo) made with zx-gfx from the ASCII art in
  `crates/ferrite-games/src/art.rs` and `font.rs`, the levels
  (`levels.rs`: ASCII maps, auto-tiled hedges, ZX0-compressed with
  zx-pack), the music (`music.rs`), the light and flare tables
  (`showcase.rs`), the loading screen (`screens.rs`), zx-pack's ZX0
  decompressor, and zx-music's PT3 player with the title tune.

The `.tap` loads with the ROM loader (3:48). The `.tzx` loads the screen
at ROM speed and the code (34 217 bytes, 21 105 compressed in five ZX0 blocks)
with zx-pack's turbo loader at 3x (1:47 in all).

| Memory | |
|---|---|
| $5B00 | the autopilot's path distances (672 bytes; free once loaded) |
| $5E00 | light map (on the title: the PT3 player's variables and the fireflies' masked frames) |
| $6200 | sprite owner maps (2 x 768) |
| $6800-$7F28 | texts, sound effects, the kit-format music, the rarely drawn sprites (wraith, thornspider, puff, dewdrop), title code |
| $8000-$AFC3 | the kit and the game's hot code |
| $B000-$BBFF | kit and game variables, sprite slots (= entities), lanterns, tile map, background attributes, change queues |
| $BC00-$BF01 | stack, IM 2 table (ISR jump at $BFBF) |
| $C000-$DAFB | zx-music's PT3 player and title module, ZX0 decompressor, levels, hi-score code, the level intro and the autopilot's goals (bank 0: never run while drawing) |
| $DB00-$FFFF | sprites and glyph planes: the *mirror*, copied into bank 7 on the 128K; the path-finder's queue at $F700 (bank 0) |

## What it shows off

* **Light as attributes.** Each lantern lights a 10x10-cell pool on a
  light map (levels 0-3); every cell takes its attribute from its tile's
  class palette at that level (blue in the dark, green, bright green, a
  warm red-papered core). Changes spread a row a frame through the kit's
  background queue, which keeps both 128K screens in step. Paper stays
  black outside the cores, so nothing clashes.
* **Creatures take the colour of the light.** Only Pip paints his cells
  (bright white, his own glow); creatures are dark blue silhouettes in the
  dark, revealed green or gold near lanterns and white when Pip's glow
  touches them. That is how the game avoids attribute clash, the way the
  best Spectrum games design around it, and it is the game's theme:
  glooms *are* the dark.
* **50 fps on both machines**, every garden, with up to five 16x16 masked
  sprites (Pip, 8 pre-shifts and a three-position wing-beat, facing either
  way; creatures, 4 pre-shifts), animated, over a textured tile
  background. 48K: the sprites are drawn top to bottom right after
  the interrupt, ahead of the beam. 128K: drawn on the hidden screen
  (bank 5 / bank 7) and flipped in the top border.
* The flare ring is drawn straight onto the attribute layer and restored
  from the background (or the sprite that painted a cell) through the
  kit's owner maps.
* **Sound:** beeper effects on the 48K played in the frame's idle time (no
  cost to the game), and the title tune's lead on the beeper; on the 128K
  AY music: the title through zx-music (the composition converted to a
  zx-music `Song`, compiled with `to_pt3`, played by zx-music's Z80
  player), in game through the kit's lighter player on two channels with
  effects on the third; jingles for each night's start, dawn and game over.
* A self-playing **attract mode** (each demo plays the next garden): the
  autopilot in `enemies.asm` finds its way with a breadth-first search
  (`path.asm`) over Pip's positions on the 8-pixel grid, from every lantern
  still to light (or, with the glow low, every bright one) outwards, so
  from anywhere it follows the distances down to the nearest one, mazes
  included. The search runs in the frame's idle time, in the kit's idle
  hook while `frame_sync` waits for the interrupt (a node of about 300 T
  at a time; on the 48K it gives way to beeper effects), so the game loop
  pays nothing; blocked nodes are worked out once per garden. It goes
  for the lanterns that are out before those a moth has only dimmed
  (dawn needs every one burning, at any strength), and with the glow low
  it keeps on to a lantern nearer than the glow lasts instead of turning
  back to recharge. It also flares danger and moths on lanterns, flees
  when it cannot flare, and wriggles free when stuck. Without cheats it
  lights gardens 1-5 in about four minutes; invulnerable, every garden
  in 10-85 s.
* **Title fireflies fly behind the text**: each frame every fly gets its
  own copy of its pre-shifted graphic in which the bytes over text cells
  are transparent, so no fly pixel ever lands on a letter.
* Tools: sprites, tiles, fonts and the logo from zx-gfx; ZX0 levels,
  tapes and turbo loading from zx-pack; music from zx-music; everything
  assembled by z80-asm and tested in zx.

## Tests

`cargo test -p ferrite-games --release` (from `/root/thingy/ferrite`; with
`CARGO_TARGET_DIR=/root/thingy/ferrite/target/agent-games`), 38 tests; the showcase's:

| Test | Checks |
|---|---|
| `build_produces_tapes` | `.tap` + turbo `.tzx`, the archive info, memory regions |
| `release_tapes_match_the_sources` | `games/showcase/glimmerwood.tap/.tzx` (the apps' copies) are a fresh build |
| `loads_fast_tap_and_tzx_on_48k_and_128k` | loading screen seen intact, then the title; machine detection right |
| `loads_as_a_real_tape_signal` | ROM loader (`.tap`, 48K: title after 232 s) and turbo loader (`.tzx`, 48K and 128K: 110 s) on the real signal |
| `title_pages_demo_and_controls` | title pages, the demo starts by itself and stops on a key, every menu control choice |
| `title_fireflies_never_cover_text` | 48K and 128K, all three title pages and a menu redraw: at every turn of the title loop each text cell shows its glyph in its own colours, and the flies are seen |
| `every_control_method_moves_pip` | keys, Kempston, Sinclair 1, Sinclair 2, cursor, redefined keys and flare |
| `autopilot_plays_until_game_over` | 48K, 128K and +3, no cheats, up to four minutes from a fixed random seed (`rnd_seed` set at the title, so the game does not depend on how the tape loaded): the program counter stays in the program, interrupts and the main loop run, the score rises, every lantern of at least the first three gardens is lit by the autopilot (it gets to 5), no late frame |
| `autopilot_finds_its_way_through_every_garden` | invulnerable autopilot (it still has to recharge), 48K, 128K and +3, five fixed seeds ($003E, $0005, $4539, $78DD, $CC5D: each lost its way in garden 6 before the fix of December 2026): every lantern of every garden lit within 120 s (10-75 s), no late frame |
| `scripted_replay_is_deterministic` | a fixed key script played twice gives the same game, Pip moves, the flare fires |
| `levels_advance_through_all_gardens` | lighting every lantern brings dawn and the bonus, all eight gardens and into the second night, no late frame |
| `game_over_and_hiscore_entry` | the light goes out, game over, initials by keyboard (48K) and Kempston (128K), top of the table, back to the title |
| `music_plays` | 128K title: AY registers move with the PT3 player hooked in; 128K game music; 48K beeper on the title |
| `pause_key` | H holds and resumes |
| `frame_budget_holds_50fps` | see below |
| `beam_race_on_the_48k` | see below |
| `screenshots` | gameplay pictures |

Plus the kit's tests (demo at 50 fps, routine timings), the art previews
(sprites, tiles, Pip in the dark and in lantern light: `pip-1x.png`,
`pip-3x.png`) and unit tests (levels compile, every lantern of every
garden can be reached by Pip under the game's own collision test, music
compiles and converts to PT3, include expansion, sprite tables).

Z80 unit tests of Glimmerwood's own routines are in `tests/glimmerwood.toml`
(zx-unit format, see [crates/zx-unit/README.md](../../crates/zx-unit/README.md)):
velocity clamping and friction, sub-pixel movement, the tile map lookup and
wall test, Pip's collision test (a hedge one cell thick between the
hitbox's corners), BCD scoring and the best score, and the HUD's digit redraw as
text, attributes and a PNG snapshot (`tests/shots/hud_digits.png`) with a
`max_cost` because it runs in the frame loop. `cargo test -p ferrite-games
--test unit` runs them with the generated `gen/` files served from memory.

### Frame budget

Every garden, 48K and 128K, autopilot playing with endless glow (it keeps
flaring), invulnerable (so the creatures crowd round Pip: busier than
real play) and no dawn (`g_cheat` bit 3: it stays in the garden). *Loop*
= T-states from the return of `frame_sync` to the next frame's call (the
game's own work); *frame busy* = the emulator's frame usage meter per
frame (`set_frame_usage`), minus the 48K beeper idle loop and the
path-finder (both only fill the time `frame_sync` waits), including the
ISR and the 128K music player.

| | loop average | loop max | frame busy average | frame busy max | late frames |
|---|---:|---:|---:|---:|---:|
| 48K (69 888 T) | 41 294 T | 56 852 T (81.3 %) | 61.9 % | 88.8 % | 0 |
| 128K (70 908 T) | 44 578 T | 63 024 T (88.9 %) | 65.4 % | 90.0 % | 0 |

The game counts late frames itself (`g_dbg_over`: `frame_sync` reached
after the interrupt during play); every play test asserts it stays 0.
`level_start` ends with a `frame_sync`, so a garden's first frame gets
a whole frame however late in one the build ended (it used to be
excused instead, and on the +3 the next one was late too).
Per-garden figures are in the test output. Two busy coincidences are
spread out: a lantern's light is not stamped while a flare burns, and
dawn waits for the last stamping to finish (its jingle starts a frame
later).

### Racing the beam (48K)

Erasing and drawing a sprite both sweep its lines faster than the beam, so
a sprite can only show torn if the beam reaches its top line after its
erase began and before its draw began. Over 1500 frames on three gardens
(autopilot playing): 1 of 4588 sprite redraws (0.02 %).

### Screenshots

In `/tmp/claude-0/-root-thingy/85e16ab9-85cc-4a68-a00d-4fb242db2caf/scratchpad/showcase2/`
(`-48k` / `-128k`): `loading.png`, `title`, `title-hiscores`, `demo`,
`level1`, `level4`, `level7`, `garden3`, `garden7`, `play-autopilot`,
`dawn`, `gameover`, `hiscore-entry`, `hiscore-table`, `pip-1x`, `pip-3x`.

## Known gaps

* The autopilot plays without cheats until the creatures get it (gardens
  1-5); in the Labyrinth's maze (garden 6) the moths keep it running
  between lanterns (lit in about 60 s when invulnerable, 84 s at worst).
* A frame in which a lantern changes, the HUD redraws digits and five
  sprites move can take about 71 kT of loop, just over the 128K/+3
  frame: once in four minutes of autopilot play from one 128K boot seed,
  and once in 2 448 seeded garden runs (the +3, garden 6, seed $DAA5);
  none in the tests' games. Faster sprite routines would cure it.
* The 48K has no in-game music (beeper effects only); the 48K title plays
  the tune's lead line only.
* Hi-scores are not saved.
* The loading screen loads at ROM speed on the turbo tape too (zx-pack
  has no compressed or turbo loading screens).
* The creatures' sprite art is functional rather than lavish.

## Changes

**December 2026: best on the 128K.** The manifest now says
`models = ["48k", "128k"]` and `best = "128k"`, so the `.tzx`'s hardware
block (0x33) reads "16K does not run, 48K runs, 128K uses its special
features" instead of "48K runs, 128K runs". Emulators that read it,
Ferrite among them (machine choice, crates/zx/MACHINE_CHOICE.md), start
the game on a 128K, which has the AY music and double buffering. Only the
`.tzx` changed: 29 040 to 29 043 bytes, sha256 `14c7dfad...` (old) to
`4e89bb0a...`, the same blocks otherwise. The `.tap` is byte-identical
(28 657 bytes, `429e5056...`). The copy in `ports/web/dist/games/` is not
rebuilt here.

**December 2026: Kit paging, autopilot, collision.** Rebuilt and
re-blessed (`glimmerwood.tap` 28 657 bytes, sha256 `429e5056...`;
`glimmerwood.tzx` 29 040 bytes, `14c7dfad...`).

* *Kit paging (`games/kit/core.asm`).* `page_c000` and `show_screen` no
  longer turn interrupts off: their DI ... EI windows (57 T and 77 T)
  outlasted the interrupt pulse and lost the frame interrupt when called
  just before it (docs/kit2/PLAN.md, E4). Port $7FFD is now
  `bank_port` OR `bank_scr`, each with one writer, written by
  `page_out` (see the Kit's README, *Paging and interrupts*). Glimmerwood
  pages only in `db_flip`, `db_begin` and `db_end`: about 130 T more a
  frame, and no lost interrupts.
* *Autopilot (`cold.asm`, `path.asm`).* With some random seeds ($003E,
  $0005: the +3's seed from the old 128 BASIC start) it never finished
  garden 6. Dawn needs every lantern burning at any strength, but
  `auto_goals` sent Pip to every lantern not burning full: in the maze
  he kept rekindling the dimmed ones near the lit side, and with the
  glow under 40 turned back to recharge on the far side before reaching
  the dark ones on the left. Now the lanterns that are out come first,
  and with the glow low he keeps on when the path's lantern is nearer
  than the glow lasts (`pf_pd`, his node's distance, with a quarter and
  8 units to spare), deciding only once a search for the current goals
  is complete. 2 448 seeded runs (102 seeds; 48K, 128K and +3; every
  garden) all finish: garden 6 in about 60 s (84 s at worst), the
  others within 41 s.
* *Collision (`game.asm`).* `pip_blocked` tested only the hitbox's
  corners, 11 and 9 pixels apart, so Pip could slip into a hedge one
  cell thick and stick there (the autopilot then had no node to steer
  from: garden 4 on the 48K). It now tests every cell under the hitbox:
  414-922 T a call against 881 T before (`tests/glimmerwood.toml` has
  the hedge cases).
* *HUD (`hud.asm`).* Crossing the low-glow line recolours the bar's 16
  attributes instead of redrawing its glyphs (7 kT less in that frame,
  which made busy frames late on the +3).
* *Frame clock (`game.asm`).* `level_start` ends with `frame_sync` (see
  *Frame budget*); `g_dbg_skip` is gone.
* *Tests.* Both autopilot tests run on the +3 too, from fixed seeds
  (`rnd_seed` set at the title), so they no longer depend on how the
  tape loaded.
