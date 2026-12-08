# Rooms

A flick-screen platformer for the 48K and 128K Spectrum, written in C on
the Ferrite Game Kit (Kit 4: maps and rooms, platform physics, resources
in banks; docs/kit2/K4.md). Its world was made in the graphics studio's map editor:
`gfx/world.zxa`.

## Design

**The place.** An old observatory on a hill, from its cellars to its
roof: a grid of rooms six wide and four high. The bottom row is cellars
(the well, the cistern, the roots), the second the ground floor (the
entrance hall, the kitchen, the courtyard, the garden, the greenhouse,
the pond), the third the upper halls (the library, the clock room, the
gallery, the stairwell, the orrery, the star map), and the top row is
the roof (the weathervane, the chimney pots, the bell loft, the
skylight, the domes, the telescope).

**Pip and the sparks.** You are Pip, the observatory's small lamplighter
robot. The lamps have gone out and their sparks are scattered: two in
every room. Walk into a spark to take it; a spark taken stays taken when
you come back (the Kit keeps an item bit for each). Take them all.

**Moving.** Left and right walk (with a little run-up and a little slide),
fire jumps: held, the jump goes higher (72 pixels), tapped it is a hop
(32). A jump pressed just after walking off an edge still works (coyote
time). Up and down climb ladders; jump off a ladder at any height. Slopes
are walked up and down. Lifts move across pits and up shafts, and carry
you.

**Danger.** Spikes, water and the crawlers (they walk to and fro on the
floors) and bats (they fly up and down) cost a life; you start again
where you came into the room. Three lives.

**Leaving a room.** Walk off the side of a room, climb off the top or
bottom of a ladder, or fall through a gap: the next room is drawn and you
come in at the other side. On the 128K the new room appears at one flip
(drawn on the hidden screen); on the 48K it is drawn in under four
frames.

**Two machines, one tape.** The 128K has all 24 rooms: the 12 of the roof
and the east wing are packed (ZX0) in RAM bank 1, a block the boot code
loads into the bank. The 48K plays the 12 rooms of the west half (the
`48k` rooms of the map), whose exits close where they would lead out of
it: 24 sparks there, 48 on the 128K.

**Attract mode.** Until a key is pressed, Pip plays itself (walking,
jumping, climbing ladders it meets).

## How it is built

* `gfx/world.zxa`: the tiles (22, with their flags: solid, platform,
  ladder, hazard, slopes), the meta-tiles (2 x 2 tiles and their
  colours), the animated tiles (the water, the torches), the physics
  constants, the entity types and the 24 rooms with their entities. The
  map editor's save writes `gen/world.asm` (`export` line) and the bank
  image `gen/world-bank1.bin`; `ferrite_games::rooms` makes the same
  files for the build.
* `gfx/sprites.anim`: Pip (8 x 14, its body's size in the physics), the
  crawler, the bat, the lift; left-facing frames are build-time mirrors.
* `mirror.asm`: the sprites and the world in the mirror region (the same
  bytes in bank 0 and bank 7, so the 128K's double buffer reads them
  whichever bank is paged); the font's glyph planes.
* `main.c`: the game (leaving rooms, sparks, enemies, lifts, lives, the
  HUD, the attract mode). The Kit does the rooms (`room_load`,
  `room_show`), the tile flags (`map_at`), the animated tiles
  (`map_anim`), the items that stay taken (`map_take`, `map_has`), the
  physics (`pf_step`, `pf_plats_move`) and the resources (`bk_load`,
  in `bankres`).

## Figures (tests/rooms.rs)

| | 48K | 128K |
|---|---:|---:|
| rooms | 12 | 24 (12 in bank 1) |
| sparks | 24 | 48 |
| soak (attract mode, then a game started in every room) | 9,600 frames, 0 over | 13,200 frames, 0 over |
| room changes in the soak | 40, at most 4 frames | 88, each shown at one flip (6 frames at most in all) |

The build: code at $7600, 12,295 bytes (the game and the Kit); the
mirror region at $DB00, 5,711 bytes (the sprites and the world); the
font at $F800; bank 1, 671 bytes. The tape plays in 1:59.

The world: 4,740 bytes of rooms, 1,374 packed; 2,201 bytes of map data in
main memory (meta-tiles, tile flags, tiles, the 48K's rooms, titles, the
resource table); bank 1 holds 671 bytes.

The studio's reachability check (`zx_assets::map::reach`, with the
game's own physics) reaches every room and every spark on both machines.
