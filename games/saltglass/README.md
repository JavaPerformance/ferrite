# Saltglass

A first-person vector tank game for the 48K Spectrum, written in C on the
Game Kit and its 3D wireframe module (`w3_`). It is an original game. Its
name, setting, machines, models, HUD, text and sounds are its own.

The salt flats were fused to glass in the last war, and the mining
crawlers never stopped digging. Now they hunt. You take the tank out
among the glass shards and survey pylons, and you hunt them back.

## Controls

| key | |
|---|---|
| O / P | turn left / right |
| Q / A | drive forward / reverse |
| SPACE | fire (the GUN gauge shows the reload, about 1.3 s) |

H pauses. The Kit front end has the title page and its menu:

1. START GAME
2. CONTROLS: keyboard, Kempston, Sinclair 1 and 2, cursor, Fuller or
   mouse
3. REDEFINE KEYS
4. HI-SCORES
5. SAVE SCORES to tape
6. LOAD SCORES from tape

It also has hi-score entry and an attract mode, which replays your last
game or plays a game of its own.

## What is on the screen

- **The view** (rows 8-103), drawn with hidden lines into a shadow
  buffer and copied whole. It shows:
  - the machines and the cover (convex models in `models/*.toml`);
  - a panorama on the horizon that turns with the tank (the Brine
    Mesas, a dead refinery, a crater rim, a leaning spire);
  - salt-crack marks on the ground. They form a lattice every 256
    units, with gaps, in perspective from 264 to 1016 units, so the
    ground streams past as you drive and turn.
- **The radar** (bottom right). It turns with you: forward is up, and
  each pixel is 128 units. Machines show as 2x2 blips, cover as dots.
- **The panel:** TANKS, WAVE, the GUN gauge, and hints ("SIGNAL TO
  PORT / TO STARBOARD / ASTERN").
- **Feedback:** a red flash when you are hit, debris when a machine
  dies, and beeper sound effects for firing, a clang on cover, hits,
  explosions and the gun being ready.
- **The machines**, three kinds:
  - the **crawler**, a feral mining hauler. It is taller than your eye,
    comes in to 560, 780 or 1000 units and fires when it faces you. From
    wave 4 it takes two hits.
  - the **dart** (from wave 2), a low skimmer. It is fast, comes right
    in to 380 units, fires often and dies at one hit.
  - the **manta** (from wave 3). It hovers, moves slowly, stands off at
    950 units and takes three hits.
- **Play:** waves get bigger and the machines faster. The shards and
  pylons block both the tank and the shells.

## Rate, measured

`crates/ferrite-games/tests/saltglass.rs` measures both games with the
same method in the emulator:

| | Saltglass | the 1983 game in this genre |
|---|---|---|
| updates a second | **8.3** (one every 6 frames), 0 overruns in 6000 frames | about 3-4: the screen changes on 3.2-5.9 frames a second, in 2.7-3.8 bursts |
| update work | median 272 kT, 90% 335 kT (budget 419 kT) | |
| wire objects at once | up to 3, plus the panorama, ground marks, shells and debris | about 1 tank and 2-3 small pyramids |

Each update works to a time budget. Machines are drawn nearest first,
then the cover. Nothing new is started once too few whole frames are
left, so the heaviest scenes drop their farthest object for one update
instead of running late.

## Memory (48K)

| where | what |
|---|---|
| $65C0-$7500 | Kit's front end and the input module (contended, not hot) |
| $7600-$BAEF | the C game and the Kit's hot modules (16.4 KB, full to a byte), then the Kit's fast blocks |
| $C000-$CFFF | the view's shadow buffer (W3_ERASE 3) |
| $D000-$DEFF | the wireframe module's variables and vertex cache, the pixel and maths tables |
| $DF00-$F32B | the models, view.asm, the maths module, saving's code |
| $F32B-$F7FF | the recording for the attract mode (about 1.2 KB, which is roughly 40 s of play; after that the replay ends early) |
| $F800-$FFFF | the glyphs |

The tape holds 27.6 KB of code and data, packed into 17.2 KB.

zxc fails on this game's update when it is compiled outside `main`
("parallel copy deadlock"), and Kit's callbacks need it outside
`main`. So `update` calls its parts through function pointers, which
keeps each part a function of its own. The compiler regression test is [parallel-copy resolution](../../crates/zxc/tests/pcopy.rs).

## Building and tests

Build & Run in the studio builds this folder. `gen/` holds the
generated models, glyphs and sound tables, which
`ferrite_games::saltglass` writes. The tests:

```
cargo test -p ferrite-games --test saltglass
```

They check that:
- `gen/` is current, and the folder builds from disk to the same tape;
- a 6000-frame autopilot soak has 0 overruns, with kills and hits;
- a staged close encounter gives a big machine, a hit and GAME OVER;
- wave 3 brings all three kinds (staged dart and manta shots);
- Kit's whole loop works: title, redefine, all seven controls, a
  recorded game, the hi-score entry, saving and loading scores on tape,
  and the attract replay of the same game; 0 overruns;
- the robot playtester (zx-playtest, every policy) finds no errors;
- the 48K goldens (`tests/title-48k.png`, `start-48k.png`,
  `play-48k.png`) match.

`FERRITE_UPDATE_SNAPSHOTS=1` rewrites the goldens.
